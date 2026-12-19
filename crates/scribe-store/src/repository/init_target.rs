//! `init_targets`: the projects `scribe init` set up through this root, the
//! only projects `scribe update` converges (docs/guide/update.md).

use std::path::Path;

use super::{Access, InitTargets, ReadWrite};
use crate::Provider;
use crate::driver::sqlite::schema::INIT_TARGETS_VERSION;
use crate::driver::sqlite::{db_error, params};
use crate::error::Result;

impl<A: Access> InitTargets<'_, A> {
    /// Whether `scribe init` recorded `target`, a canonical project
    /// directory, for `provider`. A root with no database, or one from
    /// before the record existed, has recorded none. Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn contains(&self, provider: Provider, target: &Path) -> Result<bool> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(false);
        }
        let (found, _) = context.read_with(|conn, version, path| {
            if version < INIT_TARGETS_VERSION {
                return Ok(false);
            }
            conn.query_row(
                "SELECT EXISTS (
                     SELECT 1 FROM init_targets WHERE provider = ?1 AND target = ?2
                 )",
                params![provider.as_str(), target.as_os_str().as_encoded_bytes()],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|error| db_error("read init targets from", path, error))
        })?;
        Ok(found)
    }
}

/// The writes, on the repository a [`Tx`](super::Tx) gives: a
/// [`Snapshot`](super::Snapshot)'s cannot write.
impl InitTargets<'_, ReadWrite> {
    /// Record `target`, a canonical project directory, for `provider`, in
    /// the write under way. Returns whether it was not recorded before.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn record(&self, provider: Provider, target: &Path) -> Result<bool> {
        self.context.step("write to", |conn, path| {
            conn.execute(
                "INSERT OR IGNORE INTO init_targets (provider, target) VALUES (?1, ?2)",
                params![provider.as_str(), target.as_os_str().as_encoded_bytes()],
            )
            .map(|inserted| inserted == 1)
            .map_err(|error| db_error("record an init target in", path, error))
        })
    }
}
