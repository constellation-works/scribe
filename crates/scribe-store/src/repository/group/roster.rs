//! The group roster, with seats, transcripts, and their newest active handoffs.

use std::path::Path;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::contract::group::InvalidFormationHandoff;
use crate::driver::sqlite::schema::LINKED_CLOSE_VERSION;
use crate::driver::sqlite::{Conn, db_error};
use crate::group::{Group, Seat};
use crate::{Error, Result, SessionId};

/// The handoff lookup follows the session reference and ranks active handoffs across
/// the whole seat. A single SELECT keeps metadata, chains and handoffs in one snapshot.
const ROSTER: &str = "
WITH handoffs AS (
    SELECT substr(r.value, 9) AS session, e.id, e.created, e.n
    FROM entries e JOIN json_each(e.related) r
    WHERE e.tag = 'handoff' AND e.status = 'active' AND substr(r.value, 1, 8) = 'session:'
)
SELECT g.id, g.title, g.kind, g.project, g.opened, g.closed, g.opener, g.related,
       s.name, s.role, m.session, h.id, h.created, h.n, {summary}, {slug}, {handoff}
FROM groups g LEFT JOIN group_seats s ON s.group_id = g.id
LEFT JOIN group_members m ON m.group_id = s.group_id AND m.seat = s.name
LEFT JOIN handoffs h ON h.session = m.session
WHERE ?1 IS NULL OR g.id = ?1
ORDER BY g.id DESC, s.name, m.position";

pub(super) fn read(
    conn: &Conn,
    version: u32,
    path: &Path,
    number: Option<i64>,
) -> Result<Vec<Group>> {
    let fail = |source| db_error("read groups from", path, source);
    let summary = if version >= 11 { "g.summary" } else { "NULL" };
    let slug = if version >= 12 { "g.slug" } else { "NULL" };
    let handoff = if version >= LINKED_CLOSE_VERSION {
        "g.formation_handoff"
    } else {
        "NULL"
    };
    let sql = ROSTER
        .replace("{summary}", summary)
        .replace("{slug}", slug)
        .replace("{handoff}", handoff);
    let mut query = conn.prepare(&sql).map_err(fail)?;
    let mut rows = query.query([number]).map_err(fail)?;
    let mut groups: Vec<Group> = Vec::new();
    let mut newest = None;
    while let Some(row) = rows.next().map_err(fail)? {
        let id = format!("g-{}", row.get::<_, i64>(0).map_err(fail)?);
        if groups.last().is_none_or(|group| group.id != id) {
            let related: String = row.get(7).map_err(fail)?;
            let handoff: Option<String> = row.get(16).map_err(fail)?;
            groups.push(Group {
                id,
                slug: row.get(15).map_err(fail)?,
                title: row.get(1).map_err(fail)?,
                kind: row.get(2).map_err(fail)?,
                project: row.get(3).map_err(fail)?,
                opened: row.get(4).map_err(fail)?,
                closed: row.get(5).map_err(fail)?,
                summary: row.get(14).map_err(fail)?,
                opener: row.get(6).map_err(fail)?,
                related: serde_json::from_str(&related)
                    .map_err(|error| Error::corrupt(path, error))?,
                seats: Vec::new(),
                formation_handoff: handoff
                    .map(|handoff| handoff.parse())
                    .transpose()
                    .map_err(|error: InvalidFormationHandoff| Error::corrupt(path, error))?,
            });
        }
        let Some(name) = row.get::<_, Option<String>>(8).map_err(fail)? else {
            continue;
        };
        if let Some(group) = groups.last_mut() {
            if group.seats.last().is_none_or(|seat| seat.name != name) {
                newest = None;
                group.seats.push(Seat {
                    name,
                    role: row.get(9).map_err(fail)?,
                    transcripts: Vec::new(),
                    newest_handoff: None,
                });
            }
            let session: String = row.get(10).map_err(fail)?;
            if let Some(seat) = group.seats.last_mut() {
                if seat.transcripts.last().map(SessionId::as_str) != Some(&session) {
                    seat.transcripts.push(
                        session
                            .parse()
                            .map_err(|error| Error::corrupt(path, error))?,
                    );
                }
                if let Some(created) = row.get::<_, Option<String>>(12).map_err(fail)? {
                    let at = OffsetDateTime::parse(&created, &Rfc3339)
                        .map_err(|error| Error::corrupt(path, error))?;
                    let key = (at, row.get::<_, i64>(13).map_err(fail)?);
                    if newest.is_none_or(|prior| key > prior) {
                        newest = Some(key);
                        seat.newest_handoff = row.get(11).map_err(fail)?;
                    }
                }
            }
        }
    }
    Ok(groups)
}
