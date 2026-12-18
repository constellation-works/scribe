//! The document tables of `scribe.db` (docs/design/0-scribe/2_design.md
//! §15.7, phase 7): `entries`, `claims`, `agent_tags`, `marks`, `pickups`
//! which replace `entries/`, `proposals.json`, `tags.json`,
//! `marks.json` and `pickups.json`. The SQL and row mapping the entry,
//! proposal, tag, mark and pickup handles share.
//!
//! - **Columns.** A top-level field of a record's serde shape is its own
//!   column, named as the field, as the session tables store theirs; a
//!   claim's candidate fields are `c_<field>` beside `has_candidate`. A row
//!   is read back through the same serde shape and the same checks a file
//!   gets ([`crate::codec`]), so a hand-edited row is refused as a
//!   hand-edited file was.
//! - **Writes.** An entry or a claim is written by its id (UPDATE, then
//!   INSERT for a new one); tags, marks and pickups are small lists,
//!   rewritten whole when they change. Every write runs inside the store
//!   write's transaction ([`crate::driver::sqlite::scope`]).

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

use super::ReadContext;
use crate::MarkRecord;
use crate::Pickup;
use crate::codec;
use crate::driver::sqlite::scope::Scope;
use crate::driver::sqlite::{
    Col, Conn as Connection, SqlErrorCode, SqlFailure, SqlResult, SqlValue as Sql, columns,
    db_error, from_sql, object, params_from_iter, quoted, stamp,
};
use crate::entry::{Entry, EntryId};
use crate::error::{Error, Result};
use crate::proposal::{Proposal, ProposalId};
use crate::tag::StoreTag;

/// The record kinds phase 7 moves, as `record_kinds` names them.
pub(crate) const KINDS: [&str; 5] = ["entries", "claims", "agent_tags", "marks", "pickups"];

/// An entry's fields, as columns of `entries`; `content` is the body.
const ENTRY: &[(&str, Col)] = &[
    ("id", Col::Text),
    ("tag", Col::Text),
    ("status", Col::Text),
    ("project", Col::Text),
    ("topics", Col::Json),
    ("related", Col::Json),
    ("provider", Col::Text),
    ("host", Col::Text),
    ("author", Col::Json),
    ("updated_by", Col::Json),
    ("created", Col::Text),
    ("updated", Col::Text),
    ("inactive_since", Col::Text),
    ("said", Col::Text),
    ("content_from", Col::Json),
    ("cite", Col::Json),
    ("retirement_reason", Col::Text),
    ("superseded_by", Col::Text),
    ("review_after", Col::Text),
    ("quote", Col::Text),
    ("window", Col::Json),
    ("evidence", Col::Text),
    ("as_of", Col::Text),
    ("approved_by", Col::Json),
    ("instruction", Col::Json),
    ("removal_instruction", Col::Json),
    ("stated_by", Col::Json),
    ("outcome", Col::Json),
    ("handoff_mode", Col::Text),
    ("decision", Col::Json),
    ("item", Col::Json),
];

/// A proposal's fields, as columns of `claims` (`id` is `n`, the
/// candidate is [`CANDIDATE`]).
const CLAIM: &[(&str, Col)] = &[
    ("kind", Col::Text),
    ("older", Col::Text),
    ("newer", Col::Text),
    ("reason", Col::Text),
    ("quotes", Col::Json),
    ("state", Col::Text),
    ("opened_at", Col::Text),
    ("settled_at", Col::Text),
    ("settled_by", Col::Json),
    ("author", Col::Json),
    ("updated_by", Col::Json),
    ("settled_author", Col::Json),
    ("closed_reason", Col::Text),
    ("instruction", Col::Json),
];

/// A candidate's fields, as `c_<field>` columns of `claims`.
const CANDIDATE: &[(&str, Col)] = &[
    ("tag", Col::Text),
    ("role", Col::Text),
    ("quote", Col::Text),
    ("context", Col::Text),
    ("statement", Col::Text),
    ("subject", Col::Text),
    ("evidence", Col::Text),
    ("cite", Col::Json),
    ("project", Col::Text),
    ("provider", Col::Text),
    ("host", Col::Text),
    ("admitted", Col::Json),
];

/// A store tag's fields, as columns of `agent_tags`.
const TAG: &[(&str, Col)] = &[
    ("name", Col::Text),
    ("aliases", Col::Json),
    ("description", Col::Text),
    ("stale_after_days", Col::Int),
    ("author", Col::Json),
    ("updated_by", Col::Json),
    ("created", Col::Text),
    ("updated", Col::Text),
];

/// A mark's fields, as columns of `marks` after `position`.
const MARK: &[(&str, Col)] = &[
    ("session", Col::Text),
    ("message", Col::Text),
    ("prompt_sha256", Col::Text),
    ("marker", Col::Int),
    ("outcome", Col::Text),
    ("entry", Col::Text),
    ("code", Col::Text),
    ("attempts", Col::Int),
    ("at", Col::Text),
];

/// A pickup's fields, as columns of `pickups` after `position`.
const PICKUP: &[(&str, Col)] = &[
    ("entry", Col::Text),
    ("author", Col::Json),
    ("at", Col::Text),
    ("result", Col::Text),
    ("rejected", Col::Bool),
];

/// An entry row that did not decode, by its id.
#[derive(Debug)]
pub(crate) struct BadEntry {
    /// `<root>/scribe.db#entries/<id>`.
    pub path: PathBuf,
    /// Its id, when that much reads.
    pub id: Option<EntryId>,
    /// Always [`Error::Corrupt`], naming the row.
    pub error: Error,
}

/// An erased text or legacy source token's UTF-8 byte length and SHA-256
/// digest (64 lowercase hex characters), keyed with its obligation's salt.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextDigest {
    pub len: usize,
    pub sha256: String,
}

/// One committed entry-forget archive erasure waiting for post-commit
/// completion across legacy archives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingArchiveForget {
    pub id: i64,
    pub entry: EntryId,
    pub salt: String,
    pub digests: Vec<TextDigest>,
}

/// Where a row lives, for an error: `<root>/scribe.db#<table>/<key>`.
fn row_path(db: &Path, table: &str, key: &str) -> PathBuf {
    PathBuf::from(format!("{}#{table}/{key}", db.display()))
}

/// The columns of `value`, which must have no field `spec` lacks: a field
/// added to a record without a column is refused here, never dropped.
fn row(
    db: &Path,
    what: &str,
    obj: &Map<String, Value>,
    spec: &[(&str, Col)],
    elsewhere: &[&str],
) -> Result<Vec<Sql>> {
    if let Some(extra) = obj
        .keys()
        .find(|key| !spec.iter().any(|(name, _)| name == key) && !elsewhere.contains(&key.as_str()))
    {
        return Err(Error::corrupt(
            db,
            format!("{what} has a field scribe.db has no column for: {extra}"),
        ));
    }
    columns(obj, spec).map_err(|entry| Error::corrupt(db, format!("{what}: {entry}")))
}

/// `value` as `what`'s JSON object for its row in `db`.
pub fn serialized<T: serde::Serialize>(
    db: &Path,
    what: &str,
    value: &T,
) -> Result<Map<String, Value>> {
    object(value).map_err(|entry| Error::corrupt(db, format!("{what}: {entry}")))
}

/// Read the `spec` columns of `table` (with `extra` columns first), one
/// object per row in `order`.
fn objects(
    conn: &Connection,
    db: &Path,
    table: &str,
    extra: &[(&str, Col)],
    spec: &[(&str, Col)],
    order: &str,
) -> Result<Vec<Map<String, Value>>> {
    objects_where(conn, db, table, extra, spec, order, "")
}

fn objects_where(
    conn: &Connection,
    db: &Path,
    table: &str,
    extra: &[(&str, Col)],
    spec: &[(&str, Col)],
    order: &str,
    condition: &str,
) -> Result<Vec<Map<String, Value>>> {
    let err = |error| db_error("read", db, error);
    let all: Vec<&(&str, Col)> = extra.iter().chain(spec).collect();
    let names: Vec<String> = all.iter().map(|(name, _)| quoted(name)).collect();
    let mut select = conn
        .prepare(&format!(
            "SELECT {} FROM {table} {condition} ORDER BY {order}",
            names.join(", ")
        ))
        .map_err(err)?;
    let mut rows = select.query([]).map_err(err)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(err)? {
        let mut obj = Map::new();
        for (index, (name, col)) in all.iter().enumerate() {
            let value = from_sql(name, row.get::<_, Sql>(index).map_err(err)?, *col)
                .map_err(|entry| Error::corrupt(row_path(db, table, &index.to_string()), entry))?;
            obj.insert((*name).to_owned(), value);
        }
        out.push(obj);
    }
    Ok(out)
}

fn insert(conn: &Connection, table: &str, spec: &[&str], values: Vec<Sql>) -> SqlResult<()> {
    let names: Vec<String> = spec.iter().map(|name| quoted(name)).collect();
    let marks: Vec<String> = (1..=spec.len()).map(|index| format!("?{index}")).collect();
    conn.execute(
        &format!(
            "INSERT INTO {table} ({}) VALUES ({})",
            names.join(", "),
            marks.join(", ")
        ),
        params_from_iter(values),
    )?;
    Ok(())
}

fn names<'a>(spec: &'a [(&'a str, Col)]) -> impl Iterator<Item = &'a str> {
    spec.iter().map(|(name, _)| *name)
}

/// Whether the documents live in the database: schema 5 or newer and a
/// `record_kinds` row for every kind of [`KINDS`].
pub(crate) fn moved(conn: &Connection, version: u32) -> SqlResult<bool> {
    if version < 5 {
        return Ok(false);
    }
    let other_count: i64 = conn.query_row(
        "SELECT count(*) FROM record_kinds WHERE kind IN
             ('entries', 'claims', 'agent_tags', 'marks', 'pickups')",
        [],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(other_count).is_ok_and(|count| count == KINDS.len()))
}

/// Record that the documents moved in: a row for every kind, with the
/// `pre-sqlite-<date>` directory its files went to, or `None` when it had
/// none. A kind already marked keeps its row.
pub(crate) fn mark_moved(
    conn: &Connection,
    now: OffsetDateTime,
    moved_to: impl Fn(&str) -> Option<String>,
) -> SqlResult<()> {
    for kind in KINDS {
        conn.execute(
            "INSERT INTO record_kinds (kind, moved_at, moved_to) VALUES (?1, ?2, ?3)
             ON CONFLICT (kind) DO NOTHING",
            (kind, stamp(now), moved_to(kind)),
        )?;
    }
    Ok(())
}

/// Run `f` on the write's connection inside a store write, else a read-only
/// connection, when the documents live in the database; `None` when they are
/// still files (or there is no database).
pub(crate) fn read<T>(
    root: &Path,
    operation: impl FnOnce(&Connection, u32, &Path) -> Result<T>,
) -> Result<Option<T>> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        if !moved(conn, version).map_err(|error| db_error("read", path, error))? {
            return Ok(None);
        }
        operation(conn, version, path).map(Some)
    })?;
    Ok(found)
}

/// [`read`] using `context`'s reader mode (standard or sidecar-free snapshot).
pub(crate) fn read_with<T>(
    context: ReadContext<'_>,
    operation: impl FnOnce(&Connection, u32, &Path) -> Result<T>,
) -> Result<Option<T>> {
    let (found, _) = context.read_with(|conn, version, path| {
        if !moved(conn, version).map_err(|error| db_error("read", path, error))? {
            return Ok(None);
        }
        operation(conn, version, path).map(Some)
    })?;
    Ok(found)
}

/// Every entry, by id; a row that does not decode is a [`BadEntry`].
pub(crate) fn entries(
    conn: &Connection,
    version: u32,
    db: &Path,
) -> Result<Vec<std::result::Result<Entry, BadEntry>>> {
    let extra = [("content", Col::Text)];
    let mut out = Vec::new();
    // Reads project only fields present in the recorded schema.
    let fields = match version {
        ..7 => &ENTRY[..ENTRY.len() - 3],
        7..17 => &ENTRY[..ENTRY.len() - 2],
        _ => ENTRY,
    };
    for mut obj in objects(conn, db, "entries", &extra, fields, "tag, n")? {
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let tag = obj
            .get("tag")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let path = row_path(db, "entries", &id);
        let content = match obj.remove("content") {
            Some(Value::String(code)) => code,
            _ => String::new(),
        };
        let decoded = serde_json::from_value::<Entry>(Value::Object(obj))
            .map_err(|error| Error::corrupt(&path, error))
            .and_then(|entry| codec::checked_entry(&path, entry, &content, &id, &tag));
        // A row that does not read is skipped and reported, as a file was;
        // any other failure fails the read.
        match decoded {
            Ok(entry) => out.push(Ok(entry)),
            Err(error @ Error::Corrupt { .. }) => out.push(Err(BadEntry {
                path,
                id: id.parse().ok(),
                error,
            })),
            Err(other) => return Err(other),
        }
    }
    Ok(out)
}

/// Write `entry` by its id; `new` refuses one whose id is taken, since ids
/// come from the listing and a taken one means the listing missed it.
pub fn put_entry(
    conn: &Connection,
    db: &Path,
    entry: &Entry,
    new: bool,
    fail: impl Fn(SqlFailure) -> Error,
) -> Result<()> {
    let id = entry.id.to_string();
    codec::validate_entry(
        &row_path(db, "entries", &id),
        entry,
        &entry.content,
        &id,
        entry.tag.as_str(),
    )?;
    let obj = serialized(db, "an entry", entry)?;
    let mut values = row(db, "an entry", &obj, ENTRY, &[])?;
    values.push(Sql::Text(entry.content.clone()));
    let count = i64::try_from(entry.id.number()).unwrap_or(i64::MAX);
    values.push(Sql::Integer(count));
    let mut cols: Vec<&str> = names(ENTRY).collect();
    cols.extend(["content", "n"]);
    let updated = if new {
        0
    } else {
        let set: Vec<String> = cols
            .iter()
            .enumerate()
            .skip(1)
            .map(|(index, col)| format!("{} = ?{}", quoted(col), index + 1))
            .collect();
        conn.execute(
            &format!("UPDATE entries SET {} WHERE id = ?1", set.join(", ")),
            params_from_iter(values.clone()),
        )
        .map_err(&fail)?
    };
    if updated > 0 {
        leave_no_old_page(db);
    }
    if updated == 0 {
        insert(conn, "entries", &cols, values).map_err(|error| {
            if matches!(
                error.sqlite_error_code(),
                Some(SqlErrorCode::ConstraintViolation)
            ) && new
            {
                Error::io(
                    "create",
                    row_path(db, "entries", &entry.id.to_string()),
                    std::io::Error::from(std::io::ErrorKind::AlreadyExists),
                )
            } else {
                fail(error)
            }
        })?;
    }
    Ok(())
}

/// Delete a handoff, retaining only its id so old references cannot name
/// a future handoff. Drop its pickups with it.
pub(crate) fn delete_handoff(conn: &Connection, db: &Path, id: &EntryId) -> Result<()> {
    let fail = |error| db_error("delete a handoff in", db, error);
    let id = id.to_string();
    conn.execute("INSERT INTO deleted_handoffs (id) VALUES (?1)", [&id])
        .map_err(fail)?;
    conn.execute("DELETE FROM pickups WHERE entry = ?1", [&id])
        .map_err(fail)?;
    conn.execute("DELETE FROM entries WHERE id = ?1", [&id])
        .map_err(fail)?;
    Ok(())
}

/// Handoff ids that must not be allocated again.
pub(crate) fn deleted_handoffs(conn: &Connection, version: u32, db: &Path) -> Result<Vec<EntryId>> {
    let fail = |source| db_error("read deleted handoff ids from", db, source);
    if version < 14 {
        return Ok(Vec::new());
    }
    let mut query = conn
        .prepare("SELECT id FROM deleted_handoffs")
        .map_err(fail)?;
    let rows = query
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(fail)?;
    rows.map(|row| {
        row.map_err(fail)?
            .parse()
            .map_err(|error| Error::corrupt(db, error))
    })
    .collect()
}

/// Every claim, by id, checked as `proposals.json` was.
pub(crate) fn claims(conn: &Connection, db: &Path) -> Result<Vec<Proposal>> {
    claims_matching(conn, db, "")
}

/// Read one claim by its numeric id, without decoding unrelated rows.
pub(crate) fn claim(conn: &Connection, db: &Path, id: crate::ProposalId) -> Result<Vec<Proposal>> {
    claims_matching(conn, db, &format!("WHERE n = {}", id.number()))
}

fn claims_matching(conn: &Connection, db: &Path, condition: &str) -> Result<Vec<Proposal>> {
    let mut extra: Vec<(&str, Col)> = vec![("n", Col::Int), ("has_candidate", Col::Bool)];
    let cand: Vec<(String, Col)> = CANDIDATE
        .iter()
        .map(|(name, col)| (format!("c_{name}"), *col))
        .collect();
    extra.extend(cand.iter().map(|(name, col)| (name.as_str(), *col)));
    let mut out = Vec::new();
    for mut obj in objects_where(conn, db, "claims", &extra, CLAIM, "n", condition)? {
        let count = obj
            .remove("n")
            .and_then(|value| value.as_i64())
            .unwrap_or(0);
        let path = row_path(db, "claims", &format!("p-{count}"));
        obj.insert("id".into(), Value::String(format!("p-{count}")));
        let has = obj
            .remove("has_candidate")
            .and_then(|value| value.as_bool())
            == Some(true);
        let mut candidate = Map::new();
        for (name, _) in CANDIDATE {
            if let Some(value) = obj.remove(&format!("c_{name}")) {
                candidate.insert((*name).to_owned(), value);
            }
        }
        obj.insert(
            "candidate".into(),
            if has {
                Value::Object(candidate)
            } else {
                Value::Null
            },
        );
        let proposal: Proposal = serde_json::from_value(Value::Object(obj))
            .map_err(|error| Error::corrupt(&path, error))?;
        codec::check_proposals(&path, std::slice::from_ref(&proposal))?;
        out.push(proposal);
    }
    Ok(out)
}

/// Write the claims that differ between `before` and `after` by id, and
/// delete those `after` lacks.
pub(crate) fn put_claims(
    conn: &Connection,
    db: &Path,
    before: &[Proposal],
    after: &[Proposal],
    fail: impl Fn(SqlFailure) -> Error,
) -> Result<()> {
    let n_of = |id: ProposalId| i64::try_from(id.number()).unwrap_or(i64::MAX);
    for claim in after {
        if before.iter().any(|proposal| proposal == claim) {
            continue;
        }
        let mut obj = serialized(db, "a claim", claim)?;
        let candidate = match obj.remove("candidate") {
            Some(Value::Object(object)) => Some(object),
            _ => None,
        };
        let mut values = row(db, "a claim", &obj, CLAIM, &["id"])?;
        let mut cols: Vec<String> = names(CLAIM).map(str::to_owned).collect();
        values.push(Sql::Integer(i64::from(candidate.is_some())));
        cols.push("has_candidate".into());
        let empty = Map::new();
        let object = candidate.as_ref().unwrap_or(&empty);
        values.extend(row(db, "a claim's candidate", object, CANDIDATE, &[])?);
        cols.extend(names(CANDIDATE).map(|name| format!("c_{name}")));
        values.push(Sql::Integer(n_of(claim.id)));
        cols.push("n".into());
        let set: Vec<String> = cols
            .iter()
            .enumerate()
            .take(cols.len() - 1)
            .map(|(index, col)| format!("{} = ?{}", quoted(col), index + 1))
            .collect();
        let updated = conn
            .execute(
                &format!(
                    "UPDATE claims SET {} WHERE n = ?{}",
                    set.join(", "),
                    cols.len()
                ),
                params_from_iter(values.clone()),
            )
            .map_err(&fail)?;
        if updated == 0 {
            let cols: Vec<&str> = cols.iter().map(String::as_str).collect();
            insert(conn, "claims", &cols, values).map_err(&fail)?;
        } else {
            leave_no_old_page(db);
        }
    }
    for gone in before
        .iter()
        .filter(|right| !after.iter().any(|left| left.id == right.id))
    {
        conn.execute("DELETE FROM claims WHERE n = ?1", [n_of(gone.id)])
            .map_err(&fail)?;
        leave_no_old_page(db);
    }
    Ok(())
}

/// After a row's text changed: ask the write's commit to attempt a WAL
/// `TRUNCATE` checkpoint, whose frames still hold the old page.
/// `secure_delete` scrubs the committed page image, which WAL mode writes
/// to `scribe.db-wal`. Commit makes the erasure visible to new readers; a
/// successful checkpoint removes the older page image from the main file
/// and prior WAL frames, as a whole-file rewrite of an entry or of
/// `proposals.json` left none. A pinned reader can defer that physical
/// cleanup until a later checkpoint without failing the committed write.
fn leave_no_old_page(db: &Path) {
    if let Some(root) = db.parent() {
        Scope::truncate_later(root);
    }
}

/// Every store tag, by name.
pub(crate) fn tags(conn: &Connection, db: &Path) -> Result<Vec<StoreTag>> {
    let mut out = Vec::new();
    for obj in objects(conn, db, "agent_tags", &[], TAG, "name")? {
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        out.push(
            serde_json::from_value(Value::Object(obj))
                .map_err(|error| Error::corrupt(row_path(db, "agent_tags", &name), error))?,
        );
    }
    codec::check_tags(&row_path(db, "agent_tags", "*"), &out)?;
    Ok(out)
}

/// Replace every store tag.
pub(crate) fn put_tags(
    conn: &Connection,
    db: &Path,
    tags: &[StoreTag],
    fail: impl Fn(SqlFailure) -> Error,
) -> Result<()> {
    conn.execute("DELETE FROM agent_tags", []).map_err(&fail)?;
    let cols: Vec<&str> = names(TAG).collect();
    for tag in tags {
        let obj = serialized(db, "a store tag", tag)?;
        insert(
            conn,
            "agent_tags",
            &cols,
            row(db, "a store tag", &obj, TAG, &[])?,
        )
        .map_err(&fail)?;
    }
    Ok(())
}

/// A small list table read back as `T`, in `position` order.
fn list<T: serde::de::DeserializeOwned>(
    conn: &Connection,
    db: &Path,
    table: &str,
    spec: &[(&str, Col)],
) -> Result<Vec<T>> {
    let mut out = Vec::new();
    for (index, obj) in objects(conn, db, table, &[], spec, "position")?
        .into_iter()
        .enumerate()
    {
        out.push(
            serde_json::from_value(Value::Object(obj))
                .map_err(|error| Error::corrupt(row_path(db, table, &index.to_string()), error))?,
        );
    }
    Ok(out)
}

/// Replace a small list table, in order.
fn put_list<T: serde::Serialize>(
    conn: &Connection,
    db: &Path,
    table: &str,
    spec: &[(&str, Col)],
    items: &[T],
    fail: impl Fn(SqlFailure) -> Error,
) -> Result<()> {
    conn.execute(&format!("DELETE FROM {table}"), [])
        .map_err(&fail)?;
    let mut cols: Vec<&str> = names(spec).collect();
    cols.push("position");
    for (index, item) in items.iter().enumerate() {
        let obj = serialized(db, table, item)?;
        let mut values = row(db, table, &obj, spec, &[])?;
        values.push(Sql::Integer(i64::try_from(index).unwrap_or(i64::MAX)));
        insert(conn, table, &cols, values).map_err(&fail)?;
    }
    Ok(())
}

/// Every mark, in order.
pub(crate) fn marks(conn: &Connection, db: &Path) -> Result<Vec<MarkRecord>> {
    let marks = list(conn, db, "marks", MARK)?;
    codec::check_marks(&row_path(db, "marks", "*"), &marks)?;
    Ok(marks)
}

/// Replace every mark.
pub(crate) fn put_marks(
    conn: &Connection,
    db: &Path,
    marks: &[MarkRecord],
    fail: impl Fn(SqlFailure) -> Error,
) -> Result<()> {
    put_list(conn, db, "marks", MARK, marks, fail)
}

/// Every pickup, in order.
pub(crate) fn pickups(conn: &Connection, db: &Path) -> Result<Vec<Pickup>> {
    let pickups = list(conn, db, "pickups", PICKUP)?;
    codec::check_pickups(&row_path(db, "pickups", "*"), &pickups)?;
    Ok(pickups)
}

/// Replace every pickup.
pub(crate) fn put_pickups(
    conn: &Connection,
    db: &Path,
    pickups: &[Pickup],
    fail: impl Fn(SqlFailure) -> Error,
) -> Result<()> {
    put_list(conn, db, "pickups", PICKUP, pickups, fail)
}

fn is_hex64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Every pending archive-erasure obligation, oldest first.
pub(crate) fn pending_archive_forgets(
    conn: &Connection,
    db: &Path,
) -> Result<Vec<PendingArchiveForget>> {
    let err = |source| db_error("read", db, source);
    let mut select = conn
        .prepare("SELECT id, entry, salt, digests FROM pending_archive_forgets ORDER BY id")
        .map_err(err)?;
    let rows = select
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, entry_str, salt, digests_json) = row.map_err(err)?;
        let path = row_path(db, "pending_archive_forgets", &id.to_string());
        let entry: EntryId = entry_str
            .parse()
            .map_err(|error| Error::corrupt(&path, error))?;
        if !is_hex64(&salt) {
            return Err(Error::corrupt(&path, "salt must be 64 lowercase hex chars"));
        }
        let digests: Vec<TextDigest> =
            serde_json::from_str(&digests_json).map_err(|error| Error::corrupt(&path, error))?;
        for digest in &digests {
            if digest.len == 0 || !is_hex64(&digest.sha256) {
                return Err(Error::corrupt(
                    &path,
                    "digest must have positive length and 64 lowercase hex chars",
                ));
            }
        }
        out.push(PendingArchiveForget {
            id,
            entry,
            salt,
            digests,
        });
    }
    Ok(out)
}

/// Remove completed archive-erasure obligations by row id.
pub(crate) fn delete_pending_archive_forgets(
    conn: &Connection,
    ids: &[i64],
    fail: impl Fn(SqlFailure) -> Error,
) -> Result<()> {
    for &id in ids {
        conn.execute("DELETE FROM pending_archive_forgets WHERE id = ?1", [id])
            .map_err(&fail)?;
    }
    Ok(())
}
