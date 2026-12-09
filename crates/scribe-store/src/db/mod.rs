//! What is left of `db/` while the store layout moves
//! (docs/design/0-scribe/specs/store-layout.md): the store-wide export
//! and the methods behind a write. The
//! re-exports keep the paths used by code still awaiting its fold.

pub(crate) mod documents;
mod export;
pub(crate) mod write;

use std::path::Path;

use crate::error::Result;
use crate::repository::{documents as document_rows, sessions};

// The moved items under their old `db::` names until the final slice.
pub(crate) use crate::driver::files;
pub(crate) use crate::driver::sqlite::{
    database, db_error, from_sqlite_error, open_new_writer, truncate_wal_of,
};

#[cfg(any(test, feature = "test-support"))]
pub(crate) use crate::driver::sqlite::Conn;

/// What `scribe export --as jsonl` read from `scribe.db`, with which record
/// kinds already live there.
#[derive(Default)]
pub(crate) struct DbExport {
    /// Whether the session tables live in `scribe.db`.
    pub sessions_moved: bool,
    /// Whether the document tables live in `scribe.db`.
    pub docs_moved: bool,
    /// Rows from whichever kinds live in `scribe.db`, in table then row order.
    pub rows: Vec<(&'static str, serde_json::Value)>,
}

/// Read every moved table's rows for `scribe export --as jsonl`, read-only.
pub(crate) fn read_export(
    root: &Path,
    session_tables: &[(&'static str, &str)],
    doc_tables: &[(&'static str, &str)],
) -> Result<DbExport> {
    let (found, _) = crate::driver::sqlite::read(root, |conn, version, path| {
        let sessions_moved =
            sessions::moved(conn, version).map_err(|e| db_error("read", path, e))?;
        let docs_moved =
            document_rows::moved(conn, version).map_err(|e| db_error("read", path, e))?;
        let mut rows = Vec::new();
        if sessions_moved {
            rows.extend(sessions::export_rows(conn, version, path, session_tables)?);
        }
        if docs_moved {
            rows.extend(sessions::export_rows(conn, version, path, doc_tables)?);
        }
        if version >= 9 {
            let tables = [
                ("groups", "id"),
                ("group_seats", "group_id, name"),
                ("group_members", "position"),
            ];
            rows.extend(sessions::export_rows(conn, version, path, &tables)?);
        }
        Ok(DbExport {
            sessions_moved,
            docs_moved,
            rows,
        })
    })?;
    Ok(found)
}
