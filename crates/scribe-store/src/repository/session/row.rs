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
use crate::driver::sqlite::schema::{CATALOG_PROJECT_VERSION, UNREAD_VERSION};
use crate::driver::sqlite::scope::Scope;
use crate::driver::sqlite::{
    Col, Conn, OptionalExtension, SqlResult, SqlRow, SqlValue as Sql, columns, db_error, from_sql,
    object, params_from_iter, quoted, stamp,
};
use crate::error::{Error, Result, forgotten_refusal};
use crate::repository::ReadContext;
use crate::repository::tombstone::{forgotten, is_forgotten, moved, row_path};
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
    ("catalog_project", Col::Text),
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
pub(crate) fn read_sessions(context: ReadContext<'_>) -> Result<Option<Sessions>> {
    let (found, _) = context.read_with(|conn, version, path| {
        if !moved(conn, version).map_err(|error| db_error("read", path, error))? {
            return Ok(None);
        }
        load(conn, version, path).map(Some)
    })?;
    Ok(found)
}

/// The switches and cursors, read-only, when the sessions live in the
/// database; `None` when they are still files.
pub(crate) fn read_control(context: ReadContext<'_>) -> Result<Option<ControlState>> {
    let (found, _) = context.read_with(|conn, version, path| {
        if !moved(conn, version).map_err(|error| db_error("read", path, error))? {
            return Ok(None);
        }
        control_at(conn, path, version >= CATALOG_PROJECT_VERSION).map(Some)
    })?;
    Ok(found)
}

/// The catch-up scan's last checked session number from a capped batch.
pub(crate) fn read_pass_scan(context: ReadContext<'_>) -> Result<Option<NonZeroI64>> {
    let (found, _) = context.read_with(|conn, version, path| {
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

/// The uncrewed catch-up scan position, absent before schema 30.
pub(crate) fn read_pass_waiting_scan(context: ReadContext<'_>) -> Result<Option<NonZeroI64>> {
    let (found, _) = context.read_with(|conn, version, path| {
        if version < 30 {
            return Ok(None);
        }
        conn.query_row(
            "SELECT pass_waiting_scan_after FROM meta WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .map_err(|err| db_error("read", path, err))
    })?;
    Ok(found)
}

/// Each ended session that passes found unread, read-only; empty before
/// schema 38.
pub(crate) fn read_unread(
    context: ReadContext<'_>,
) -> Result<BTreeMap<SessionId, crate::session::Unread>> {
    let (found, _) = context.read_with(|conn, version, path| {
        let mut found = BTreeMap::new();
        if version < UNREAD_VERSION {
            return Ok(found);
        }
        let err = |source| db_error("read unread sessions from", path, source);
        let corrupt = |error: String| Error::corrupt(path, format!("session_unread: {error}"));
        let time =
            |at: &str| OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339);
        let mut select = conn
            .prepare("SELECT session, since, ended FROM session_unread ORDER BY session")
            .map_err(err)?;
        let rows = select
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(err)?;
        for row in rows {
            let (session, since, ended) = row.map_err(err)?;
            let session =
                SessionId::try_from(session).map_err(|error| corrupt(error.to_string()))?;
            let since = time(&since).map_err(|error| corrupt(error.to_string()))?;
            let ended = ended
                .map(|at| time(&at))
                .transpose()
                .map_err(|error| corrupt(error.to_string()))?;
            found.insert(session, crate::session::Unread { since, ended });
        }
        Ok(found)
    })?;
    Ok(found)
}

/// Each session's latest failed pass, read-only; empty before schema 25.
pub(crate) fn read_pass_failures(
    context: ReadContext<'_>,
) -> Result<BTreeMap<SessionId, crate::session::PassFailure>> {
    let (found, _) = context.read_with(|conn, version, path| {
        let mut found = BTreeMap::new();
        if version < 25 {
            return Ok(found);
        }
        let err = |source| db_error("read pass failures from", path, source);
        let mut select = conn
            .prepare("SELECT session, code, at FROM pass_failures ORDER BY session")
            .map_err(err)?;
        let rows = select
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(err)?;
        for row in rows {
            let (session, code, at) = row.map_err(err)?;
            let session = SessionId::try_from(session)
                .map_err(|error| Error::corrupt(path, format!("pass_failures: {error}")))?;
            let at = OffsetDateTime::parse(&at, &time::format_description::well_known::Rfc3339)
                .map_err(|error| Error::corrupt(path, format!("pass_failures: {error}")))?;
            found.insert(session, crate::session::PassFailure { code, at });
        }
        Ok(found)
    })?;
    Ok(found)
}

/// Whether the sessions live in the database, read-only.
pub(crate) fn read_moved(root: &Path) -> Result<bool> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        moved(conn, version).map_err(|error| db_error("read", path, error))
    })?;
    Ok(found)
}

/// [`read_moved`] using `context`'s reader mode (standard or snapshot).
pub(crate) fn read_moved_with(context: ReadContext<'_>) -> Result<bool> {
    let (found, _) = context.read_with(|conn, version, path| {
        moved(conn, version).map_err(|error| db_error("read", path, error))
    })?;
    Ok(found)
}

/// Every session, switch and cursor.
pub(crate) fn load(conn: &Conn, version: u32, db: &Path) -> Result<Sessions> {
    let err = |source| db_error("read sessions from", db, source);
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
            let (other_count, id) = row.map_err(err)?;
            let id: SessionId = id
                .parse()
                .map_err(|error| Error::corrupt(row_path(db, other_count), error))?;
            let count =
                NonZeroU64::new(u64::try_from(other_count).unwrap_or(0)).ok_or_else(|| {
                    Error::corrupt(row_path(db, other_count), "row id is not positive")
                })?;
            out.numbers.insert(id, count);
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
    let names: Vec<String> = RECORD.iter().map(|(name, _)| quoted(name)).collect();
    let sql = format!(
        "SELECT id, provider_session, {}, summary, goals, next FROM sessions
         WHERE has_record = 1 ORDER BY id",
        names.join(", ")
    );
    let mut select = conn.prepare(&sql).map_err(err)?;
    let mut rows = select.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let count: i64 = row.get(0).map_err(err)?;
        let decoded = (|| -> std::result::Result<_, String> {
            let mut obj = Map::new();
            obj.insert(
                "id".into(),
                Value::String(row.get(1).map_err(|error| error.to_string())?),
            );
            for (index, (name, col)) in RECORD.iter().enumerate() {
                let value: Sql = row.get(index + 2).map_err(|error| error.to_string())?;
                obj.insert((*name).into(), from_sql(name, value, *col)?);
            }
            let (log, texts): (Vec<Value>, Vec<String>) =
                logs.remove(&count).unwrap_or_default().into_iter().unzip();
            obj.insert("log".into(), Value::Array(log));
            obj.insert(
                "links".into(),
                Value::Array(links.remove(&count).unwrap_or_default()),
            );
            obj.insert(
                "terms".into(),
                Value::Array(terms.remove(&count).unwrap_or_default()),
            );
            let mut record: SessionRecord =
                serde_json::from_value(Value::Object(obj)).map_err(|error| error.to_string())?;
            for (segment, text) in record.log.iter_mut().zip(texts) {
                segment.text = text;
            }
            let body = RECORD.len() + 2;
            record.summary = row.get(body).map_err(|error| error.to_string())?;
            record.goals = row.get(body + 1).map_err(|error| error.to_string())?;
            record.next = row.get(body + 2).map_err(|error| error.to_string())?;
            check_log(&record).map_err(|error| error.to_string())?;
            Ok(record)
        })();
        let number = NonZeroU64::new(u64::try_from(count).unwrap_or(0));
        let bad = |other_entry: String| BadRow {
            id: row.get::<_, String>(1).ok().and_then(|id| id.parse().ok()),
            path: row_path(db, count),
            error: Error::corrupt(row_path(db, count), other_entry),
        };
        out.records.push(match (decoded, number) {
            (Ok(record), Some(number)) => Ok((number, record)),
            (Err(entry), _) => Err(bad(entry)),
            (Ok(_), None) => Err(bad(String::from("row id is not positive"))),
        });
    }
    out.control = control_at(conn, db, version >= CATALOG_PROJECT_VERSION)?;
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
    .map_err(|error| db_error("read group membership in", path, error))
}

/// Every segment, by row: its metadata object and its text, in order.
fn segments(conn: &Conn, db: &Path) -> Result<BTreeMap<i64, Vec<(Value, String)>>> {
    let err = |error| db_error("read sessions from", db, error);
    let names: Vec<String> = SEGMENT.iter().map(|(name, _)| quoted(name)).collect();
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
        for (index, (name, col)) in SEGMENT.iter().enumerate() {
            let value: Sql = row.get(index + 1).map_err(err)?;
            let value = from_sql(name, value, *col)
                .map_err(|entry| Error::corrupt(row_path(db, session), entry))?;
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
    let err = |error| db_error("read sessions from", db, error);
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
    control_at(conn, db, true)
}

/// Reads can precede migration. Keep the column positions on older snapshots.
fn control_at(conn: &Conn, db: &Path, has_catalog_project: bool) -> Result<ControlState> {
    let err = |source| db_error("read sessions from", db, source);
    let names: Vec<String> = SWITCH
        .iter()
        .map(|(name, _)| {
            if !has_catalog_project && *name == "catalog_project" {
                String::from("NULL")
            } else {
                format!("sw_{name}")
            }
        })
        .collect();
    let sql = format!(
        "SELECT id, provider_session, {} FROM sessions WHERE has_switch = 1 ORDER BY id",
        names.join(", ")
    );
    let mut state = ControlState::default();
    let mut select = conn.prepare(&sql).map_err(err)?;
    let mut rows = select.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let count: i64 = row.get(0).map_err(err)?;
        let id: String = row.get(1).map_err(err)?;
        let decoded = (|| -> std::result::Result<_, String> {
            let mut obj = Map::new();
            for (index, (name, col)) in SWITCH.iter().enumerate() {
                let value: Sql = row.get(index + 2).map_err(|error| error.to_string())?;
                obj.insert((*name).into(), from_sql(name, value, *col)?);
            }
            let id: SessionId = id
                .parse()
                .map_err(|error: crate::SessionError| error.to_string())?;
            let switch: SessionControl =
                serde_json::from_value(Value::Object(obj)).map_err(|error| error.to_string())?;
            Ok((id, switch))
        })()
        .map_err(|entry| Error::corrupt(row_path(db, count), entry))?;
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
            .map_err(|error| Error::corrupt(db, format!("codex_cursors: {error}")))?;
        state.codex_cursors.insert(session, message);
    }
    Ok(state)
}

/// Write `record` whole: its row's record columns (the row created when
/// missing, its switch kept), then its segments, links and terms replaced.
/// Returns its row number.
pub(crate) fn put_record(conn: &Conn, db: &Path, record: &SessionRecord) -> Result<i64> {
    let corrupt = |entry: String| Error::corrupt(db, format!("session {}: {entry}", record.id));
    let err = |error| db_error("write a session to", db, error);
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
        .map(|(name, _)| quoted(name))
        .chain(BODY.iter().map(|name| quoted(name)))
        .collect();
    let drop_indexed_text = !record.active
        && conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM catalog_messages WHERE session = ?1)",
                [record.id.as_str()],
                |row| row.get::<_, bool>(0),
            )
            .map_err(err)?;
    let count = upsert_session(conn, "has_record", &names, values).map_err(err)?;
    if drop_indexed_text && let Some(root) = db.parent() {
        Scope::truncate_later(root);
    }

    for table in ["segments", "session_links", "session_terms"] {
        conn.execute(&format!("DELETE FROM {table} WHERE session = ?1"), [count])
            .map_err(err)?;
    }
    let seg_names: Vec<String> = SEGMENT.iter().map(|(name, _)| quoted(name)).collect();
    let seg_marks: Vec<String> = (2..=SEGMENT.len() + 2)
        .map(|index| format!("?{index}"))
        .collect();
    let seg_sql = format!(
        "INSERT INTO segments (session, {}, text) VALUES (?1, {})",
        seg_names.join(", "),
        seg_marks.join(", ")
    );
    for segment in &record.log {
        let obj = object(segment).map_err(corrupt)?;
        let mut values = vec![Sql::Integer(count)];
        values.extend(columns(&obj, SEGMENT).map_err(corrupt)?);
        values.push(Sql::Text(segment.text.clone()));
        conn.execute(&seg_sql, params_from_iter(values))
            .map_err(err)?;
    }
    for (other_index, link) in record.links.iter().enumerate() {
        if link.kind == crate::LinkType::Continues
            && is_forgotten(conn, &link.session).map_err(err)?
        {
            continue;
        }
        conn.execute(
            "INSERT INTO session_links (session, position, type, target) VALUES (?1, ?2, ?3, ?4)",
            (
                count,
                i64::try_from(other_index).unwrap_or(i64::MAX),
                link.kind.as_str(),
                link.session.as_str(),
            ),
        )
        .map_err(err)?;
    }
    for (index, term) in record.terms.iter().enumerate() {
        conn.execute(
            "INSERT INTO session_terms (session, position, term, said, message)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            (
                count,
                i64::try_from(index).unwrap_or(i64::MAX),
                &term.term,
                &term.said,
                &term.message,
            ),
        )
        .map_err(err)?;
    }
    Ok(count)
}

/// Write `names` (quoted columns) of the session `values[0]` names, with
/// `flag` (`has_record` or `has_switch`) set, and return its row id. An
/// UPDATE first, then an INSERT for a new session: an UPSERT would spend an
/// AUTOINCREMENT id on every update, leaving gaps in the `s-<n>` numbers.
fn upsert_session(conn: &Conn, flag: &str, names: &[String], values: Vec<Sql>) -> SqlResult<i64> {
    let marks: Vec<String> = (2..=names.len() + 1)
        .map(|index| format!("?{index}"))
        .collect();
    let sets: Vec<String> = names
        .iter()
        .zip(&marks)
        .map(|(name, mark)| format!("{name} = {mark}"))
        .collect();
    let update = format!(
        "UPDATE sessions SET {flag} = 1, {} WHERE provider_session = ?1 RETURNING id",
        sets.join(", ")
    );
    if let Some(count) = conn
        .query_row(&update, params_from_iter(values.iter()), |row| row.get(0))
        .optional()?
    {
        return Ok(count);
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
    let err = |error| db_error("write a switch to", db, error);
    let names: Vec<String> = SWITCH
        .iter()
        .map(|(name, _)| format!("sw_{name}"))
        .collect();
    for (id, switch) in &after.sessions {
        if before.sessions.get(id) == Some(switch) {
            continue;
        }
        let corrupt = |entry: String| Error::corrupt(db, format!("switch {id}: {entry}"));
        if is_forgotten(conn, id).map_err(err)? {
            return Err(forgotten_refusal(id, "it cannot be switched on again"));
        }
        let obj = object(switch).map_err(corrupt)?;
        let mut values = vec![Sql::Text(id.as_str().to_owned())];
        values.extend(columns(&obj, SWITCH).map_err(corrupt)?);
        upsert_session(conn, "has_switch", &names, values).map_err(err)?;
    }
    let clear: Vec<String> = names.iter().map(|name| format!("{name} = NULL")).collect();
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

/// Check the tombstone without decoding any session record or switch.
pub(crate) fn read_is_forgotten(context: ReadContext<'_>, id: &SessionId) -> Result<bool> {
    let (found, _) = context.read_with(|conn, version, path| {
        if version < 4 {
            return Ok(false);
        }
        is_forgotten(conn, id).map_err(|error| db_error("read", path, error))
    })?;
    Ok(found)
}
