//! The lock one worker holds from its start to its end
//! (docs/design/worker/2_design.md §2): the kit's advisory lock on one file
//! per store that is created once and never deleted. The operating system
//! releases it when the worker's process ends for any reason, so the next
//! worker never guesses whether the last one is dead. The file is opened
//! close-on-exec, so the provider a worker starts does not hold it.
//!
//! A worker also puts each working folder it makes on record under the
//! root (§4), because a worker that is stopped or killed cannot remove its
//! own. The holder of the lock removes what earlier workers left, and only
//! what the record proves to be theirs (STD-03 R29).

#[cfg(unix)]
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::Store;
use crate::driver::file;
use crate::error::Result;

/// The folder under the root that holds the store's lock files.
const LOCKS_DIR: &str = "locks";

/// The worker's lock file in [`LOCKS_DIR`].
const WORKER_LOCK: &str = "worker.lock";

/// What the lock file says its holder is doing.
const LABEL: &str = "scribe summary run";

/// An already running worker can outlive the binary that started it.
const LEGACY_LABEL: &str = "scribe work";

/// The folder under the root that holds one record for each working folder
/// a worker has made and not yet removed.
#[cfg(unix)]
const RUNS_DIR: &str = "runs";

/// What a record's file name ends with.
#[cfg(unix)]
const RUN_RECORD: &str = ".json";

/// The most bytes of a record that are read: far above a path's length.
#[cfg(unix)]
const RUN_RECORD_CAP: cw_fs::Cap = cw_fs::Cap::bytes(16 * 1024);

/// The kit's record in the lock file, as far as it is read here: who took
/// the lock, and when.
#[derive(Deserialize)]
struct Record {
    pid: u32,
    time: String,
    label: String,
}

/// A worker that holds the lock, as the lock file's record says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    /// Its process id.
    pub pid: u32,
    /// When it took the lock.
    pub since: OffsetDateTime,
}

/// What became of the working folders on record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// Folders removed.
    pub removed: usize,
    /// Records still there: of a folder too young to remove or one that
    /// could not be removed, and records that could not be read.
    pub left: usize,
}

/// The worker's lock, held until it is dropped or the process ends.
#[derive(Debug)]
pub struct WorkerLock {
    _lock: cw_fs::Lock,
    /// The store's [`RUNS_DIR`].
    #[cfg(unix)]
    runs: PathBuf,
}

impl WorkerLock {
    /// Remove the working folders that earlier workers of this store put on
    /// record and did not remove, and say how many went and how many
    /// records are left. The lock proves that no worker of this store is
    /// using one. A worker passes `before`, which leaves a folder made
    /// since then alone: time for a provider that outlived a killed worker.
    /// `summaries off` passes `None`: nobody waits for such a run then.
    ///
    /// A folder is removed only when what is at its recorded path is still
    /// the directory that was made: not a link, owned by this user, with
    /// the same device and inode. Anything else is left as it is and only
    /// its record goes. A record that cannot be read is left too.
    ///
    /// # Errors
    ///
    /// The store's errors when the folder of records is not this user's
    /// private directory, or cannot be listed.
    #[cfg(unix)]
    pub fn remove_left_workdirs(&self, before: Option<OffsetDateTime>) -> Result<Swept> {
        let mut swept = Swept::default();
        if !cw_fs::inspect_dir(&self.runs)? {
            return Ok(swept);
        }
        let owner = file::owner(&self.runs)?;
        for record in records(&self.runs)? {
            let run = RunRecord::read(&record);
            let due = run
                .as_ref()
                .filter(|run| before.is_none_or(|before| run.made < before));
            let gone = due.is_some_and(|run| {
                match file::remove_left_workdir(&run.workdir(), owner) {
                    file::Left::Removed => {
                        swept.removed += 1;
                        true
                    }
                    file::Left::Gone | file::Left::NotOurs => true,
                    // Still there: the next worker tries again.
                    file::Left::Kept => false,
                }
            });
            if !gone || cw_fs::remove(&record).is_err() {
                swept.left += 1;
            }
        }
        Ok(swept)
    }

    /// Nothing is recorded off Unix, so nothing is left to remove.
    ///
    /// # Errors
    ///
    /// Never.
    #[cfg(not(unix))]
    pub fn remove_left_workdirs(&self, _before: Option<OffsetDateTime>) -> Result<Swept> {
        Ok(Swept::default())
    }
}

/// One working folder a worker made, as its record under [`RUNS_DIR`]
/// holds it.
#[cfg(unix)]
#[derive(Debug, Serialize, Deserialize)]
struct RunRecord {
    /// The folder's physical path.
    path: PathBuf,
    device: u64,
    inode: u64,
    /// When the worker made it, by the worker's clock.
    #[serde(with = "time::serde::rfc3339")]
    made: OffsetDateTime,
}

#[cfg(unix)]
impl RunRecord {
    fn read(record: &Path) -> Option<Self> {
        let bytes = cw_fs::read(record, RUN_RECORD_CAP).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn workdir(&self) -> file::Workdir {
        file::Workdir {
            path: self.path.clone(),
            device: self.device,
            inode: self.inode,
        }
    }
}

/// What taking the worker's lock found.
#[derive(Debug)]
pub enum WorkerTurn {
    /// No other worker runs: this one holds the lock.
    Ours(WorkerLock),
    /// Another worker holds it.
    Taken {
        /// The other worker's process id and when it began, where the lock
        /// file's record of them could be read.
        holder: Option<String>,
    },
}

impl Store {
    /// Run `work` as [`crate::with_private_workdir`] does, with the folder
    /// on record under the root from before `work` runs until the folder
    /// is removed: a worker's own run. `made` is the worker's time. Should
    /// the worker end before `work` returns, the record lets a later worker
    /// remove the folder ([`WorkerLock::remove_left_workdirs`]).
    ///
    /// # Errors
    ///
    /// Returns the error of creating the folder or of writing its record,
    /// before `work` is called.
    #[cfg(unix)]
    pub fn with_recorded_workdir<T>(
        &self,
        made: OffsetDateTime,
        work: impl FnOnce(&Path) -> T,
    ) -> io::Result<T> {
        let (dir, workdir) = file::private_workdir()?;
        let record = self
            .record_run(&workdir, made)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let done = work(&workdir.path);
        // A folder that could not be removed stays on record for the next
        // worker.
        if dir.close().is_ok() {
            let _ = cw_fs::remove(&record);
        }
        Ok(done)
    }

    /// Nothing is recorded off Unix, so this runs `work` as
    /// [`crate::with_private_workdir`] does without writing a record.
    ///
    /// # Errors
    ///
    /// Returns the error of creating or resolving the directory, before `work`
    /// is called.
    #[cfg(not(unix))]
    pub fn with_recorded_workdir<T>(
        &self,
        _made: OffsetDateTime,
        work: impl FnOnce(&Path) -> T,
    ) -> io::Result<T> {
        let _ = self;
        file::with_private_workdir(work)
    }

    /// Take the worker's lock without waiting.
    ///
    /// # Errors
    ///
    /// As [`Store::lock_worker_within`].
    pub fn lock_worker(&self) -> Result<WorkerTurn> {
        self.lock_worker_within(Duration::ZERO)
    }

    /// Whether a working folder is on record: a worker is in a run, or one
    /// ended without removing its own.
    ///
    /// # Errors
    ///
    /// The store's errors when the folder of records is not this user's
    /// private directory, or cannot be listed.
    #[cfg(unix)]
    pub fn workdirs_recorded(&self) -> Result<bool> {
        let runs = self.root().join(RUNS_DIR);
        Ok(cw_fs::inspect_dir(&runs)? && !records(&runs)?.is_empty())
    }

    /// Nothing is recorded off Unix.
    ///
    /// # Errors
    ///
    /// Never.
    #[cfg(not(unix))]
    pub fn workdirs_recorded(&self) -> Result<bool> {
        Ok(false)
    }

    /// Take the worker's lock, waiting up to `wait` for a worker that
    /// holds it to end.
    ///
    /// # Errors
    ///
    /// The store's errors when the root or the lock file is not this
    /// user's private file, or cannot be opened.
    pub fn lock_worker_within(&self, wait: Duration) -> Result<WorkerTurn> {
        let root = self.root();
        if !file::inspect_root(root)? {
            cw_fs::create_private_dir(root)?;
        }
        let dir = root.join(LOCKS_DIR);
        if !cw_fs::inspect_dir(&dir)? {
            cw_fs::create_private_dir(&dir)?;
        }
        match cw_fs::Lock::acquire(&dir.join(WORKER_LOCK), LABEL, wait) {
            Ok(lock) => Ok(WorkerTurn::Ours(WorkerLock {
                _lock: lock,
                #[cfg(unix)]
                runs: root.join(RUNS_DIR),
            })),
            Err(cw_fs::Error::Locked { holder, .. }) => Ok(WorkerTurn::Taken {
                holder: holder.map(|holder| holder.to_string()),
            }),
            Err(
                error @ (cw_fs::Error::Io { .. }
                | cw_fs::Error::Symlink { .. }
                | cw_fs::Error::ForeignOwner { .. }
                | cw_fs::Error::Permissions { .. }
                | cw_fs::Error::NotRegular { .. }
                | cw_fs::Error::TooLarge { .. }
                | cw_fs::Error::Reentrant { .. }),
            ) => Err(error.into()),
        }
    }

    /// Put `workdir` on record and return the record's path.
    #[cfg(unix)]
    fn record_run(&self, workdir: &file::Workdir, made: OffsetDateTime) -> Result<PathBuf> {
        let runs = self.root().join(RUNS_DIR);
        if !cw_fs::inspect_dir(&runs)? {
            cw_fs::create_private_dir(&runs)?;
        }
        let name = workdir.path.file_name().unwrap_or_default();
        let mut name = name.to_os_string();
        name.push(RUN_RECORD);
        let record = runs.join(name);
        let run = RunRecord {
            path: workdir.path.clone(),
            device: workdir.device,
            inode: workdir.inode,
            made,
        };
        let line = serde_json::to_vec(&run)
            .map_err(|error| crate::error::Error::io("record", &record, io::Error::other(error)))?;
        cw_fs::create_new(&record, &line)?;
        Ok(record)
    }
}

impl Store {
    /// The worker that holds the lock now, found by reading alone: the
    /// lock is not tried, so a look never makes a worker that starts at
    /// that moment find it taken.
    ///
    /// The kit writes a record when the lock is taken and clears it when
    /// the lock is released. A worker that was killed clears nothing, so
    /// its record counts only while a process of this user has its id. A
    /// later process that got the same id is therefore taken for the
    /// worker, until the next worker writes its own record: what this says
    /// is for telling the user, and nothing decides ownership from it.
    ///
    /// # Errors
    ///
    /// The store's errors when the folder or the lock file is not this
    /// user's private file. A record that is empty, torn or another
    /// program's is no worker.
    pub fn worker_running(&self) -> Result<Option<Running>> {
        let Some(bytes) = file::read_private(&self.root().join(LOCKS_DIR), WORKER_LOCK)? else {
            return Ok(None);
        };
        let Ok(record) = serde_json::from_slice::<Record>(bytes.trim_ascii()) else {
            return Ok(None);
        };
        let Ok(since) = OffsetDateTime::parse(&record.time, &Rfc3339) else {
            return Ok(None);
        };
        Ok(
            (matches!(record.label.as_str(), LABEL | LEGACY_LABEL) && alive(record.pid)).then_some(
                Running {
                    pid: record.pid,
                    since,
                },
            ),
        )
    }
}

/// The records in `runs`, which is known to be this user's private folder.
#[cfg(unix)]
fn records(runs: &Path) -> Result<Vec<PathBuf>> {
    Ok(cw_fs::list(runs)?
        .into_iter()
        .filter(|name| name.ends_with(RUN_RECORD))
        .map(|name| runs.join(name))
        .collect())
}

/// Whether a process of this user has the id `pid`. Another user's
/// process is not the worker: the lock file is this user's alone.
#[cfg(unix)]
fn alive(pid: u32) -> bool {
    i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
        .is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok())
}

#[cfg(not(unix))]
fn alive(_pid: u32) -> bool {
    false
}
