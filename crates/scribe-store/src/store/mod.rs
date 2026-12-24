//! The store facade and coordination across record families.

mod export;
#[cfg(feature = "test-support")]
mod seed;
mod sign_in;
mod snapshot;
pub(crate) mod tx;
mod worker;

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::contract::session::SessionId;
use crate::driver::{file, sqlite};
use crate::error::Result;
use crate::legacy::refuse;
use crate::repository::session::{self, SessionLock};

pub use export::{ExportCounts, ExportFormat, HookRun};
pub use sign_in::{SIGN_IN_DIR, SignIn, SignInFile};
pub use snapshot::Snapshot;
pub use tx::Tx;
pub use worker::{Running, Swept, WorkerLock, WorkerTurn};

/// A scribe store rooted at one data directory.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
    lock_wait: Duration,
}

impl Store {
    /// A store at `root`. Performs no I/O. The caller resolves `root`
    /// (STD-02 R3): this crate never reads the environment or the home
    /// directory.
    pub fn open(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            lock_wait: sqlite::DEFAULT_LOCK_WAIT,
        }
    }

    /// Override how long a writer waits for the lock.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_lock_wait(mut self, wait: Duration) -> Self {
        self.lock_wait = wait;
        self
    }

    /// The kit log shares the store root, including when the root itself is a link.
    ///
    /// # Errors
    ///
    /// Returns the I/O error if the root cannot be resolved.
    pub fn audit_root(&self) -> Result<PathBuf> {
        Ok(file::resolve_root(&self.root)?.unwrap_or_else(|| self.root.clone()))
    }

    /// Check compatibility without writing or taking a lock before audit admission.
    ///
    /// # Errors
    ///
    /// Returns a store error if compatibility cannot be established.
    pub fn preflight(&self) -> Result<()> {
        if !file::inspect_root(&self.root)? {
            return Ok(());
        }
        let started = std::time::Instant::now();
        sqlite::database(&self.root, self.lock_wait)
            .preflight()
            .map_err(|error| sqlite::from_sqlite_error(error, started))?;
        self.read().context().check_stamp()
    }

    /// Check compatibility before an audited write, preserving legacy databases.
    ///
    /// # Errors
    ///
    /// Returns a store error if compatibility cannot be established.
    pub fn preflight_write(&self) -> Result<()> {
        self.preflight()?;
        refuse::refuse_before_write(&self.root, self.lock_wait)
    }

    /// The data directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The lock wait used by test support.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn lock_wait(&self) -> Duration {
        self.lock_wait
    }

    /// Serialize Codex prompt ingestion for one session across lifecycle hooks.
    pub fn lock_codex_ingestion(&self, id: &SessionId) -> Result<SessionLock> {
        session::lock_codex_ingestion(self.root(), self.lock_wait, id)
    }
}
