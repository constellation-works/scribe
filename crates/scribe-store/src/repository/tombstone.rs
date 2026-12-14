//! Session tombstones shared by record reads, writers and archive cleanup.

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

use crate::driver::sqlite::{Conn, SqlResult, db_error, read};
use crate::repository::ReadContext;
use crate::{Error, Result, SessionId};

/// A forgotten row's short id and forget time, for archive cleanup.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tombstone {
    pub number: NonZeroU64,
    pub at: OffsetDateTime,
}

/// Whether `id` has a forgotten row in `sessions`.
pub(crate) fn is_forgotten(conn: &Conn, id: &SessionId) -> SqlResult<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sessions
         WHERE provider_session = ?1 AND forgotten IS NOT NULL)",
        [id.as_str()],
        |row| row.get(0),
    )
}

/// Where a row lives, for an error: `<root>/scribe.db#s-<n>`.
pub(super) fn row_path(db: &Path, count: i64) -> PathBuf {
    PathBuf::from(format!("{}#s-{count}", db.display()))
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

/// Forgotten session ids, without loading session payloads.
/// `None` means sessions have not moved into the database yet.
pub(crate) fn read_forgotten(root: &Path) -> Result<Option<BTreeMap<SessionId, Tombstone>>> {
    let (found, _) = read(root, |conn, version, path| {
        if !moved(conn, version).map_err(|error| db_error("read", path, error))? {
            return Ok(None);
        }
        forgotten(conn, version, path).map(Some)
    })?;
    Ok(found)
}

/// [`read_forgotten`] using `context`'s reader mode (standard or snapshot).
pub(crate) fn read_forgotten_with(
    context: ReadContext<'_>,
) -> Result<Option<BTreeMap<SessionId, Tombstone>>> {
    let (found, _) = context.read_with(|conn, version, path| {
        if !moved(conn, version).map_err(|error| db_error("read", path, error))? {
            return Ok(None);
        }
        forgotten(conn, version, path).map(Some)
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
    let err = |source| db_error("read sessions from", db, source);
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
        let count: i64 = row.get(0).map_err(err)?;
        let id: String = row.get(1).map_err(err)?;
        let at: String = row.get(2).map_err(err)?;
        let id: SessionId = id
            .parse()
            .map_err(|error| Error::corrupt(row_path(db, count), error))?;
        let at = OffsetDateTime::parse(&at, &time::format_description::well_known::Rfc3339)
            .map_err(|error| Error::corrupt(row_path(db, count), format!("forgotten: {error}")))?;
        let number = NonZeroU64::new(u64::try_from(count).unwrap_or(0))
            .ok_or_else(|| Error::corrupt(row_path(db, count), "row id is not positive"))?;
        out.insert(id, Tombstone { number, at });
    }
    Ok(out)
}
