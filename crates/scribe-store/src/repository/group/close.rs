//! The rows a group close reads and writes: its evidence, the opener's seat
//! chain and the close itself. The close's flow and its refusals are the
//! caller's (`scribe-core`'s group app).

use time::OffsetDateTime;

use super::membership::{GroupRows, ReadGroupRows, RowError, Rows, active};
use crate::driver::sqlite::schema::LINKED_CLOSE_VERSION;
use crate::driver::sqlite::{OptionalExtension, SqlFailure, SqlResult, db_error, params, stamp};
use crate::{Error, FormationHandoff, Related};

const MEMBERS: &str = "SELECT gm.session FROM group_members gm WHERE gm.group_id = ?1
                   AND NOT EXISTS (SELECT 1 FROM sessions s
                       WHERE s.provider_session = gm.session AND s.forgotten IS NOT NULL)";

/// A group's row as a close reads it ([`ReadGroupRows::header`]).
#[derive(Debug)]
pub struct CloseHeader {
    /// The session that opened the group.
    pub opener: String,
    /// Whether the group is open.
    pub open: bool,
    /// The first 500 characters of its title.
    pub title: String,
    /// Its related references, as stored.
    pub related: String,
    /// The Formation handoff it records, as stored.
    pub formation_handoff: Option<String>,
}

impl ReadGroupRows<'_> {
    /// Group `n`'s row as a close reads it.
    pub fn header(&self, count: i64) -> Rows<Option<CloseHeader>> {
        let handoff = if self.version >= LINKED_CLOSE_VERSION {
            "formation_handoff"
        } else {
            "NULL"
        };
        self.conn
            .query_row(
                &format!(
                    "SELECT opener, closed IS NULL, substr(title, 1, 500), related, {handoff}
                     FROM groups WHERE id = ?1"
                ),
                [count],
                |row| {
                    Ok(CloseHeader {
                        opener: row.get(0)?,
                        open: row.get(1)?,
                        title: row.get(2)?,
                        related: row.get(3)?,
                        formation_handoff: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(|error| self.evidence_fail(error))
    }

    /// Whether `caller` is the active member of the chain in group `n` that
    /// contains `opener`, and every row from `opener`'s to its own continued
    /// the one before it after a verified clear. A store below version 41
    /// recorded no such proof.
    pub fn continues_opener(&self, count: i64, caller: &str, opener: &str) -> Rows<bool> {
        if self.version < LINKED_CLOSE_VERSION {
            return Ok(false);
        }
        self.conn
            .query_row(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM group_members m
                 JOIN group_members o ON o.group_id = m.group_id AND o.seat = m.seat
                 WHERE m.group_id = ?1 AND m.session = ?2 AND o.session = ?3
                   AND o.position < m.position AND {}
                   AND NOT EXISTS (SELECT 1 FROM group_members step
                       WHERE step.group_id = m.group_id AND step.seat = m.seat
                         AND step.position > o.position AND step.position <= m.position
                         AND step.cleared = 0))",
                    active(self.version)
                ),
                params![count, caller, opener],
                |row| row.get(0),
            )
            .map_err(|error| {
                RowError(db_error(
                    "read seat chain for group close from",
                    self.path,
                    error,
                ))
            })
    }

    /// Decode a group's stored related references.
    pub fn related(&self, stored: &str) -> Rows<Vec<Related>> {
        Ok(serde_json::from_str(stored).map_err(|error| Error::corrupt(self.path, error))?)
    }

    /// The newest active handoffs of group `n`'s unforgotten members: id and
    /// the first 1200 characters, at most 16.
    pub fn member_handoffs(&self, count: i64) -> Rows<Vec<(String, String)>> {
        let mut handoffs = self
            .conn
            .prepare(&format!(
                "SELECT e.id, substr(e.content, 1, 1200) FROM entries e
         WHERE e.tag = 'handoff' AND e.status = 'active' AND EXISTS (
             SELECT 1 FROM json_each(e.related)
             WHERE substr(value, 1, 8) = 'session:' AND substr(value, 9) IN ({MEMBERS})
         )
         ORDER BY julianday(e.created) DESC, e.n DESC LIMIT 16",
            ))
            .map_err(|error| self.evidence_fail(error))?;
        handoffs
            .query_map([count], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|error| self.evidence_fail(error))?
            .collect::<SqlResult<Vec<_>>>()
            .map_err(|error| self.evidence_fail(error))
    }

    /// The newest typed turns of group `n`'s unforgotten members: session,
    /// message id and text, bounded, at most 32.
    pub fn member_turns(&self, count: i64) -> Rows<Vec<(String, String, String)>> {
        let mut turns = self
            .conn
            .prepare(&format!(
                "SELECT session, substr(message, 1, 128), substr(text, 1, 500) FROM messages
         WHERE role = 'user' AND session IN ({MEMBERS})
         ORDER BY julianday(at) DESC, id DESC LIMIT 32",
            ))
            .map_err(|error| self.evidence_fail(error))?;
        turns
            .query_map([count], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(|error| self.evidence_fail(error))?
            .collect::<SqlResult<Vec<_>>>()
            .map_err(|error| self.evidence_fail(error))
    }

    fn evidence_fail(&self, error: SqlFailure) -> RowError {
        RowError(db_error(
            "read evidence for group close from",
            self.path,
            error,
        ))
    }
}

impl GroupRows<'_> {
    /// Close group `n` at `now` with `summary`.
    pub fn set_closed(&self, count: i64, now: OffsetDateTime, summary: Option<&str>) -> Rows<()> {
        self.conn
            .execute(
                "UPDATE groups SET closed = ?2, summary = ?3 WHERE id = ?1",
                params![count, stamp(now), summary],
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }

    /// Record `handoff` on group `n`, and close it at `now` if it is open.
    pub fn set_formation_handoff(
        &self,
        count: i64,
        now: OffsetDateTime,
        handoff: &FormationHandoff,
    ) -> Rows<()> {
        self.conn
            .execute(
                "UPDATE groups SET closed = COALESCE(closed, ?2), formation_handoff = ?3
                 WHERE id = ?1 AND formation_handoff IS NULL",
                params![count, stamp(now), handoff.to_string()],
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }
}
