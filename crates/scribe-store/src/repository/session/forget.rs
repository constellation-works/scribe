//! Tombstone reads and the ordered steps of a session forget.

use time::OffsetDateTime;

use super::{Sessions, row};
use crate::driver::sqlite::{Conn, OptionalExtension, db_error, quoted, stamp};
use crate::repository::ReadWrite;
use crate::repository::group;
use crate::repository::message::optimize_fts;
use crate::{Error, Result, SessionId};

/// What [`crate::Tx::erase_session`] erased of a session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionErasure {
    /// Stored messages deleted.
    pub messages: usize,
    /// Segments deleted.
    pub segments: usize,
    /// Whether it was switched on, and is now off.
    pub was_on: bool,
    /// Whether it was forgotten before.
    pub already: bool,
    /// Whether anything changed.
    pub changed: bool,
    /// Archived records erased.
    pub files: usize,
}

impl Sessions<'_, ReadWrite> {
    /// Allocate an id for a session previously known only by a handoff or membership.
    pub(crate) fn register_for_forget(&self, conn: &Conn, id: &SessionId) -> Result<()> {
        let db = self.context.path;
        conn.execute(
            "INSERT INTO sessions(provider_session, has_record, has_switch) VALUES (?1, 0, 0)
             ON CONFLICT(provider_session) DO NOTHING",
            [id.as_str()],
        )
        .map_err(|error| db_error("register a session in", db, error))?;
        Ok(())
    }

    /// Erase the session and its directly owned rows. A tombstone keeps both
    /// ids and the first forget timestamp. Reapplying also cleans residue from
    /// older versions and reports whether that cleanup changed anything.
    pub(crate) fn erase_rows(
        &self,
        conn: &Conn,
        id: &SessionId,
        now: OffsetDateTime,
    ) -> Result<SessionErasure> {
        let db = self.context.path;
        let err = |error| db_error("forget a session in", db, error);
        let row: Option<(i64, bool, bool)> = conn
            .query_row(
                "SELECT id, forgotten IS NOT NULL, coalesce(sw_on, 0) FROM sessions
                 WHERE provider_session = ?1",
                [id.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((count, already, was_on)) = row else {
            return Err(Error::SessionNotFound {
                id: id.clone(),
                path: db.to_path_buf(),
            });
        };
        let messages = conn
            .execute("DELETE FROM messages WHERE session = ?1", [id.as_str()])
            .map_err(err)?;
        let segments = conn
            .execute("DELETE FROM segments WHERE session = ?1", [count])
            .map_err(err)?;
        let mut changed = messages + segments;
        for table in ["session_terms", "rebuild_checkpoints", "session_links"] {
            changed += conn
                .execute(&format!("DELETE FROM {table} WHERE session = ?1"), [count])
                .map_err(err)?;
        }
        for (table, key) in [
            ("now_pending", "session"),
            ("pass_signals", "session"),
            ("codex_cursors", "session"),
            ("pass_failures", "session"),
            ("session_unread", "session"),
            ("marks", "session"),
            ("message_coverage", "session"),
            ("forgotten_messages", "session"),
            ("message_places", "session"),
            ("message_seen", "session"),
        ] {
            changed += conn
                .execute(
                    &format!("DELETE FROM {table} WHERE {key} = ?1"),
                    [id.as_str()],
                )
                .map_err(err)?;
        }
        changed += group::erase_session_rows(conn, db, id, now)?;
        changed += conn
            .execute(
                "DELETE FROM session_links WHERE type = 'continues' AND target = ?1",
                [id.as_str()],
            )
            .map_err(err)?;
        changed += conn
            .execute(
                "UPDATE sessions SET sw_pending_links = (SELECT json_group_array(json(link.value))
                 FROM json_each(sw_pending_links) AS link
                 WHERE NOT (link.value ->> 'type' = 'continues' AND link.value ->> 'session' = ?1))
             WHERE EXISTS (SELECT 1 FROM json_each(sw_pending_links) AS link
                 WHERE link.value ->> 'type' = 'continues' AND link.value ->> 'session' = ?1)",
                [id.as_str()],
            )
            .map_err(err)?;
        let clear = row::RECORD
            .iter()
            .map(|(name, _)| format!("{} = NULL", quoted(name)))
            .chain(
                row::SWITCH
                    .iter()
                    .map(|(name, _)| format!("sw_{name} = NULL")),
            )
            .collect::<Vec<_>>()
            .join(", ");
        changed += conn
            .execute(
                &format!(
                    "UPDATE sessions SET forgotten = coalesce(forgotten, ?2),
                 has_record = 0, has_switch = 0, summary = NULL, goals = NULL, next = NULL, {clear}
                 WHERE id = ?1 AND (forgotten IS NULL OR has_record = 1 OR has_switch = 1)"
                ),
                (count, stamp(now)),
            )
            .map_err(err)?;
        if messages > 0 {
            optimize_fts(conn).map_err(err)?;
        }
        Ok(SessionErasure {
            messages,
            segments,
            was_on,
            already,
            changed: changed > 0,
            files: 0,
        })
    }
}
