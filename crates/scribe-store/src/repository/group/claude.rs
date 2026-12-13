//! Incremental Claude group capture, scoped to one membership position.

use std::path::Path;

use super::membership::{CaptureState, GroupRows, ReadGroupRows, RowError, Rows, capture_state};
use crate::ClaudeSeen;
use crate::SessionId;
use crate::driver::sqlite::{Conn, OptionalExtension, SqlStatement, db_error};
use crate::error::Result;

/// Byte progress in a checked Claude transcript. Local file identities
/// and boundary hashes are rebuildable and are excluded from exports.
#[derive(PartialEq, Eq)]
pub struct ClaudeCapturePosition {
    /// Device and inode of the checked file.
    pub file_id: String,
    /// Next byte after the last processed JSONL record.
    pub offset: i64,
    /// Modification time observed while reading the file.
    pub modified: String,
    /// Hash of bounded samples at the start and processed end.
    pub boundary: String,
}

/// The membership and progress a hook observed before reading its transcript.
#[derive(PartialEq, Eq)]
pub struct ClaudeGroupCapture {
    member: CaptureState,
    progress: Option<ClaudeCapturePosition>,
}

impl ClaudeGroupCapture {
    /// Where the hook can resume after checking the open file.
    #[must_use]
    pub fn progress(&self) -> Option<&ClaudeCapturePosition> {
        self.progress.as_ref()
    }

    /// The membership the hook observed.
    #[must_use]
    pub fn member(&self) -> &CaptureState {
        &self.member
    }
}

impl ReadGroupRows<'_> {
    /// `session`'s capture row and its Claude transcript progress.
    pub fn claude_snapshot(&self, session: &SessionId) -> Rows<Option<ClaudeGroupCapture>> {
        snapshot(self.conn, self.version, self.path, session).map_err(RowError)
    }
}

impl GroupRows<'_> {
    /// Keep membership row `position`'s byte progress in its transcript.
    pub fn save_progress(&self, position: i64, at: &ClaudeCapturePosition) -> Rows<()> {
        self.conn
            .execute(
                "INSERT INTO group_claude_progress (position, file_id, offset, modified, boundary)
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(position) DO UPDATE SET
                 file_id = excluded.file_id, offset = excluded.offset,
                 modified = excluded.modified, boundary = excluded.boundary",
                (position, &at.file_id, at.offset, &at.modified, &at.boundary),
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }

    /// Keep the hashed ids membership row `position` has now seen.
    pub fn save_seen(&self, position: i64, seen: Vec<(String, ClaudeSeen)>) -> Rows<()> {
        let mut save = self
            .conn
            .prepare(
                "INSERT INTO group_claude_seen (position, id_hash, permitted, message)
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT(position, id_hash) DO UPDATE SET
                 permitted = excluded.permitted, message = excluded.message",
            )
            .map_err(|error| self.fail(error))?;
        for (id, seen) in seen {
            save.execute((position, id, seen.permitted, seen.message))
                .map_err(|error| self.fail(error))?;
        }
        Ok(())
    }

    /// Delete membership row `position`'s Claude transcript progress.
    pub fn clear_progress(&self, position: i64) -> Rows<()> {
        self.conn
            .execute(
                "DELETE FROM group_claude_progress WHERE position = ?1",
                [position],
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }
}

impl<'c> ReadGroupRows<'c> {
    /// The ids membership row `position` has seen, read one at a time
    /// ([`ClaudeSeenIds::get`]).
    pub fn seen(&self, position: i64) -> Rows<ClaudeSeenIds<'_, 'c>> {
        let lookup = self
            .conn
            .prepare(
                "SELECT permitted, message FROM group_claude_seen
                 WHERE position = ?1 AND id_hash = ?2",
            )
            .map_err(|error| self.fail(error))?;
        Ok(ClaudeSeenIds {
            rows: self,
            position,
            lookup,
        })
    }
}

/// The message ids one membership row has seen, read through one prepared
/// statement.
pub struct ClaudeSeenIds<'r, 'c> {
    rows: &'r ReadGroupRows<'c>,
    position: i64,
    lookup: SqlStatement<'c>,
}

impl ClaudeSeenIds<'_, '_> {
    /// What the row has seen of the message whose id hashes to `id`; the
    /// default when it has seen nothing of it.
    pub fn get(&mut self, id: &str) -> Rows<ClaudeSeen> {
        self.lookup
            .query_row((self.position, id), |row| {
                Ok(ClaudeSeen {
                    permitted: row.get(0)?,
                    message: row.get(1)?,
                })
            })
            .optional()
            .map(|seen| seen.unwrap_or_default())
            .map_err(|error| self.rows.fail(error))
    }
}

fn snapshot(
    conn: &Conn,
    version: u32,
    path: &Path,
    session: &SessionId,
) -> Result<Option<ClaudeGroupCapture>> {
    let Some(member) = capture_state(conn, version, path, session)? else {
        return Ok(None);
    };
    let progress = if version >= 15 {
        conn.query_row(
            "SELECT file_id, offset, modified, boundary FROM group_claude_progress WHERE position = ?1",
            [member.position],
            |row| Ok(ClaudeCapturePosition {
                file_id: row.get(0)?,
                offset: row.get(1)?,
                modified: row.get(2)?,
                boundary: row.get(3)?,
            }),
        ).optional().map_err(|error| db_error("read Claude group progress from", path, error))?
    } else {
        None
    };
    Ok(Some(ClaudeGroupCapture { member, progress }))
}
