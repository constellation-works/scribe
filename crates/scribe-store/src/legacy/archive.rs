//! The archive tables (docs/design/0-scribe/2_design.md §15.7, phase 8): the
//! records of the `pre-sqlite-<date>/` and `pre-issue-<date>/` directories
//! the file store left, imported once and kept as JSON so `forget` can
//! erase from them without a file decoder.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use time::OffsetDateTime;

use crate::driver::sqlite::{Conn as Connection, db_error, stamp};
use crate::error::{Error, Result};

/// One archived record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ArchiveRow {
    pub id: i64,
    pub archive: String,
    pub path: String,
    pub line: u32,
    pub kind: String,
    pub record: Value,
}

/// Whether the archive directory `name` was imported.
pub(crate) fn imported(conn: &Connection, db: &Path, name: &str) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM archives WHERE name = ?1)",
        [name],
        |row| row.get(0),
    )
    .map_err(|error| db_error("read archives from", db, error))
}

/// Record that the directory `name` and its `files` were imported.
pub(crate) fn put_archive(
    conn: &Connection,
    db: &Path,
    name: &str,
    files: usize,
    now: OffsetDateTime,
) -> Result<()> {
    conn.execute(
        "INSERT INTO archives (name, imported, files) VALUES (?1, ?2, ?3)",
        (name, stamp(now), i64::try_from(files).unwrap_or(i64::MAX)),
    )
    .map(drop)
    .map_err(|error| db_error("import archives into", db, error))
}

/// Insert one archived record.
pub(crate) fn put_record(
    conn: &Connection,
    db: &Path,
    archive: &str,
    path: &str,
    line: u32,
    kind: &str,
    record: &Value,
) -> Result<()> {
    conn.execute(
        "INSERT INTO archive_records (archive, path, line, kind, record)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (archive, path, line, kind, record.to_string()),
    )
    .map(drop)
    .map_err(|error| db_error("import archives into", db, error))
}

/// How many records of each kind the archive `name` holds.
pub(crate) fn counts(conn: &Connection, db: &Path, name: &str) -> Result<BTreeMap<String, usize>> {
    let err = |error| db_error("read archives from", db, error);
    let mut select = conn
        .prepare("SELECT kind, count(*) FROM archive_records WHERE archive = ?1 GROUP BY kind")
        .map_err(err)?;
    let rows = select
        .query_map([name], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(err)?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (kind, count) = row.map_err(err)?;
        out.insert(kind, usize::try_from(count).unwrap_or(0));
    }
    Ok(out)
}

/// Every archived record of the `kinds`, in archive, path and line order.
pub(crate) fn records(conn: &Connection, db: &Path, kinds: &[&str]) -> Result<Vec<ArchiveRow>> {
    let err = |source| db_error("read archives from", db, source);
    let mut select = conn
        .prepare(
            "SELECT id, archive, path, line, kind, record FROM archive_records
             ORDER BY archive, path, line",
        )
        .map_err(err)?;
    let rows = select
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, u32>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, archive, path, line, kind, record) = row.map_err(err)?;
        if !kinds.contains(&kind.as_str()) {
            continue;
        }
        let record = serde_json::from_str(&record).map_err(|error| {
            Error::corrupt(
                db.with_file_name(format!("scribe.db#archive_records/{id}")),
                error,
            )
        })?;
        out.push(ArchiveRow {
            id,
            archive,
            path,
            line,
            kind,
            record,
        });
    }
    Ok(out)
}

/// Replace an archived record's JSON.
pub(crate) fn update(conn: &Connection, db: &Path, id: i64, record: &Value) -> Result<()> {
    conn.execute(
        "UPDATE archive_records SET record = ?2 WHERE id = ?1",
        (id, record.to_string()),
    )
    .map(drop)
    .map_err(|error| db_error("erase from the archives of", db, error))
}

/// Delete an archived record.
pub(crate) fn delete(conn: &Connection, db: &Path, id: i64) -> Result<()> {
    conn.execute("DELETE FROM archive_records WHERE id = ?1", [id])
        .map(drop)
        .map_err(|error| db_error("erase from the archives of", db, error))
}
