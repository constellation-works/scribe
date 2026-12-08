//! The session tables of `scribe.db` (docs/design/0-scribe/2_design.md
//! §15.7, phase 6): one `sessions` row per session scribe knows, holding
//! its record (when it has one) and its switch (when it was ever switched
//! on); its `segments`, `session_links` and `session_terms`; the Codex
//! cursors; the rebuild checkpoints; and `record_kinds`, which says the
//! sessions have moved in from files.
//!
//! - **Ids.** A row's `id` is `INTEGER PRIMARY KEY AUTOINCREMENT`, shown
//!   as `s-<n>`, so an id is never reused. The provider's session id (the
//!   transcript UUID) is `provider_session`, unique, and stays the key
//!   every cite, message and memory link uses.
//! - **Columns.** A record or switch field is its own column, named as the
//!   field. A scalar is stored as itself (a bool as 0 or 1, a time as its
//!   RFC 3339 text); a list or an object as its JSON text. [`RECORD`],
//!   [`SWITCH`] and [`SEGMENT`] list them, so a record is written and read
//!   back through its serde shape, field for field.
//! - **Header-only rows.** A session switched on but never passed has a row
//!   with `has_record = 0`; a cataloged one never switched on has
//!   `has_switch = 0`.
//! - **Forgotten rows.** The provider id, short id and forget timestamp
//!   stay. The record and switch are removed, and their id cannot be reused.
//!
//! The functions take a connection or a transaction the caller opened; the
//! store holds its lock around every write.

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::num::{NonZeroI64, NonZeroU64};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

use crate::codec::log::check_log;
use crate::driver::sqlite::{
    Col, Conn, OptionalExtension, SqlResult, SqlRow, SqlValue as Sql, columns, db_error, from_sql,
    object, params_from_iter, quoted, stamp,
};
use crate::error::{Error, Result, forgotten_refusal};
use crate::repository::ReadContext;
use crate::repository::tombstone::is_forgotten;
use crate::session::{ControlState, SessionControl, SessionId, SessionRecord};

/// A record's frontmatter fields, as columns of `sessions`. `id`, `links`,
/// `terms` and `log` have their own homes; the body sections are
/// `summary`, `goals` and `next`.
pub(super) const RECORD: &[(&str, Col)] = &[
    ("status", Col::Text),
    ("active", Col::Bool),
    ("keep_active", Col::Bool),
    ("active_change", Col::Json),
    ("cataloged_by", Col::Json),
    ("rebuilt_by", Col::Json),
    ("project", Col::Text),
    ("topics", Col::Json),
    ("related", Col::Json),
    ("provider", Col::Text),
    ("host", Col::Text),
    ("created", Col::Text),
    ("updated", Col::Text),
    ("title", Col::Text),
    ("cwd", Col::Text),
    ("started", Col::Text),
    ("on_since", Col::Text),
    ("scribed_through", Col::Text),
    ("passes", Col::Int),
    ("next_open", Col::Int),
];

/// A switch's fields, as `sw_<field>` columns of `sessions`.
pub(super) const SWITCH: &[(&str, Col)] = &[
    ("provider", Col::Text),
    ("on", Col::Bool),
    ("since", Col::Text),
    ("due", Col::Bool),
    ("final", Col::Bool),
    ("consecutive_failures", Col::Int),
    ("retry_after", Col::Text),
    ("pending_links", Col::Json),
    ("cataloged_by", Col::Json),
];

/// A segment's metadata, as columns of `segments`; its text is `text`.
const SEGMENT: &[(&str, Col)] = &[
    ("n", Col::Int),
    ("heading", Col::Text),
    ("first_message", Col::Text),
    ("last_message", Col::Text),
    ("from", Col::Text),
    ("to", Col::Text),
    ("state", Col::Text),
    ("windows", Col::Int),
    ("origin", Col::Text),
    ("topics", Col::Json),
    ("related", Col::Json),
];

/// The body sections, after the [`RECORD`] columns.
const BODY: [&str; 3] = ["summary", "goals", "next"];

/// A session row that did not decode.
#[derive(Debug)]
pub(crate) struct BadRow {
    /// Its provider session id, when that much reads.
    pub id: Option<SessionId>,
    /// `<root>/scribe.db#s-<n>`.
    pub path: PathBuf,
    /// Always [`Error::Corrupt`], naming the row.
    pub error: Error,
}

/// What the session tables hold, as the store's types.
#[derive(Debug, Default)]
pub(crate) struct Sessions {
    /// Every record, with its row number, in row order; a row that does
    /// not decode is an error naming it.
    pub records: Vec<std::result::Result<(NonZeroU64, SessionRecord), BadRow>>,
    /// Every session's row number, a header-only row's too.
    pub numbers: BTreeMap<SessionId, NonZeroU64>,
    /// Every switch and Codex cursor.
    pub control: ControlState,
    /// When each forgotten session was forgotten.
    pub forgotten: BTreeMap<SessionId, OffsetDateTime>,
}

/// A forgotten row's short id and forget time, for archive cleanup.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tombstone {
    pub number: NonZeroU64,
    pub at: OffsetDateTime,
}

/// Where a row lives, for an error: `<root>/scribe.db#s-<n>`.
fn row_path(db: &Path, n: i64) -> PathBuf {
    PathBuf::from(format!("{}#s-{n}", db.display()))
}

/// Whether the sessions live in the database: schema 3 or newer and a
/// `record_kinds` row for them.
pub(crate) fn moved(conn: &Conn, version: u32) -> SqlResult<bool> {
    if version < 3 {
        return Ok(false);
    }
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM record_kinds WHERE kind = 'sessions')",
        [],
        |row| row.get(0),
    )
}

/// Record that the sessions moved in, and where their files went.
pub(crate) fn mark_moved(
    conn: &Conn,
    now: OffsetDateTime,
    moved_to: Option<&str>,
) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO record_kinds (kind, moved_at, moved_to) VALUES ('sessions', ?1, ?2)
         ON CONFLICT (kind) DO NOTHING",
        (stamp(now), moved_to),
    )?;
    Ok(())
}

/// The sessions, read-only, when they live in the database; `None` when
/// they are still files (or there is no database).
pub(crate) fn read_sessions(root: &Path) -> Result<Option<Sessions>> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        if !moved(conn, version).map_err(|e| db_error("read", path, e))? {
            return Ok(None);
        }
        load(conn, version, path).map(Some)
    })?;
    Ok(found)
}

/// The switches and cursors, read-only, when the sessions live in the
/// database; `None` when they are still files.
pub(crate) fn read_control(root: &Path) -> Result<Option<ControlState>> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        if !moved(conn, version).map_err(|e| db_error("read", path, e))? {
            return Ok(None);
        }
        control(conn, path).map(Some)
    })?;
    Ok(found)
}

/// The catch-up scan's last checked session number from a capped batch.
pub(crate) fn read_pass_scan(root: &Path) -> Result<Option<NonZeroI64>> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        if version < 23 {
            return Ok(None);
        }
        conn.query_row("SELECT pass_scan_after FROM meta WHERE id = 1", [], |row| {
            row.get(0)
        })
        .map_err(|err| db_error("read", path, err))
    })?;
    Ok(found)
}

/// Whether the sessions live in the database, read-only.
pub(crate) fn read_moved(root: &Path) -> Result<bool> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        moved(conn, version).map_err(|e| db_error("read", path, e))
    })?;
    Ok(found)
}

/// Every session, switch and cursor.
pub(crate) fn load(conn: &Conn, version: u32, db: &Path) -> Result<Sessions> {
    let err = |e| db_error("read sessions from", db, e);
    let mut out = Sessions::default();
    {
        let mut select = conn
            .prepare("SELECT id, provider_session FROM sessions ORDER BY id")
            .map_err(err)?;
        let rows = select
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(err)?;
        for row in rows {
            let (n, id) = row.map_err(err)?;
            let id: SessionId = id.parse().map_err(|e| Error::corrupt(row_path(db, n), e))?;
            let n = NonZeroU64::new(u64::try_from(n).unwrap_or(0))
                .ok_or_else(|| Error::corrupt(row_path(db, n), "row id is not positive"))?;
            out.numbers.insert(id, n);
        }
    }
    let mut logs = segments(conn, db)?;
    let mut links = lists(
        conn,
        db,
        "SELECT session, type, target FROM session_links ORDER BY session, position",
        |row| {
            let mut link = Map::new();
            link.insert("type".into(), Value::String(row.get(1)?));
            link.insert("session".into(), Value::String(row.get(2)?));
            Ok(Value::Object(link))
        },
    )?;
    let mut terms = lists(
        conn,
        db,
        "SELECT session, term, said, message FROM session_terms ORDER BY session, position",
        |row| {
            let mut term = Map::new();
            term.insert("term".into(), Value::String(row.get(1)?));
            term.insert("said".into(), Value::String(row.get(2)?));
            term.insert("message".into(), Value::String(row.get(3)?));
            Ok(Value::Object(term))
        },
    )?;
    let names: Vec<String> = RECORD.iter().map(|(n, _)| quoted(n)).collect();
    let sql = format!(
        "SELECT id, provider_session, {}, summary, goals, next FROM sessions
         WHERE has_record = 1 ORDER BY id",
        names.join(", ")
    );
    let mut select = conn.prepare(&sql).map_err(err)?;
    let mut rows = select.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let n: i64 = row.get(0).map_err(err)?;
        let decoded = (|| -> std::result::Result<_, String> {
            let mut obj = Map::new();
            obj.insert(
                "id".into(),
                Value::String(row.get(1).map_err(|e| e.to_string())?),
            );
            for (i, (name, col)) in RECORD.iter().enumerate() {
                let value: Sql = row.get(i + 2).map_err(|e| e.to_string())?;
                obj.insert((*name).into(), from_sql(name, value, *col)?);
            }
            let (log, texts): (Vec<Value>, Vec<String>) =
                logs.remove(&n).unwrap_or_default().into_iter().unzip();
            obj.insert("log".into(), Value::Array(log));
            obj.insert(
                "links".into(),
                Value::Array(links.remove(&n).unwrap_or_default()),
            );
            obj.insert(
                "terms".into(),
                Value::Array(terms.remove(&n).unwrap_or_default()),
            );
            let mut record: SessionRecord =
                serde_json::from_value(Value::Object(obj)).map_err(|e| e.to_string())?;
            for (segment, text) in record.log.iter_mut().zip(texts) {
                segment.text = text;
            }
            let body = RECORD.len() + 2;
            record.summary = row.get(body).map_err(|e| e.to_string())?;
            record.goals = row.get(body + 1).map_err(|e| e.to_string())?;
            record.next = row.get(body + 2).map_err(|e| e.to_string())?;
            check_log(&record).map_err(|e| e.to_string())?;
            Ok(record)
        })();
        let number = NonZeroU64::new(u64::try_from(n).unwrap_or(0));
        let bad = |e: String| BadRow {
            id: row.get::<_, String>(1).ok().and_then(|id| id.parse().ok()),
            path: row_path(db, n),
            error: Error::corrupt(row_path(db, n), e),
        };
        out.records.push(match (decoded, number) {
            (Ok(record), Some(number)) => Ok((number, record)),
            (Err(e), _) => Err(bad(e)),
            (Ok(_), None) => Err(bad(String::from("row id is not positive"))),
        });
    }
    out.control = control(conn, db)?;
    out.forgotten = forgotten(conn, version, db)?
        .into_iter()
        .map(|(id, tombstone)| (id, tombstone.at))
        .collect();
    Ok(out)
}

/// A joined session can be known before it writes its first captured turn.
pub(crate) fn has_group_membership(conn: &Conn, path: &Path, id: &SessionId) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM group_members WHERE session = ?1)",
        [id.as_str()],
        |row| row.get(0),
    )
    .map_err(|e| db_error("read group membership in", path, e))
}

/// Every segment, by row: its metadata object and its text, in order.
fn segments(conn: &Conn, db: &Path) -> Result<BTreeMap<i64, Vec<(Value, String)>>> {
    let err = |e| db_error("read sessions from", db, e);
    let names: Vec<String> = SEGMENT.iter().map(|(n, _)| quoted(n)).collect();
    let sql = format!(
        "SELECT session, {}, text FROM segments ORDER BY session, n",
        names.join(", ")
    );
    let mut select = conn.prepare(&sql).map_err(err)?;
    let mut rows = select.query([]).map_err(err)?;
    let mut out: BTreeMap<i64, Vec<(Value, String)>> = BTreeMap::new();
    while let Some(row) = rows.next().map_err(err)? {
        let session: i64 = row.get(0).map_err(err)?;
        let mut obj = Map::new();
        for (i, (name, col)) in SEGMENT.iter().enumerate() {
            let value: Sql = row.get(i + 1).map_err(err)?;
            let value = from_sql(name, value, *col)
                .map_err(|e| Error::corrupt(row_path(db, session), e))?;
            obj.insert((*name).into(), value);
        }
        let text: String = row.get(SEGMENT.len() + 1).map_err(err)?;
        out.entry(session)
            .or_default()
            .push((Value::Object(obj), text));
    }
    Ok(out)
}

/// The rows of `sql`, whose first column is the session row, grouped by it.
fn lists(
    conn: &Conn,
    db: &Path,
    sql: &str,
    item: impl Fn(&SqlRow<'_>) -> SqlResult<Value>,
) -> Result<BTreeMap<i64, Vec<Value>>> {
    let err = |e| db_error("read sessions from", db, e);
    let mut select = conn.prepare(sql).map_err(err)?;
    let mut rows = select.query([]).map_err(err)?;
    let mut out: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    while let Some(row) = rows.next().map_err(err)? {
        let session: i64 = row.get(0).map_err(err)?;
        out.entry(session)
            .or_default()
            .push(item(row).map_err(err)?);
    }
    Ok(out)
}

/// Every switch and Codex cursor.
pub(crate) fn control(conn: &Conn, db: &Path) -> Result<ControlState> {
    let err = |e| db_error("read sessions from", db, e);
    let names: Vec<String> = SWITCH.iter().map(|(n, _)| format!("sw_{n}")).collect();
    let sql = format!(
        "SELECT id, provider_session, {} FROM sessions WHERE has_switch = 1 ORDER BY id",
        names.join(", ")
    );
    let mut state = ControlState::default();
    let mut select = conn.prepare(&sql).map_err(err)?;
    let mut rows = select.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let n: i64 = row.get(0).map_err(err)?;
        let id: String = row.get(1).map_err(err)?;
        let decoded = (|| -> std::result::Result<_, String> {
            let mut obj = Map::new();
            for (i, (name, col)) in SWITCH.iter().enumerate() {
                let value: Sql = row.get(i + 2).map_err(|e| e.to_string())?;
                obj.insert((*name).into(), from_sql(name, value, *col)?);
            }
            let id: SessionId = id.parse().map_err(|e: crate::SessionError| e.to_string())?;
            let switch: SessionControl =
                serde_json::from_value(Value::Object(obj)).map_err(|e| e.to_string())?;
            Ok((id, switch))
        })()
        .map_err(|e| Error::corrupt(row_path(db, n), e))?;
        state.sessions.insert(decoded.0, decoded.1);
    }
    let mut select = conn
        .prepare("SELECT session, message FROM codex_cursors ORDER BY session")
        .map_err(err)?;
    let rows = select
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(err)?;
    for row in rows {
        let (session, message) = row.map_err(err)?;
        let session: SessionId = session
            .parse()
            .map_err(|e| Error::corrupt(db, format!("codex_cursors: {e}")))?;
        state.codex_cursors.insert(session, message);
    }
    Ok(state)
}

/// Write `record` whole: its row's record columns (the row created when
/// missing, its switch kept), then its segments, links and terms replaced.
/// Returns its row number.
pub(crate) fn put_record(conn: &Conn, db: &Path, record: &SessionRecord) -> Result<i64> {
    let corrupt = |e: String| Error::corrupt(db, format!("session {}: {e}", record.id));
    let err = |e| db_error("write a session to", db, e);
    if is_forgotten(conn, &record.id).map_err(err)? {
        return Err(forgotten_refusal(&record.id, "nothing is written to it"));
    }
    let obj = object(record).map_err(corrupt)?;
    let mut values = vec![Sql::Text(record.id.as_str().to_owned())];
    values.extend(columns(&obj, RECORD).map_err(corrupt)?);
    values.extend([
        Sql::Text(record.summary.clone()),
        Sql::Text(record.goals.clone()),
        Sql::Text(record.next.clone()),
    ]);
    let names: Vec<String> = RECORD
        .iter()
        .map(|(n, _)| quoted(n))
        .chain(BODY.iter().map(|n| quoted(n)))
        .collect();
    let n = upsert_session(conn, "has_record", &names, values).map_err(err)?;
    for table in ["segments", "session_links", "session_terms"] {
        conn.execute(&format!("DELETE FROM {table} WHERE session = ?1"), [n])
            .map_err(err)?;
    }
    let seg_names: Vec<String> = SEGMENT.iter().map(|(n, _)| quoted(n)).collect();
    let seg_marks: Vec<String> = (2..=SEGMENT.len() + 2).map(|i| format!("?{i}")).collect();
    let seg_sql = format!(
        "INSERT INTO segments (session, {}, text) VALUES (?1, {})",
        seg_names.join(", "),
        seg_marks.join(", ")
    );
    for segment in &record.log {
        let obj = object(segment).map_err(corrupt)?;
        let mut values = vec![Sql::Integer(n)];
        values.extend(columns(&obj, SEGMENT).map_err(corrupt)?);
        values.push(Sql::Text(segment.text.clone()));
        conn.execute(&seg_sql, params_from_iter(values))
            .map_err(err)?;
    }
    for (i, link) in record.links.iter().enumerate() {
        if link.kind == crate::LinkType::Continues
            && is_forgotten(conn, &link.session).map_err(err)?
        {
            continue;
        }
        conn.execute(
            "INSERT INTO session_links (session, position, type, target) VALUES (?1, ?2, ?3, ?4)",
            (
                n,
                i64::try_from(i).unwrap_or(i64::MAX),
                link.kind.as_str(),
                link.session.as_str(),
            ),
        )
        .map_err(err)?;
    }
    for (i, term) in record.terms.iter().enumerate() {
        conn.execute(
            "INSERT INTO session_terms (session, position, term, said, message)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            (
                n,
                i64::try_from(i).unwrap_or(i64::MAX),
                &term.term,
                &term.said,
                &term.message,
            ),
        )
        .map_err(err)?;
    }
    Ok(n)
}

/// Write `names` (quoted columns) of the session `values[0]` names, with
/// `flag` (`has_record` or `has_switch`) set, and return its row id. An
/// UPDATE first, then an INSERT for a new session: an UPSERT would spend an
/// AUTOINCREMENT id on every update, leaving gaps in the `s-<n>` numbers.
fn upsert_session(conn: &Conn, flag: &str, names: &[String], values: Vec<Sql>) -> SqlResult<i64> {
    let marks: Vec<String> = (2..=names.len() + 1).map(|i| format!("?{i}")).collect();
    let sets: Vec<String> = names
        .iter()
        .zip(&marks)
        .map(|(n, m)| format!("{n} = {m}"))
        .collect();
    let update = format!(
        "UPDATE sessions SET {flag} = 1, {} WHERE provider_session = ?1 RETURNING id",
        sets.join(", ")
    );
    if let Some(n) = conn
        .query_row(&update, params_from_iter(values.iter()), |row| row.get(0))
        .optional()?
    {
        return Ok(n);
    }
    let (has_record, has_switch) = if flag == "has_record" { (1, 0) } else { (0, 1) };
    let insert = format!(
        "INSERT INTO sessions (provider_session, has_record, has_switch, {})
         VALUES (?1, {has_record}, {has_switch}, {}) RETURNING id",
        names.join(", "),
        marks.join(", ")
    );
    conn.query_row(&insert, params_from_iter(values), |row| row.get(0))
}

/// Write what changed from `before` to `after`: each changed switch (its
/// row created header-only when missing), each switch removed, and each
/// Codex cursor added, changed or removed.
pub(crate) fn put_control(
    conn: &Conn,
    db: &Path,
    before: &ControlState,
    after: &ControlState,
) -> Result<()> {
    let err = |e| db_error("write a switch to", db, e);
    let names: Vec<String> = SWITCH.iter().map(|(n, _)| format!("sw_{n}")).collect();
    for (id, switch) in &after.sessions {
        if before.sessions.get(id) == Some(switch) {
            continue;
        }
        let corrupt = |e: String| Error::corrupt(db, format!("switch {id}: {e}"));
        if is_forgotten(conn, id).map_err(err)? {
            return Err(forgotten_refusal(id, "it cannot be switched on again"));
        }
        let obj = object(switch).map_err(corrupt)?;
        let mut values = vec![Sql::Text(id.as_str().to_owned())];
        values.extend(columns(&obj, SWITCH).map_err(corrupt)?);
        upsert_session(conn, "has_switch", &names, values).map_err(err)?;
    }
    let clear: Vec<String> = names.iter().map(|n| format!("{n} = NULL")).collect();
    for id in before.sessions.keys() {
        if !after.sessions.contains_key(id) {
            conn.execute(
                &format!(
                    "UPDATE sessions SET has_switch = 0, {} WHERE provider_session = ?1",
                    clear.join(", ")
                ),
                [id.as_str()],
            )
            .map_err(err)?;
        }
    }
    for (id, message) in &after.codex_cursors {
        if before.codex_cursors.get(id) != Some(message) && !is_forgotten(conn, id).map_err(err)? {
            conn.execute(
                "INSERT INTO codex_cursors (session, message) VALUES (?1, ?2)
                 ON CONFLICT (session) DO UPDATE SET message = excluded.message",
                (id.as_str(), message),
            )
            .map_err(err)?;
        }
    }
    for id in before.codex_cursors.keys() {
        if !after.codex_cursors.contains_key(id) {
            conn.execute(
                "DELETE FROM codex_cursors WHERE session = ?1",
                [id.as_str()],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

/// Forgotten session ids, without loading session payloads.
/// `None` means sessions have not moved into the database yet.
pub(crate) fn read_forgotten(root: &Path) -> Result<Option<BTreeMap<SessionId, Tombstone>>> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        if !moved(conn, version).map_err(|e| db_error("read", path, e))? {
            return Ok(None);
        }
        forgotten(conn, version, path).map(Some)
    })?;
    Ok(found)
}

/// Check the tombstone without decoding any session record or switch.
pub(crate) fn read_is_forgotten(root: &Path, id: &SessionId) -> Result<bool> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        if version < 4 {
            return Ok(false);
        }
        is_forgotten(conn, id).map_err(|e| db_error("read", path, e))
    })?;
    Ok(found)
}

/// When each forgotten session was forgotten; none before schema 4, which
/// a reader of a database no writer has migrated yet still sees.
pub(crate) fn forgotten(
    conn: &Conn,
    version: u32,
    db: &Path,
) -> Result<BTreeMap<SessionId, Tombstone>> {
    let err = |e| db_error("read sessions from", db, e);
    let mut out = BTreeMap::new();
    if version < 4 {
        return Ok(out);
    }
    let mut select = conn
        .prepare(
            "SELECT id, provider_session, forgotten FROM sessions
             WHERE forgotten IS NOT NULL ORDER BY id",
        )
        .map_err(err)?;
    let mut rows = select.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let n: i64 = row.get(0).map_err(err)?;
        let id: String = row.get(1).map_err(err)?;
        let at: String = row.get(2).map_err(err)?;
        let id: SessionId = id.parse().map_err(|e| Error::corrupt(row_path(db, n), e))?;
        let at = OffsetDateTime::parse(&at, &time::format_description::well_known::Rfc3339)
            .map_err(|e| Error::corrupt(row_path(db, n), format!("forgotten: {e}")))?;
        let number = NonZeroU64::new(u64::try_from(n).unwrap_or(0))
            .ok_or_else(|| Error::corrupt(row_path(db, n), "row id is not positive"))?;
        out.insert(id, Tombstone { number, at });
    }
    Ok(out)
}
