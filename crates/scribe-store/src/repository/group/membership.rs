//! Group rows, seat membership, and the capture window of each member.

use std::path::Path;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::message;
use crate::driver::sqlite::{
    Conn, OptionalExtension, SqlFailure, SqlResult, WriteConn, db_error, params, stamp,
    truncate_wal,
};
use crate::group::{NewGroup, SeatHold};
use crate::message::NewMessage;
use crate::repository::tombstone::is_forgotten;
use crate::{Error, Label, Project, Redactor, Result, SessionId};

/// A membership row (alias `m`) holds its seat only while it is the seat's newest
/// position. A session that a later member replaced keeps its row as history but
/// holds nothing. Seat lookup and turn capture both use this one rule.
pub(super) const HOLDS_SEAT: &str = "m.position = (
               SELECT MAX(m2.position)
               FROM group_members m2
               WHERE m2.group_id = m.group_id AND m2.seat = m.seat
           )";

struct RemovedMember {
    group: i64,
    removed: usize,
}

/// A member's capture row in an open group ([`ReadGroupRows::capture_state`]).
#[derive(Debug, PartialEq, Eq)]
pub struct CaptureState {
    /// The membership row's position.
    pub position: i64,
    /// Whether the member holds its seat now. A replaced member keeps its row
    /// but stores nothing.
    pub holds: bool,
    /// The start of its capture window.
    pub since: OffsetDateTime,
    /// Its capture cursor.
    pub cursor: Option<String>,
}

/// Group rows in a write step ([`crate::repository::Groups::rows`]).
/// Reads and mutations report the rows as they are; their meaning and any
/// write refusal are the caller's responsibility.
pub struct GroupRows<'c> {
    pub(super) rows: ReadGroupRows<'c>,
    pub(super) writer: &'c WriteConn,
}

impl GroupRows<'_> {
    /// Insert the group `draft` opened by `opener`; returns its number.
    pub fn insert_group(
        &self,
        draft: &NewGroup,
        opener: &SessionId,
        now: OffsetDateTime,
    ) -> Rows<i64> {
        let related = serde_json::to_string(&draft.related)
            .map_err(|error| Error::corrupt(self.path, error))?;
        self.conn
            .query_row(
                "INSERT INTO groups(title,kind,project,opened,opener,related)
                VALUES (?1,?2,?3,?4,?5,?6) RETURNING id",
                params![
                    draft.title,
                    draft.kind,
                    draft.project.as_str(),
                    stamp(now),
                    opener.as_str(),
                    related
                ],
                |row| row.get(0),
            )
            .map_err(|error| self.fail(error))
    }

    /// Save `turns` as `session`'s group turns, masked by `redactor`;
    /// returns how many rows were inserted.
    pub fn store_turns(
        &self,
        session: &SessionId,
        turns: &[NewMessage],
        redactor: &Redactor,
    ) -> Rows<usize> {
        Ok(write_captured_turns(
            self.conn,
            self.path,
            session,
            turns.iter().collect(),
            redactor,
        )?)
    }

    /// Insert a project group `slug` opened by `opener`; returns its number.
    pub fn insert_project(
        &self,
        slug: &str,
        project: &Project,
        now: OffsetDateTime,
        opener: &SessionId,
    ) -> Rows<i64> {
        insert_project_group(self.conn, slug, project, now, opener)
            .map_err(|error| self.fail(error))
    }

    /// Seat `session` in group `n` under the new member seat `seat`.
    pub fn seat_member(
        &self,
        count: i64,
        session: &SessionId,
        seat: &Label,
        now: OffsetDateTime,
    ) -> Rows<()> {
        seat_member(self.conn, count, session, seat.as_str(), now).map_err(|error| self.fail(error))
    }

    /// Set `session`'s capture cursor to `message`.
    pub fn set_cursor(&self, session: &SessionId, message: &str) -> Rows<()> {
        self.conn
            .execute(
                "UPDATE group_members SET turn_cursor = ?2 WHERE session = ?1",
                params![session.as_str(), message],
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }

    /// Insert seat `seat` of group `n` with `role`.
    pub fn insert_seat(&self, count: i64, seat: &str, role: &str) -> Rows<()> {
        self.conn
            .execute(
                "INSERT INTO group_seats(group_id, name, role) VALUES (?1, ?2, ?3)",
                params![count, seat, role],
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }

    /// Insert `session` as the newest member of seat `seat` in group `n`.
    pub fn insert_member(
        &self,
        count: i64,
        seat: &str,
        session: &SessionId,
        author: &str,
        joined: OffsetDateTime,
    ) -> Rows<()> {
        self.conn
            .execute(
                "INSERT INTO group_members(group_id, seat, session, author, joined) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![count, seat, session.as_str(), author, stamp(joined)],
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }

    /// Delete `session`'s membership row and a seat it leaves empty, and
    /// restart the consent window of a member it displaced; returns the
    /// group, or `None` when `session` had no row.
    pub fn remove_member(&self, session: &SessionId, now: OffsetDateTime) -> Rows<Option<i64>> {
        Ok(
            remove_seat_member(self.conn, self.path, self.action, session, now)?
                .map(|removed| removed.group),
        )
    }

    /// Delete `session`'s group-only stored turns; returns how many.
    pub fn erase_group_turns(&self, session: &SessionId) -> Rows<usize> {
        self.conn
            .execute(
                "DELETE FROM messages WHERE session = ?1 AND group_only = 1",
                [session.as_str()],
            )
            .map_err(|error| self.fail(error))
    }

    /// Clear group `n`'s summary when it has one; returns how many rows
    /// changed.
    pub fn clear_set_summary(&self, count: i64) -> Rows<usize> {
        self.conn
            .execute(
                "UPDATE groups SET summary = NULL WHERE id = ?1 AND summary IS NOT NULL",
                [count],
            )
            .map_err(|error| self.fail(error))
    }

    /// Clear group `n`'s summary.
    pub fn clear_summary(&self, count: i64) -> Rows<()> {
        self.conn
            .execute("UPDATE groups SET summary=NULL WHERE id=?1", [count])
            .map(drop)
            .map_err(|error| self.fail(error))
    }

    /// Optimize the message search index after rows were deleted.
    pub fn optimize_search(&self) -> Rows<()> {
        message::optimize_fts(self.conn).map_err(|error| self.fail(error))
    }

    /// Truncate the write-ahead log.
    pub fn truncate_wal(&self) -> Rows<()> {
        Ok(truncate_wal(self.writer, self.rows.path)?)
    }

    /// Set `session`'s joined time and capture cursor as stored.
    pub fn set_window(&self, session: &SessionId, joined: &str, cursor: Option<&str>) -> Rows<()> {
        self.conn
            .execute(
                "UPDATE group_members SET joined=?2, turn_cursor=?3 WHERE session=?1",
                params![session.as_str(), joined, cursor],
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }

    /// Restart `session`'s capture window at `now`, with no cursor.
    pub fn restart_window(&self, session: &SessionId, now: OffsetDateTime) -> Rows<()> {
        self.set_window(session, &stamp(now), None)
    }

    /// Record a deferred ancestry check for `session`; returns whether a row
    /// was added.
    pub fn defer_ancestry(&self, session: &SessionId) -> Rows<bool> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO deferred_ancestry (session) VALUES (?1)",
                [session.as_str()],
            )
            .map(|count| count > 0)
            .map_err(|error| self.fail(error))
    }

    /// Delete `session`'s deferred ancestry check; returns whether there was
    /// one.
    pub fn take_deferred_ancestry(&self, session: &SessionId) -> Rows<bool> {
        self.conn
            .execute(
                "DELETE FROM deferred_ancestry WHERE session = ?1",
                [session.as_str()],
            )
            .map(|count| count > 0)
            .map_err(|error| self.fail(error))
    }

    /// Save the selected `turns` as `session`'s group turns, masked by
    /// `redactor`; returns how many rows were inserted.
    pub fn store_selected(
        &self,
        session: &SessionId,
        turns: Vec<&NewMessage>,
        redactor: &Redactor,
    ) -> Rows<usize> {
        Ok(write_captured_turns(
            self.conn, self.path, session, turns, redactor,
        )?)
    }

    /// Set the capture cursor of membership row `position` to `message`.
    pub fn set_cursor_at(&self, position: i64, message: &str) -> Rows<()> {
        self.conn
            .execute(
                "UPDATE group_members SET turn_cursor = ?2 WHERE position = ?1",
                params![position, message],
            )
            .map(drop)
            .map_err(|error| self.fail(error))
    }
}

impl<'c> std::ops::Deref for GroupRows<'c> {
    type Target = ReadGroupRows<'c>;

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

/// Read-only access to group rows, including inside a write transaction.
pub struct ReadGroupRows<'c> {
    pub(super) conn: &'c Conn,
    pub(super) version: u32,
    pub(super) path: &'c Path,
    pub(super) action: &'static str,
}

impl ReadGroupRows<'_> {
    /// The ids of the project's open groups, newest first.
    pub fn open_in_project(&self, project: &Project) -> Rows<Vec<String>> {
        let mut query = self
            .conn
            .prepare(
                "SELECT 'g-' || id FROM groups WHERE project = ?1 AND closed IS NULL \
                  ORDER BY id DESC",
            )
            .map_err(|error| self.fail(error))?;
        query
            .query_map([project.as_str()], |row| row.get(0))
            .map_err(|error| self.fail(error))?
            .collect::<SqlResult<Vec<_>>>()
            .map_err(|error| self.fail(error))
    }

    /// Whether `session` has a membership row, current or historical.
    pub fn has_membership(&self, session: &SessionId) -> Rows<bool> {
        has_membership(self.conn, session).map_err(|error| self.fail(error))
    }

    /// Whether `session`'s catalog row is forgotten.
    pub fn session_forgotten(&self, session: &SessionId) -> Rows<bool> {
        is_forgotten(self.conn, session).map_err(|error| self.fail(error))
    }

    /// The group `session` is a member of, with its slug or else its id.
    pub fn project_membership(&self, session: &SessionId) -> Rows<Option<(i64, String)>> {
        project_group_membership(self.conn, session).map_err(|error| self.fail(error))
    }

    /// The open project group with `slug`.
    pub fn open_project(&self, slug: &str) -> Rows<Option<i64>> {
        open_project_group(self.conn, slug).map_err(|error| self.fail(error))
    }

    /// Whether group `n` has a seat named `name`.
    pub fn seat_exists(&self, count: i64, name: &str) -> Rows<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM group_seats WHERE group_id=?1 AND name=?2)",
                params![count, name],
                |row| row.get(0),
            )
            .map_err(|error| self.fail(error))
    }

    /// Whether group `n` is closed.
    pub fn is_closed(&self, count: i64) -> Rows<bool> {
        self.conn
            .query_row(
                "SELECT closed IS NOT NULL FROM groups WHERE id = ?1",
                [count],
                |row| row.get(0),
            )
            .map_err(|error| self.fail(error))
    }

    /// The group and seat of `session`'s membership row.
    pub fn membership(&self, session: &SessionId) -> Rows<Option<(i64, String)>> {
        self.conn
            .query_row(
                "SELECT group_id, seat FROM group_members WHERE session = ?1",
                [session.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| self.fail(error))
    }

    /// Seat `seat` of group `n`: its role and its newest member.
    pub fn seat_holder(&self, count: i64, seat: &str) -> Rows<Option<(String, String)>> {
        self.conn
            .query_row(
                "SELECT s.role, m.session FROM group_seats s
                     JOIN group_members m ON m.group_id = s.group_id AND m.seat = s.name
                     WHERE s.group_id = ?1 AND s.name = ?2 ORDER BY m.position DESC LIMIT 1",
                params![count, seat],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| self.fail(error))
    }

    /// `session`'s membership row and whether it holds its seat.
    pub fn member_window(&self, session: &SessionId) -> Rows<Option<MemberWindow>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT m.group_id, m.joined, m.turn_cursor, {HOLDS_SEAT} \
                    FROM group_members m WHERE m.session=?1"
                ),
                [session.as_str()],
                |row| {
                    Ok(MemberWindow {
                        group: row.get(0)?,
                        joined: row.get(1)?,
                        cursor: row.get(2)?,
                        holds_seat: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(|error| self.fail(error))
    }

    /// Whether group `n` is open.
    pub fn is_open(&self, count: i64) -> Rows<bool> {
        self.conn
            .query_row(
                "SELECT closed IS NULL FROM groups WHERE id = ?1",
                [count],
                |row| row.get(0),
            )
            .map_err(|error| self.fail(error))
    }

    /// How many members of group `n` hold their seats.
    pub fn holder_count(&self, count: i64) -> Rows<i64> {
        self.conn
            .query_row(
                &format!(
                    "SELECT count(*) FROM group_members m WHERE m.group_id = ?1 AND {HOLDS_SEAT}"
                ),
                [count],
                |row| row.get(0),
            )
            .map_err(|error| self.fail(error))
    }

    /// Whether `session` holds a seat in group `n`, and if so the start of
    /// its restarted consent window: `Some(None)` for a holder whose window
    /// was never restarted.
    pub fn holder_restart(
        &self,
        count: i64,
        session: &SessionId,
    ) -> Rows<Option<Option<OffsetDateTime>>> {
        let window: Option<(String, bool)> = self
            .conn
            .query_row(
                &format!(
                    "SELECT m.joined, m.restarted FROM group_members m \
                    WHERE m.group_id = ?1 AND m.session = ?2 AND {HOLDS_SEAT}"
                ),
                params![count, session.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| self.fail(error))?;
        let Some((joined, restarted)) = window else {
            return Ok(None);
        };
        if !restarted {
            return Ok(Some(None));
        }
        let at = OffsetDateTime::parse(&joined, &Rfc3339)
            .map_err(|error| Error::corrupt(self.path, error))?;
        Ok(Some(Some(at)))
    }

    /// `session`'s capture row in an open group, unless it is forgotten.
    pub fn capture_state(&self, session: &SessionId) -> Rows<Option<CaptureState>> {
        capture_state(self.conn, self.version, self.path, session).map_err(RowError)
    }

    /// The seat `session` holds now.
    pub fn held_seat(&self, session: &SessionId) -> Rows<Option<SeatHold>> {
        held_seat(self.conn, session).map_err(|error| self.fail(error))
    }

    /// Whether any group is open.
    pub fn has_open_groups(&self) -> Rows<bool> {
        has_open_groups(self.conn).map_err(|error| self.fail(error))
    }

    /// The open seat `session` holds now: group, seat, role and author.
    pub fn newest_open_seat(
        &self,
        session: &SessionId,
    ) -> Rows<Option<(i64, String, String, String)>> {
        newest_open_seat(self.conn, session).map_err(|error| self.fail(error))
    }

    pub(super) fn fail(&self, error: SqlFailure) -> RowError {
        RowError(db_error(self.action, self.path, error))
    }
}

/// A membership row's group and capture window ([`ReadGroupRows::member_window`]).
#[derive(Debug)]
pub struct MemberWindow {
    /// The group's number.
    pub group: i64,
    /// When the window starts, as stored.
    pub joined: String,
    /// The capture cursor, as stored.
    pub cursor: Option<String>,
    /// Whether the member holds its seat.
    pub holds_seat: bool,
}

/// A [`ReadGroupRows`] or [`GroupRows`] call's failure. It converts into [`Error`].
pub struct RowError(pub(super) Error);

impl std::fmt::Debug for RowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RowError")
    }
}

impl From<Error> for RowError {
    fn from(error: Error) -> Self {
        Self(error)
    }
}

impl From<RowError> for Error {
    fn from(error: RowError) -> Self {
        error.0
    }
}

pub(super) type Rows<T> = std::result::Result<T, RowError>;

/// Drop a forgotten session's seat membership, clear derived summaries, and
/// restart any restored holder's capture window. A seat that still has members
/// keeps its role and chain.
pub(crate) fn erase_session_rows(
    conn: &Conn,
    path: &Path,
    id: &SessionId,
    now: OffsetDateTime,
) -> Result<usize> {
    let Some(removed) = remove_seat_member(conn, path, "forget a group member in", id, now)? else {
        return Ok(0);
    };
    conn.execute(
        "UPDATE groups SET summary = NULL WHERE id = ?1",
        [removed.group],
    )
    .map_err(|error| db_error("forget a group member in", path, error))?;
    Ok(removed.removed)
}

/// Remove `session` from its seat, prune an empty seat, and restart any
/// restored holder's capture window when `session` held the seat.
fn remove_seat_member(
    conn: &Conn,
    path: &Path,
    action: &'static str,
    session: &SessionId,
    now: OffsetDateTime,
) -> Result<Option<RemovedMember>> {
    let fail = |error| db_error(action, path, error);
    let member: Option<(i64, String, bool)> = conn
        .query_row(
            &format!(
                "SELECT m.group_id, m.seat, {HOLDS_SEAT}
                 FROM group_members m WHERE m.session = ?1"
            ),
            [session.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(fail)?;
    let Some((group, seat, held)) = member else {
        return Ok(None);
    };
    let removed = conn
        .execute(
            "DELETE FROM group_members WHERE session = ?1",
            [session.as_str()],
        )
        .map_err(fail)?;
    conn.execute(
        "DELETE FROM group_seats WHERE group_id = ?1 AND name = ?2
         AND NOT EXISTS (SELECT 1 FROM group_members WHERE group_id = ?1 AND seat = ?2)",
        params![group, seat],
    )
    .map_err(fail)?;
    if held {
        // The departing member held the seat, so the member it displaced holds
        // it again. Turns that member typed in between were never authorized:
        // restart its consent window now. Its cursor goes too, since a cursor
        // would make every later turn count as new whatever its timestamp, and
        // no hook may have moved it past the displacement interval. The mark
        // keeps an explicit backfill inside the restarted window too.
        conn.execute(
            "UPDATE group_members SET joined = ?3, turn_cursor = NULL, restarted = 1
             WHERE group_id = ?1 AND seat = ?2 AND position = (
                 SELECT MAX(position) FROM group_members WHERE group_id = ?1 AND seat = ?2
             )",
            params![group, seat, stamp(now)],
        )
        .map_err(fail)?;
    }
    Ok(Some(RemovedMember { group, removed }))
}

/// Seat `session` in group `n` under `seat`, a member seat the caller
/// chose so that a join never displaces anyone.
fn seat_member(
    conn: &Conn,
    count: i64,
    session: &SessionId,
    seat: &str,
    now: OffsetDateTime,
) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO group_seats(group_id,name,role) VALUES (?1,?2,'member')",
        params![count, seat],
    )?;
    conn.execute(
        "INSERT INTO group_members(group_id,seat,session,author,joined) VALUES (?1,?2,?3,'user',?4)",
        params![count, seat, session.as_str(), stamp(now)],
    )?;
    Ok(())
}

fn write_captured_turns(
    conn: &Conn,
    path: &Path,
    session: &SessionId,
    turns: Vec<&NewMessage>,
    redactor: &Redactor,
) -> Result<usize> {
    if turns.is_empty() {
        return Ok(0);
    }
    let inserted = message::insert_group_only_in(
        conn,
        path,
        std::time::Instant::now(),
        turns.into_iter(),
        redactor,
    )?;
    conn.execute(
        "INSERT INTO sessions(provider_session, has_record, has_switch)
         VALUES (?1, 0, 0) ON CONFLICT(provider_session) DO NOTHING",
        [session.as_str()],
    )
    .map_err(|error| db_error("store group turns in", path, error))?;
    Ok(inserted)
}

pub(super) fn capture_state(
    conn: &Conn,
    version: u32,
    path: &Path,
    session: &SessionId,
) -> Result<Option<CaptureState>> {
    let fail = |source| db_error("read group capture state from", path, source);
    let joined = if version >= 11 {
        ("m.joined", "m.turn_cursor")
    } else {
        ("g.opened", "NULL")
    };
    // Capture belongs to the seat holder only: while a later member holds the
    // seat, a replaced member stores no new turns.
    let row: Option<(i64, String, Option<String>, bool)> = conn
        .query_row(
            &format!(
                "SELECT m.position, {}, {}, {HOLDS_SEAT} FROM group_members m
         JOIN groups g ON g.id = m.group_id
         WHERE m.session = ?1 AND g.closed IS NULL AND NOT EXISTS (
             SELECT 1 FROM sessions s WHERE s.provider_session = m.session \
              AND s.forgotten IS NOT NULL
         )",
                joined.0, joined.1
            ),
            [session.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(fail)?;
    row.map(|(position, joined, cursor, holds)| {
        let since = OffsetDateTime::parse(&joined, &Rfc3339)
            .map_err(|error| Error::corrupt(path, error))?;
        Ok(CaptureState {
            position,
            holds,
            since,
            cursor,
        })
    })
    .transpose()
}

/// The seat the session holds now.
fn held_seat(conn: &Conn, session: &SessionId) -> SqlResult<Option<SeatHold>> {
    conn.query_row(
        &format!(
            "SELECT m.group_id, m.seat, s.role
         FROM group_members m
         JOIN group_seats s ON s.group_id = m.group_id AND s.name = m.seat
         WHERE m.session = ?1 AND {HOLDS_SEAT}"
        ),
        [session.as_str()],
        |row| {
            Ok(SeatHold {
                group: format!("g-{}", row.get::<_, i64>(0)?),
                seat: row.get(1)?,
                role: row.get(2)?,
            })
        },
    )
    .optional()
}

/// Whether the session has ever been a member. `session` is unique across the
/// store, so a historical row blocks a second insert for that session.
fn has_membership(conn: &Conn, session: &SessionId) -> SqlResult<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM group_members WHERE session = ?1)",
        [session.as_str()],
        |row| row.get(0),
    )
}

fn open_project_group(conn: &Conn, slug: &str) -> SqlResult<Option<i64>> {
    conn.query_row(
        "SELECT id FROM groups WHERE slug=?1 AND closed IS NULL",
        [slug],
        |row| row.get(0),
    )
    .optional()
}

fn project_group_membership(conn: &Conn, session: &SessionId) -> SqlResult<Option<(i64, String)>> {
    conn.query_row(
        "SELECT m.group_id, COALESCE(g.slug, 'g-' || g.id) FROM group_members m JOIN groups g ON g.id=m.group_id WHERE m.session=?1",
        [session.as_str()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

fn insert_project_group(
    conn: &Conn,
    slug: &str,
    project: &Project,
    now: OffsetDateTime,
    opener: &SessionId,
) -> SqlResult<i64> {
    conn.query_row(
        "INSERT INTO groups(title,kind,project,opened,opener,related,slug) VALUES (?1,'project',?2,?3,?4,'[]',?1) RETURNING id",
        params![slug, project.as_str(), stamp(now), opener.as_str()],
        |row| row.get(0),
    )
}

fn has_open_groups(conn: &Conn) -> SqlResult<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM groups WHERE closed IS NULL)",
        [],
        |row| row.get(0),
    )
}

fn newest_open_seat(
    conn: &Conn,
    session: &SessionId,
) -> SqlResult<Option<(i64, String, String, String)>> {
    conn.query_row(
        &format!(
            "SELECT g.id, s.name, s.role, m.author
         FROM groups g
         JOIN group_seats s ON s.group_id = g.id
         JOIN group_members m ON m.group_id = s.group_id AND m.seat = s.name
         WHERE g.closed IS NULL
           AND m.session = ?1
           AND {HOLDS_SEAT}"
        ),
        [session.as_str()],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )
    .optional()
}

#[cfg(test)]
mod migration_tests {
    use crate::driver::sqlite::schema::group::{V9, V18, V19};
    use crate::driver::sqlite::{Conn, StatementStatus, params};

    fn migration_steps(size: i64) -> i32 {
        let conn = Conn::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        conn.execute_batch(V9).unwrap();
        conn.execute_batch(V18).unwrap();
        for position in 1..=size {
            conn.execute(
                "INSERT INTO group_members (group_id, seat, session, author) VALUES (1, ?1, ?1, 'agent')",
                params![format!("seat-{position}")],
            )
            .unwrap();
        }
        let mut migration = conn.prepare(V19).unwrap();
        assert_eq!(migration.execute([]).unwrap(), 0);
        migration.get_status(StatementStatus::VmStep)
    }

    #[test]
    fn v19_work_grows_linearly_for_distinct_contiguous_holders() {
        let small = migration_steps(256);
        let large = migration_steps(512);
        // A suffix count per holder approaches four times the VM steps on
        // doubling; leave room for fixed costs and SQLite implementation changes.
        assert!(large < small * 3, "256: {small}, 512: {large}");
    }
}
