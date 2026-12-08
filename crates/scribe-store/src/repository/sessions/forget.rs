//! Tombstone reads and the ordered steps of a session forget.

use std::num::NonZeroU64;
use std::path::Path;
use time::OffsetDateTime;

use super::{Sessions, rows};
use crate::driver::sqlite::{Conn, OptionalExtension, db_error, quoted, stamp, truncate_wal_of};
use crate::repository::ReadWrite;
use crate::repository::messages::optimize_fts;
use crate::{Error, Result, SessionId};

/// What [`crate::repository::Sessions::erase`] erased of a session.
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
    /// Erase the session's rows, archives, documents and memory in the write under
    /// way, registering it first when it has no `s-<n>` (`number`).
    ///
    /// # Errors
    ///
    /// [`Error::SessionNotFound`] when it has no row, and the store's write
    /// errors.
    pub fn erase(
        &self,
        id: &SessionId,
        number: Option<NonZeroU64>,
        now: OffsetDateTime,
        documents: impl FnOnce() -> Result<bool>,
    ) -> Result<SessionErasure> {
        let (erased, already, changed, files) = self.context.step("write to", |conn, path| {
            if number.is_none() {
                register(conn, path, id)?;
            }
            let (files, archive_changed) =
                crate::legacy::forget::scrub_session(conn, path, id, number)?;
            let (erased, already, mut changed) =
                erase(conn, path, id, now)?.ok_or_else(|| Error::SessionNotFound {
                    id: id.clone(),
                    path: path.to_path_buf(),
                })?;
            changed |= documents()?;
            changed |= self
                .context
                .memory
                .erase_session(self.context.conn, id, now)?;
            changed |= archive_changed;
            if changed || files > 0 {
                truncate_wal_of(self.context.read.root, self.context.read.lock_wait)?;
            }
            Ok((erased, already, changed, files))
        })?;
        Ok(SessionErasure {
            messages: erased.messages,
            segments: erased.segments,
            was_on: erased.was_on,
            already,
            changed,
            files,
        })
    }
}

/// What the live session erasure removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Erased {
    /// Its `messages` rows deleted.
    pub messages: usize,
    /// Its segment rows deleted.
    pub segments: usize,
    /// Whether it was switched on, and is now off.
    pub was_on: bool,
}

/// Allocate an id for a session previously known only by a handoff or membership.
fn register(conn: &Conn, db: &Path, id: &SessionId) -> Result<()> {
    conn.execute(
        "INSERT INTO sessions(provider_session, has_record, has_switch) VALUES (?1, 0, 0)
         ON CONFLICT(provider_session) DO NOTHING",
        [id.as_str()],
    )
    .map_err(|e| db_error("register a session in", db, e))?;
    Ok(())
}

/// Erase the session and its directly owned rows. A tombstone keeps both
/// ids and the first forget timestamp. Reapplying also cleans residue from
/// older versions and reports whether that cleanup changed anything.
fn erase(
    conn: &Conn,
    db: &Path,
    id: &SessionId,
    now: OffsetDateTime,
) -> Result<Option<(Erased, bool, bool)>> {
    let err = |e| db_error("forget a session in", db, e);
    let row: Option<(i64, bool, bool)> = conn
        .query_row(
            "SELECT id, forgotten IS NOT NULL, coalesce(sw_on, 0) FROM sessions
             WHERE provider_session = ?1",
            [id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(err)?;
    let Some((n, already, was_on)) = row else {
        return Ok(None);
    };
    let messages = conn
        .execute("DELETE FROM messages WHERE session = ?1", [id.as_str()])
        .map_err(err)?;
    let segments = conn
        .execute("DELETE FROM segments WHERE session = ?1", [n])
        .map_err(err)?;
    let mut changed = messages + segments;
    for table in ["session_terms", "rebuild_checkpoints", "session_links"] {
        changed += conn
            .execute(&format!("DELETE FROM {table} WHERE session = ?1"), [n])
            .map_err(err)?;
    }
    for (table, key) in [
        ("now_pending", "session"),
        ("pass_signals", "session"),
        ("codex_cursors", "session"),
        ("marks", "session"),
    ] {
        changed += conn
            .execute(
                &format!("DELETE FROM {table} WHERE {key} = ?1"),
                [id.as_str()],
            )
            .map_err(err)?;
    }
    changed += crate::repository::groups::erase_session_rows(conn, db, id, now)?;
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
    let clear = rows::RECORD
        .iter()
        .map(|(name, _)| format!("{} = NULL", quoted(name)))
        .chain(
            rows::SWITCH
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
            (n, stamp(now)),
        )
        .map_err(err)?;
    if messages > 0 {
        optimize_fts(conn).map_err(err)?;
    }
    Ok(Some((
        Erased {
            messages,
            segments,
            was_on,
        },
        already,
        changed > 0,
    )))
}
