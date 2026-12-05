//! `scribe store migrate`'s refusals: the rule the store's import runs
//! inside its write, before anything is imported
//! ([`Store::import_file_store`]).

use time::OffsetDateTime;

use super::rules;
use crate::{ImportFacts, Result, Store};

/// `store migrate` in the store tests' call syntax. Only for tests.
#[cfg(any(test, feature = "test-support"))]
pub trait MigrateTestWrites {
    /// `store migrate` at `now`.
    ///
    /// # Errors
    ///
    /// As [`migrate`].
    fn migrate_store(&self, now: OffsetDateTime) -> Result<crate::Imported>;
}

#[cfg(any(test, feature = "test-support"))]
impl MigrateTestWrites for Store {
    fn migrate_store(&self, now: OffsetDateTime) -> Result<crate::Imported> {
        migrate(self, now, || Ok(Vec::new()))
    }
}

/// Refuse `store migrate` when no work is pending. Before importing an
/// archive also require inactive switches and no pending rebuild checkpoint.
///
/// # Errors
///
/// `migrate_blocked`, and the store's read errors.
pub(crate) fn check_migrate(facts: &ImportFacts<'_>) -> Result<()> {
    if !facts.archives_pending()? {
        return rules::check_migrate_pending(facts.legacy_now_pending()?);
    }
    rules::check_migrate_none_on(&facts.control()?)?;
    let checkpoints = facts.checkpoint_files()?;
    rules::check_migrate_no_checkpoint(checkpoints.first().map(|(id, path)| (id, path.as_path())))
}

/// `store migrate` at `now`: the import, refused first by [`check_migrate`]
/// inside its write.
///
/// # Errors
///
/// `migrate_blocked`; `store_corrupt` for a file store whose records never
/// moved; store failures.
pub(crate) fn migrate(
    store: &Store,
    now: OffsetDateTime,
    known_names: impl FnOnce() -> Result<Vec<String>>,
) -> Result<crate::Imported> {
    store.import_file_store(now, known_names, check_migrate)
}
