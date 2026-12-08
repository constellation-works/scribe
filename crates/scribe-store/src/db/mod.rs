//! What is left of `db/` while the store layout moves
//! (docs/design/0-scribe/specs/store-layout.md): the SQL and row mapping of
//! each table family, the file store's leftovers, and the `Store` methods
//! behind a write. The mechanism under them is `driver/` and the record
//! formats `codec/`; the re-exports below keep the names the code still here
//! calls them by until its slice moves it.

pub(crate) mod documents;
mod groups;
pub(crate) mod locks;
pub(crate) mod memory;
pub(super) mod sessions;
pub(crate) mod write;

use cw_sqlite::rusqlite::{self, Connection};
use std::path::Path;

use crate::error::Result;

// The moved items under the `db::` names the bodies still here and in
// `repository/` call them by (a move changes no body).
pub(crate) use crate::codec;
pub(crate) use crate::driver::files;
pub(crate) use crate::driver::sqlite::{
    Conn, DB_FILE, database, db_error, from_sqlite_error, open_new_writer, open_writer, schema,
    scope, truncate_wal, truncate_wal_of, write_error,
};
pub(super) use crate::repository::messages::{
    insert_group_only_in, optimize_fts, search_messages, upsert_in,
};
// The documents' SQL, which lives with their handles, under the names the
// importer, the archive erasure and the export call it by.
pub(crate) use crate::repository::documents::{
    PendingArchiveForget, TextDigest, delete_pending_archive_forgets,
    mark_moved as mark_documents_moved, moved as documents_moved, pending_archive_forgets,
};
pub use groups::{
    CaptureState, ClaudeCapturePosition, ClaudeGroupCapture, ClaudeSeenIds, CloseHeader, GroupRows,
    MemberWindow, ReadGroupRows, RowError,
};
pub use memory::{FileOp, HistoryRow, MemoryCommit, PendingRow, Revision};
pub(super) use memory::{Journal, Writer, revision_at};
pub use memory::{LEGACY_NOW_REASON, memory_view, pending_read};
pub(crate) use memory::{history_all, history_of};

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
    let (found, _) = memory::read(root, |conn, version, path| {
        let sessions_moved =
            sessions::moved(conn, version).map_err(|e| db_error("read", path, e))?;
        let docs_moved = documents_moved(conn, version).map_err(|e| db_error("read", path, e))?;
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

/// Whether `id` has a forgotten row in `sessions`.
pub(super) fn is_forgotten(conn: &Connection, id: &crate::SessionId) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sessions
         WHERE provider_session = ?1 AND forgotten IS NOT NULL)",
        [id.as_str()],
        |row| row.get(0),
    )
}
