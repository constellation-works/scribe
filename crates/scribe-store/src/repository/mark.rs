//! `marks.json`: each `#scribe` annotation marker's outcome
//! (docs/design/0-scribe/2_design.md §14.5).

use super::{Access, Marks, ReadWrite, document};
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
            .filter(|record| record.session == *session)
            .collect())
    }

    /// Every marker outcome, in order.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn all(&self) -> Result<Vec<MarkRecord>> {
        A::read_context(&self.context).read_or_empty(document::marks)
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
            .filter(|record| {
                record.uncataloged() && session.is_none_or(|session| record.session == *session)
            })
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
            document::put_marks(conn, path, marks, |error| {
                db_error("write marks to", path, error)
            })
        })
    }
}
