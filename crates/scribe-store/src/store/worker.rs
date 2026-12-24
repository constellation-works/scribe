//! The lock one worker holds from its start to its end
//! (docs/design/worker/2_design.md §2): the kit's advisory lock on one file
//! per store that is created once and never deleted. The operating system
//! releases it when the worker's process ends for any reason, so the next
//! worker never guesses whether the last one is dead. The file is opened
//! close-on-exec, so the provider a worker starts does not hold it.

use serde::Deserialize;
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
const LABEL: &str = "scribe work";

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

/// The worker's lock, held until it is dropped or the process ends.
#[derive(Debug)]
pub struct WorkerLock {
    _lock: cw_fs::Lock,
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
    /// Take the worker's lock without waiting.
    ///
    /// # Errors
    ///
    /// The store's errors when the root or the lock file is not this
    /// user's private file, or cannot be opened.
    pub fn lock_worker(&self) -> Result<WorkerTurn> {
        let root = self.root();
        if !file::inspect_root(root)? {
            cw_fs::create_private_dir(root)?;
        }
        let dir = root.join(LOCKS_DIR);
        if !cw_fs::inspect_dir(&dir)? {
            cw_fs::create_private_dir(&dir)?;
        }
        match cw_fs::Lock::acquire(&dir.join(WORKER_LOCK), LABEL, Duration::ZERO) {
            Ok(lock) => Ok(WorkerTurn::Ours(WorkerLock { _lock: lock })),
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
            (record.label == LABEL && alive(record.pid)).then_some(Running {
                pid: record.pid,
                since,
            }),
        )
    }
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
