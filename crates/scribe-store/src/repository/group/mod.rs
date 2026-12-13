//! The group repository: session groups, their seats and their rows.

mod claude;
mod close;
mod membership;
mod roster;

use std::path::Path;

use super::{Access, ReadContext, ReadOnly, ReadWrite, message};
use crate::contract::group::number;
use crate::driver::sqlite::{Conn, OptionalExtension, SqlResult, db_error};
use crate::error::{Error, Result, WriteRefusal, refusal};
use crate::group::Group;
use crate::message::MessageSearch;
use crate::{LastGroup, Project, SessionId};

pub use claude::{ClaudeCapturePosition, ClaudeGroupCapture, ClaudeSeenIds};
pub use close::CloseHeader;
pub(crate) use membership::erase_session_rows;
pub use membership::{CaptureState, GroupRows, MemberWindow, ReadGroupRows, RowError};

/// Session groups and their seats.
///
/// Reads take any [`Access`]; writes need [`ReadWrite`], the capability only
/// a [`Tx`](crate::Tx) gives.
#[derive(Clone, Copy, Debug)]
pub struct Groups<'s, A: Access = ReadOnly> {
    pub(super) context: A::Context<'s>,
}

impl<A: Access> Groups<'_, A> {
    /// Every group, newest first, with seats and their active handoffs.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn all(&self) -> Result<Vec<Group>> {
        self.read_groups(|conn, version, path| roster::read(conn, version, path, None))
    }

    /// One group by exact id or unique prefix.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn get(&self, id: &str) -> Result<Group> {
        let count = self.number(id)?;
        self.read_groups(|conn, version, path| roster::read(conn, version, path, Some(count)))?
            .pop()
            .ok_or_else(|| self.missing_group(id))
    }

    /// The number of the group an open project slug, an exact id or a
    /// unique id prefix names.
    ///
    /// # Errors
    ///
    /// `group_not_found` naming the place searched, `id_ambiguous`, and the
    /// store's read errors.
    pub fn number(&self, input: &str) -> Result<i64> {
        // Open project slugs take precedence over id prefixes.
        let slug = self.read_groups(|conn, version, path| {
            if version < 12 {
                return Ok(None);
            }
            conn.query_row(
                "SELECT id FROM groups WHERE slug = ?1 ORDER BY closed IS NULL DESC, id DESC LIMIT 1",
                [input],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| db_error("read group slug from", path, error))
        })?;
        if let Some(count) = slug {
            return Ok(count);
        }
        // An exact id wins, including when a longer id starts with it.
        let ids = self.read_groups(|conn, _version, path| {
            let fail = |error| db_error("read group ids from", path, error);
            let mut query = conn
                .prepare(
                    "SELECT 'g-' || id FROM groups WHERE instr('g-' || id, ?1) = 1 ORDER BY id",
                )
                .map_err(fail)?;
            query
                .query_map([input], |row| row.get::<_, String>(0))
                .map_err(fail)?
                .collect::<SqlResult<Vec<_>>>()
                .map_err(fail)
        })?;
        if ids.is_empty() && number(input).is_some() {
            return Err(self.missing_group(input));
        }
        super::id::resolve_prefix(input, &ids)?
            .as_deref()
            .and_then(number)
            .ok_or_else(|| self.missing_group(input))
    }

    /// Run `operation` over the group rows in one read; `T::default()` before
    /// the store has groups. `operation` may run twice, the second time on
    /// a read-only copy of the database.
    ///
    /// A snapshot's callback cannot mutate rows:
    ///
    /// ```compile_fail
    /// # fn example(snapshot: &scribe_store::Snapshot<'_>, now: time::OffsetDateTime) {
    /// let _ = snapshot.groups().read_rows(|rows| rows.set_closed(1, now, None));
    /// # }
    /// ```
    ///
    /// ```compile_fail
    /// # fn example(
    /// #     snapshot: &scribe_store::Snapshot<'_>,
    /// #     draft: &scribe_store::NewGroup,
    /// #     opener: &scribe_store::session::SessionId,
    /// #     now: time::OffsetDateTime,
    /// # ) {
    /// let _ = snapshot.groups().read_rows(|rows| rows.insert_group(draft, opener, now));
    /// # }
    /// ```
    ///
    /// ```compile_fail
    /// # fn example(snapshot: &scribe_store::Snapshot<'_>) {
    /// let _ = snapshot.groups().read_rows(|rows| rows.clear_summary(1));
    /// # }
    /// ```
    ///
    /// ```compile_fail
    /// # fn example(
    /// #     snapshot: &scribe_store::Snapshot<'_>,
    /// #     session: &scribe_store::session::SessionId,
    /// #     now: time::OffsetDateTime,
    /// # ) {
    /// let _ = snapshot.groups().read_rows(|rows| rows.remove_member(session, now));
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn read_rows<T: Default>(
        &self,
        operation: impl Fn(&ReadGroupRows<'_>) -> std::result::Result<T, RowError>,
    ) -> Result<T> {
        self.read_rows_in_tx("read groups from", operation)
    }

    /// [`Groups::read_rows`] inside one read transaction, so its reads see
    /// one state: the read a group close takes its evidence from. `action`
    /// names the read in a database error.
    ///
    /// ```compile_fail
    /// # fn example(snapshot: &scribe_store::Snapshot<'_>, now: time::OffsetDateTime) {
    /// let _ = snapshot.groups().read_rows_in_tx("read", |rows| rows.set_closed(1, now, None));
    /// # }
    /// ```
    ///
    /// ```compile_fail
    /// # fn example(
    /// #     snapshot: &scribe_store::Snapshot<'_>,
    /// #     draft: &scribe_store::NewGroup,
    /// #     opener: &scribe_store::session::SessionId,
    /// #     now: time::OffsetDateTime,
    /// # ) {
    /// let _ = snapshot
    ///     .groups()
    ///     .read_rows_in_tx("read", |rows| rows.insert_group(draft, opener, now));
    /// # }
    /// ```
    ///
    /// ```compile_fail
    /// # fn example(snapshot: &scribe_store::Snapshot<'_>) {
    /// let _ = snapshot.groups().read_rows_in_tx("read", |rows| rows.clear_summary(1));
    /// # }
    /// ```
    ///
    /// ```compile_fail
    /// # fn example(
    /// #     snapshot: &scribe_store::Snapshot<'_>,
    /// #     session: &scribe_store::session::SessionId,
    /// #     now: time::OffsetDateTime,
    /// # ) {
    /// let _ = snapshot
    ///     .groups()
    ///     .read_rows_in_tx("read", |rows| rows.remove_member(session, now));
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn read_rows_in_tx<T: Default>(
        &self,
        action: &'static str,
        operation: impl Fn(&ReadGroupRows<'_>) -> std::result::Result<T, RowError>,
    ) -> Result<T> {
        self.read_groups(|conn, version, path| {
            operation(&ReadGroupRows {
                conn,
                version,
                path,
                action,
            })
            .map_err(Error::from)
        })
    }

    /// Whether a deferred ancestry check is pending for `session`.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn deferred_ancestry(&self, session: &SessionId) -> Result<bool> {
        self.read_groups(|conn, version, path| {
            if version < 13 {
                return Ok(false);
            }
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM deferred_ancestry WHERE session = ?1)",
                [session.as_str()],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|error| db_error("read deferred ancestry from", path, error))
        })
    }

    /// The most recently opened group in `project`. Reads only.
    pub fn last(&self, project: &Project) -> Result<Option<LastGroup>> {
        self.read_groups(|conn, version, path| {
            let summary = if version >= 11 { "summary" } else { "NULL" };
            conn.query_row(
                &format!(
                    "SELECT id, title, closed, {summary} FROM groups \
                    WHERE project = ?1 ORDER BY id DESC LIMIT 1"
                ),
                [project.as_str()],
                |row| {
                    Ok(LastGroup {
                        id: format!("g-{}", row.get::<_, i64>(0)?),
                        title: row.get(1)?,
                        closed: row.get(2)?,
                        summary: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(|error| db_error("read last group from", path, error))
        })
    }

    /// The stored messages of `group`'s member sessions matching `tokens`.
    /// Reads only.
    pub fn search_messages(&self, group: &str, tokens: &[String]) -> Result<MessageSearch> {
        let count = self.number(group)?;
        message::search_messages(A::read_context(&self.context).root, tokens, Some(count))
    }

    fn read_groups<T: Default>(
        &self,
        operation: impl FnOnce(&Conn, u32, &Path) -> Result<T>,
    ) -> Result<T> {
        let read = A::read_context(&self.context);
        if !read.root_exists()? {
            return Ok(T::default());
        }
        read.check_stamp()?;
        let (result, _) = ReadContext::read_database(read.root, |conn, version, path| {
            if version < 9 {
                Ok(T::default())
            } else {
                operation(conn, version, path)
            }
        })?;
        Ok(result)
    }

    fn missing_group(&self, id: &str) -> Error {
        refusal(
            WriteRefusal::GroupNotFound,
            format!(
                "no group {id} under {}",
                A::read_context(&self.context).root.display()
            ),
        )
    }
}

/// The writes, on the repository a [`Tx`](crate::Tx) gives: a
/// [`Snapshot`](crate::Snapshot)'s cannot write.
impl Groups<'_, ReadWrite> {
    /// Run `operation` over the group rows in one write step, `action`
    /// naming the write in a database error (`"join group in"`), part of
    /// the [`Tx`](crate::Tx)'s write.
    ///
    /// The mutators compile on a [`Tx`](crate::Tx):
    ///
    /// ```
    /// # fn example(
    /// #     tx: &scribe_store::Tx<'_>,
    /// #     draft: &scribe_store::NewGroup,
    /// #     opener: &scribe_store::session::SessionId,
    /// #     session: &scribe_store::session::SessionId,
    /// #     now: time::OffsetDateTime,
    /// # ) {
    /// let _ = tx.groups().rows("write group in", |rows| {
    ///     let n = rows.insert_group(draft, opener, now)?;
    ///     rows.clear_summary(n)?;
    ///     rows.remove_member(session, now)?;
    ///     rows.set_closed(n, now, None)?;
    ///     Ok(())
    /// });
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// `operation`'s error, and the store's write errors.
    pub fn rows<T>(
        &self,
        action: &'static str,
        operation: impl FnOnce(&GroupRows<'_>) -> Result<T>,
    ) -> Result<T> {
        let writer = self.context.conn;
        self.context.step("write to", |conn, path| {
            operation(&GroupRows {
                rows: ReadGroupRows {
                    conn,
                    version: writer.version(),
                    path,
                    action,
                },
                writer,
            })
        })
    }
}
