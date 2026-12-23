//! The lock one worker holds from its start to its end
//! (docs/design/worker/2_design.md §2): the kit's advisory lock on one file
//! per store that is created once and never deleted. The operating system
//! releases it when the worker's process ends for any reason, so the next
//! worker never guesses whether the last one is dead. The file is opened
//! close-on-exec, so the provider a worker starts does not hold it.

use std::time::Duration;

use super::Store;
use crate::driver::file;
use crate::error::Result;

/// The folder under the root that holds the store's lock files.
const LOCKS_DIR: &str = "locks";

/// The worker's lock file in [`LOCKS_DIR`].
const WORKER_LOCK: &str = "worker.lock";

/// What the lock file says its holder is doing.
const LABEL: &str = "scribe work";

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
