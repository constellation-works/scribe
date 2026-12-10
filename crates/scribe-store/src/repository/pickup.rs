//! `pickups.json`: consumers' notes on action entries
//! (docs/design/0-scribe/2_design.md §4.6).

use super::{Access, Pickups, ReadWrite, document};
use crate::Pickup;
use crate::driver::sqlite::db_error;
use crate::error::Result;

impl<A: Access> Pickups<'_, A> {
    /// Every pickup, oldest first; none for a missing store. Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn all(&self) -> Result<Vec<Pickup>> {
        A::read_context(&self.context).read_or_empty(document::pickups)
    }
}

/// The writes, on the repository a [`Tx`](super::Tx) gives: a
/// [`Snapshot`](super::Snapshot)'s cannot write.
impl Pickups<'_, ReadWrite> {
    /// Replace the pickups, in the write under way.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put_all(&self, pickups: &[Pickup]) -> Result<()> {
        self.context.step("write to", |conn, path| {
            document::put_pickups(conn, path, pickups, |error| {
                db_error("write pickups to", path, error)
            })
        })
    }
}
