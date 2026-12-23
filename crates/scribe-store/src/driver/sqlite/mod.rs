//! `scribe.db`: the SQLite database beside the files
//! (docs/design/0-scribe/2_design.md §15.7). Phase 4 keeps the session pass's
//! messages here, with an FTS5 index for BM25 search, and creates the
//! memory tables phase 5 fills. This is the only unit that uses
//! `cw-sqlite` and its re-exported `rusqlite`
//! (scripts/check-dependency-direction.sh).
//!
//! Opening, owner-only file checks, WAL configuration (`synchronous = FULL`,
//! `foreign_keys = ON`, `PersistWal`, `secure_delete = ON`), clock-bounded
//! lock waits, read-only / immutable-copy opens, schema migrations keyed on
//! `PRAGMA user_version`, newer-schema refusal (STD-03 R10), and WAL
//! `TRUNCATE` checkpoints all go through `cw-sqlite`. Scribe keeps its
//! thread-local write scope and savepoints ([`scope`]) and its migration
//! steps ([`schema`]). `specs/store.md` gives every table's types and
//! constraints.

pub(crate) mod column;
pub(crate) mod schema;
pub(crate) mod scope;
#[cfg(test)]
mod tests;

use cw_sqlite::rusqlite::{self, Connection};
use cw_sqlite::{Db, Writer as SqliteWriter};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::{Error, Result};
use schema::MIGRATIONS;

pub(crate) use column::{Col, columns, from_sql, object, quoted};
pub(crate) use cw_sqlite::Error as SqliteError;
#[cfg(test)]
pub(crate) use cw_sqlite::rusqlite::StatementStatus;
pub(crate) use cw_sqlite::rusqlite::types::Value as SqlValue;
pub(crate) use cw_sqlite::rusqlite::{
    Error as SqlFailure, ErrorCode as SqlErrorCode, OptionalExtension, Result as SqlResult,
    Row as SqlRow, Statement as SqlStatement, params, params_from_iter,
};

/// The database's file name under the store root.
pub const DB_FILE: &str = "scribe.db";

/// The default SQLite writer wait and per-session advisory lock wait (STD-03 R7).
pub(crate) const DEFAULT_LOCK_WAIT: Duration = Duration::from_secs(10);

/// A `scribe.db` connection, as the store's writers hold it.
pub(crate) type Conn = Connection;

/// The connection of a store write, as [`open_writer`] hands it out.
pub(crate) type WriteConn = SqliteWriter;

/// The newest schema version this build reads and writes.
pub(crate) fn schema() -> u32 {
    u32::try_from(MIGRATIONS.len()).unwrap_or(u32::MAX)
}

/// The `cw-sqlite` handle for `scribe.db` under `root`, with `secure_delete`
/// enabled so forgotten or redacted text is overwritten on freed pages.
pub(crate) fn database(root: &Path, wait: Duration) -> Db {
    Db::new(root.join(DB_FILE), MIGRATIONS)
        .lock_wait(wait)
        .secure_delete(true)
}

/// Whether `scribe.db` exists under `root`. A read: nothing is created and no
/// write lock is taken, so a store with no database stays without one.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn database_exists(root: &Path, wait: Duration) -> Result<bool> {
    let started = Instant::now();
    match database(root, wait).read() {
        Ok(_) => Ok(true),
        Err(cw_sqlite::Error::Missing { .. }) => Ok(false),
        Err(error) => Err(from_sqlite_error(error, started)),
    }
}

/// Convert a `cw-sqlite` error into the store's typed [`Error`], keeping its
/// stable code, sentence, and elapsed lock wait.
pub(crate) fn from_sqlite_error(error: cw_sqlite::Error, started: Instant) -> Error {
    match error {
        cw_sqlite::Error::File(error) => Error::from(error),
        cw_sqlite::Error::Missing { path } => Error::io(
            "open",
            path,
            std::io::Error::from(std::io::ErrorKind::NotFound),
        ),
        cw_sqlite::Error::Locked { path, .. } => Error::Locked {
            path,
            holder: String::from("another scribe.db connection"),
            waited_ms: started.elapsed().as_millis(),
        },
        cw_sqlite::Error::Corrupt { path, source } => Error::corrupt(path, source),
        cw_sqlite::Error::CheckFailed { path, problems } => {
            Error::corrupt(path, problems.join("; "))
        }
        cw_sqlite::Error::Incompatible {
            path,
            found,
            supported,
        } => Error::NewerFormat {
            path,
            found,
            supported,
        },
        cw_sqlite::Error::Unsettled {
            path,
            high,
            supported,
            ..
        } => Error::UnsettledSchema {
            path,
            high,
            supported,
        },
        cw_sqlite::Error::NotWal { path, mode } => Error::Database {
            action: "switch to WAL",
            path,
            source: format!("journal_mode stayed {mode}").into(),
        },
        // Snapshot and strict reads refuse missing sidecars or an ambiguous
        // WAL rather than creating sidecars or silently omitting WAL frames.
        cw_sqlite::Error::WalUnavailable {
            path,
            missing,
            source,
        } => Error::Database {
            action: "read",
            path,
            source: match source {
                Some(source) => Box::new(source),
                None => {
                    let files: Vec<_> = missing
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect();
                    format!("write-ahead log files missing: {}", files.join(", ")).into()
                }
            },
        },
        cw_sqlite::Error::Migration { path, source, .. } => Error::Database {
            action: "migrate",
            path,
            source: Box::new(source),
        },
        cw_sqlite::Error::Sqlite {
            action,
            path,
            source,
        } => Error::Database {
            action,
            path,
            source: Box::new(source),
        },
    }
}

/// Read `f` from the database under `root` read-only through `cw-sqlite`.
/// A missing or empty database reads as `T::default()`.
pub(crate) fn read<T: Default>(
    root: &Path,
    operation: impl FnOnce(&Connection, u32, &Path) -> Result<T>,
) -> Result<(T, bool)> {
    let path = root.join(DB_FILE);
    // Inside a store write on this thread, read what it has written so far.
    if let Some(writer) = scope::active(root) {
        return Ok((operation(&writer, writer.version(), &path)?, false));
    }
    let started = Instant::now();
    let reader = match database(root, DEFAULT_LOCK_WAIT).read() {
        Ok(reader) => reader,
        Err(cw_sqlite::Error::Missing { .. }) => return Ok((T::default(), false)),
        Err(error) => return Err(from_sqlite_error(error, started)),
    };
    Ok((
        operation(&reader, reader.version(), &path)?,
        reader.immutable(),
    ))
}

/// Read `operation` from the database under `root` through `cw-sqlite`'s
/// snapshot reader without creating missing `-wal` or `-shm` sidecars.
///
/// In a read-only directory the kit's ordinary reader can also open a
/// checkpointed copy without sidecars. In writable directories, use the
/// snapshot reader even if the database file itself is read-only.
/// Where `Db::read_snapshot` cannot open
/// the main file read-write or take its exclusive lock, falls back to
/// `Db::read_strict`, which reads live sidecars read-only without creating any
/// file. A missing or empty database reads as `T::default()`.
pub(crate) fn read_snapshot<T: Default>(
    root: &Path,
    wait: Duration,
    operation: impl FnOnce(&Connection, u32, &Path) -> Result<T>,
) -> Result<(T, bool)> {
    let path = root.join(DB_FILE);
    // Inside a store write on this thread, read what it has written so far.
    if let Some(writer) = scope::active(root) {
        return Ok((operation(&writer, writer.version(), &path)?, false));
    }
    let started = Instant::now();
    let db = database(root, wait);
    // On Linux an exclusive lock on a read-only descriptor can fail with
    // SQLITE_IOERR_LOCK. Avoid attempting that lock on a read-only copy
    // instead of treating general I/O errors as permission failures.
    let opened = if read_only_directory(root) {
        db.read()
    } else {
        db.read_snapshot()
    };
    let reader = match opened {
        Ok(reader) => reader,
        Err(cw_sqlite::Error::Missing { .. }) => return Ok((T::default(), false)),
        Err(error) if is_readonly_snapshot_open(&error) => match db.read_strict() {
            Ok(reader) => reader,
            Err(cw_sqlite::Error::Missing { .. }) => return Ok((T::default(), false)),
            Err(strict_error) => return Err(from_sqlite_error(strict_error, started)),
        },
        Err(error) => return Err(from_sqlite_error(error, started)),
    };
    Ok((
        operation(&reader, reader.version(), &path)?,
        reader.immutable(),
    ))
}

// Mirror the kit's effective-access check. An inconclusive probe stays on
// the sidecar-free snapshot path. The kit checks the resolved path itself.
#[cfg(unix)]
fn read_only_directory(root: &Path) -> bool {
    use rustix::fs::{Access, AtFlags, CWD, accessat};
    use rustix::io::Errno;
    matches!(
        accessat(CWD, root, Access::WRITE_OK, AtFlags::EACCESS),
        Err(Errno::ACCESS | Errno::ROFS)
    )
}

#[cfg(not(unix))]
fn read_only_directory(root: &Path) -> bool {
    root.metadata()
        .is_ok_and(|meta| meta.permissions().readonly())
}

/// Whether `Db::read_snapshot` failed because the main file or filesystem is
/// read-only and cannot be opened read-write or exclusively locked.
fn is_readonly_snapshot_open(error: &cw_sqlite::Error) -> bool {
    matches!(
        error,
        cw_sqlite::Error::Sqlite {
            source: rusqlite::Error::SqliteFailure(failure, _),
            ..
        } if matches!(
            failure.code,
            SqlErrorCode::ReadOnly | SqlErrorCode::CannotOpen | SqlErrorCode::PermissionDenied
        )
    )
}

/// A read-write connection opened and migrated through `cw-sqlite`. Inside a
/// store write on this thread ([`scope::Scope`]) it is that write's
/// connection, so the caller joins its transaction.
pub fn open_writer(root: &Path, wait: Duration) -> Result<Rc<SqliteWriter>> {
    if let Some(conn) = scope::active(root) {
        return Ok(conn);
    }
    open_new_writer(root, wait).map(Rc::new)
}

/// [`open_writer`] on a connection of its own.
pub fn open_new_writer(root: &Path, wait: Duration) -> Result<SqliteWriter> {
    let started = Instant::now();
    database(root, wait)
        .open_writer()
        .map_err(|error| from_sqlite_error(error, started))
}

/// Attempt to empty the WAL after a forget committed (`TRUNCATE`).
/// Commit already made the forget visible to new readers; a successful
/// checkpoint physically removes the deleted pages. A reader still holding
/// an older snapshot keeps its frames until the next checkpoint, so a lock
/// timeout is logged, not failed.
pub(crate) fn truncate_wal(writer: &SqliteWriter, path: &Path) -> Result<()> {
    if let Some(root) = path.parent()
        && scope::Scope::truncate_later(root)
    {
        return Ok(());
    }
    let started = Instant::now();
    match writer.checkpoint_truncate() {
        Ok(()) => Ok(()),
        Err(cw_sqlite::Error::Locked { .. }) => {
            tracing::warn!(
                path = %path.display(),
                "a reader kept forgotten messages' old pages in the WAL until the next checkpoint"
            );
            Ok(())
        }
        Err(error) => Err(from_sqlite_error(error, started)),
    }
}

/// [`truncate_wal`] on a new writer connection, after a forget committed
/// in a transaction whose connection is gone: a checkpoint attempt whose
/// `Locked` deferral leaves the committed forget in place.
pub(crate) fn truncate_wal_of(root: &Path, wait: Duration) -> Result<()> {
    if scope::Scope::truncate_later(root) {
        return Ok(());
    }
    let path = root.join(DB_FILE);
    let started = Instant::now();
    match database(root, wait).checkpoint_truncate() {
        Ok(()) | Err(cw_sqlite::Error::Missing { .. }) => Ok(()),
        Err(cw_sqlite::Error::Locked { .. }) => {
            tracing::warn!(
                path = %path.display(),
                "a reader kept forgotten messages' old pages in the WAL until the next checkpoint"
            );
            Ok(())
        }
        Err(error) => Err(from_sqlite_error(error, started)),
    }
}

/// RFC 3339 UTC, as every store time is written.
/// The fraction drops trailing zeros, so sort by `rtrim(at, 'Z')`: with the `Z`,
/// `10:00:00.5Z` sorts before `10:00:00Z`.
pub(crate) fn stamp(at: OffsetDateTime) -> String {
    at.to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .unwrap_or_default()
}

/// A write failure: `SQLITE_BUSY` past the lock wait is [`Error::Locked`].
pub(crate) fn write_error(
    action: &'static str,
    path: &Path,
    started: Instant,
    error: rusqlite::Error,
) -> Error {
    from_sqlite_error(cw_sqlite::Error::sqlite(action, path, error), started)
}

/// A database failure `action` on `path`, as the store reports it: busy or
/// locked is [`Error::Locked`], not-a-database or damaged is
/// [`Error::Corrupt`], anything else a database error.
pub fn db_error(action: &'static str, path: &Path, error: rusqlite::Error) -> Error {
    from_sqlite_error(
        cw_sqlite::Error::sqlite(action, path, error),
        Instant::now(),
    )
}

/// The schema version and store id of the database under `root`, for
/// tests; `None` when there is no database.
#[cfg(any(test, feature = "test-support"))]
pub fn meta(root: &Path) -> Result<Option<(u32, String)>> {
    let path = root.join(DB_FILE);
    let started = Instant::now();
    let reader = match database(root, DEFAULT_LOCK_WAIT).read() {
        Ok(reader) => reader,
        Err(cw_sqlite::Error::Missing { .. }) => return Ok(None),
        Err(error) => return Err(from_sqlite_error(error, started)),
    };
    let version = reader.version();
    let id: Option<String> = reader
        .query_row("SELECT store_id FROM meta WHERE id = 1", [], |row| {
            row.get(0)
        })
        .map(Some)
        .or_else(|error| {
            if matches!(error, rusqlite::Error::QueryReturnedNoRows) {
                Ok(None)
            } else {
                Err(error)
            }
        })
        .map_err(|error| db_error("read", &path, error))?;
    Ok(Some((version, id.unwrap_or_default())))
}

/// Run `sql` against the database under `root` read-write, for tests that
/// check a constraint.
#[cfg(any(test, feature = "test-support"))]
pub fn execute(root: &Path, sql: &str) -> Result<()> {
    let conn = open_writer(root, Duration::from_secs(5))?;
    conn.execute_batch(sql)
        .map_err(|error| db_error("run", &root.join(DB_FILE), error))
}
