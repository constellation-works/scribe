//! `marks.json`: each `#scribe` annotation marker's outcome
//! (docs/design/0-scribe/2_design.md §14.5).

use super::{Access, Marks, ReadWrite, documents};
use crate::MarkRecord;
use crate::SessionId;
use crate::driver::sqlite::db_error;
use crate::error::Result;

impl<A: Access> Marks<'_, A> {
    /// Every marker outcome of `session`, in `position` order; none when the
    /// store holds none. Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn of_session(&self, session: &SessionId) -> Result<Vec<MarkRecord>> {
        Ok(self
            .all()?
            .into_iter()
            .filter(|m| m.session == *session)
            .collect())
    }

    /// Every marker outcome, in order.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn all(&self) -> Result<Vec<MarkRecord>> {
        A::read_context(&self.context).read_or_empty(documents::marks)
    }

    /// The markers no entry or answer settled yet ([`MarkRecord::uncataloged`]):
    /// pending a retry, given up after `MAX_ATTEMPTS`, or handed to the agent
    /// (`agent_handoff`), of `session` or of every session, in `position`
    /// order. Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn uncataloged(&self, session: Option<&SessionId>) -> Result<Vec<MarkRecord>> {
        Ok(self
            .all()?
            .into_iter()
            .filter(|m| m.uncataloged() && session.is_none_or(|s| m.session == *s))
            .collect())
    }
}

/// The writes, on the repository a [`Tx`](super::Tx) gives: a
/// [`Snapshot`](super::Snapshot)'s cannot write.
impl Marks<'_, ReadWrite> {
    /// Replace the marks, in the write under way.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put_all(&self, marks: &[MarkRecord]) -> Result<()> {
        self.context.step("write to", |conn, path| {
            documents::put_marks(conn, path, marks, |e| db_error("write marks to", path, e))
        })
    }
}
