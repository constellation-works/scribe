//! The write transaction every store write runs in (2_design.md §15.7,
//! phase 7), in place of the store lock.
//!
//! - **One connection per write.** [`Scope`] holds the writer connection of
//!   the store write in progress on this thread. Every step of that write
//!   ([`super::open_writer`] called again, the session and memory writers,
//!   the message upserts) gets the same connection back, so it joins the
//!   write's transaction instead of waiting on it.
//! - **Nesting.** [`Tx::begin`] takes `BEGIN IMMEDIATE` on a connection with
//!   no transaction, and a `SAVEPOINT` inside one. A step that refuses rolls
//!   back to its savepoint, and only the outermost commit makes anything
//!   durable.
//! - **The version, again.** A writer checks the schema version when it
//!   opens, then waits for the lock. Another build may upgrade the store in
//!   between, so the outermost `BEGIN IMMEDIATE` reads the version once
//!   more and refuses a store that changed ([`lock`]).
//! - **After the commit.** A WAL `TRUNCATE` checkpoint cannot run inside a
//!   transaction, so a forget inside one asks for it here
//!   ([`Scope::truncate_later`]) and the outermost commit runs it.
//!
//! Thread-local, so a second thread (or process) opens its own connection
//! and waits on SQLite's lock for the lock wait, as a second writer did on
//! the store lock.

use cw_sqlite::Writer as SqliteWriter;
use cw_sqlite::rusqlite::{self, Connection};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use super::{db_error, write_error};
use crate::error::{Error, Result};

/// The writer connection of the store write in progress on this thread.
struct Active {
    root: PathBuf,
    conn: Rc<SqliteWriter>,
    truncate: bool,
}

thread_local! {
    /// Writer scopes in opening order. Lazy transactions on different roots
    /// can settle in a different order from the one in which they opened.
    static ACTIVE: RefCell<Vec<Active>> = const { RefCell::new(Vec::new()) };
}

/// Holds `conn` as this thread's write connection for `root` until dropped.
pub(crate) struct Scope {
    /// The unique connection identifying this scope; `None` once left.
    conn: Option<Rc<SqliteWriter>>,
}

impl Scope {
    /// Make `conn` the connection every step of this write under `root`
    /// uses.
    pub(crate) fn enter(root: &Path, conn: Rc<SqliteWriter>) -> Self {
        ACTIVE.with(|active| {
            let mut stack = active.borrow_mut();
            stack.push(Active {
                root: root.to_path_buf(),
                conn: Rc::clone(&conn),
                truncate: false,
            });
        });
        Self { conn: Some(conn) }
    }

    /// Ask the outermost commit under `root` to empty the WAL; `false` when
    /// no write is in progress there, so the caller checkpoints itself.
    pub(crate) fn truncate_later(root: &Path) -> bool {
        ACTIVE.with(|actives| {
            let mut stack = actives.borrow_mut();
            match stack.iter_mut().rev().find(|active| active.root == root) {
                Some(active) => {
                    active.truncate = true;
                    true
                }
                None => false,
            }
        })
    }

    /// Remove only this scope, even when another scope opened after it.
    fn remove(conn: &Rc<SqliteWriter>) -> Option<Active> {
        ACTIVE.with(|active| {
            let mut stack = active.borrow_mut();
            let at = stack
                .iter()
                .position(|entry| Rc::ptr_eq(&entry.conn, conn))?;
            Some(stack.remove(at))
        })
    }

    /// Leave the scope; `true` when a step asked for a WAL truncate.
    pub(crate) fn leave(mut self) -> bool {
        self.conn
            .take()
            .and_then(|conn| Self::remove(&conn))
            .is_some_and(|active| active.truncate)
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            Self::remove(&conn);
        }
    }
}

/// A transaction on a writer connection: `BEGIN IMMEDIATE` when none is
/// open, a savepoint inside one. Dropped without [`Tx::commit`], it rolls
/// back (to its savepoint).
pub(crate) struct Tx<'c> {
    conn: &'c Connection,
    nested: bool,
    done: bool,
    path: PathBuf,
    started: Instant,
    action: &'static str,
}

impl<'c> Tx<'c> {
    /// Begin. `action` names the write in a [`crate::Error::Locked`] or
    /// database error; `path` is the database.
    ///
    /// # Errors
    ///
    /// The errors of [`lock`] when this is the outermost transaction.
    pub(crate) fn begin(conn: &'c SqliteWriter, path: &Path, action: &'static str) -> Result<Self> {
        let started = Instant::now();
        let nested = !conn.is_autocommit();
        if nested {
            conn.execute_batch("SAVEPOINT scribe_step")
                .map_err(|error| write_error(action, path, started, error))?;
        } else {
            lock(conn, path, action, started)?;
        }
        Ok(Self {
            conn,
            nested,
            done: false,
            path: path.to_path_buf(),
            started,
            action,
        })
    }

    /// When it began, for a [`crate::Error::Locked`] wait.
    pub(crate) fn started(&self) -> Instant {
        self.started
    }

    /// A rusqlite error of this transaction as the store's error.
    pub(crate) fn fail(&self, error: rusqlite::Error) -> crate::Error {
        write_error(self.action, &self.path, self.started, error)
    }

    /// Commit, or release the savepoint into the outer transaction.
    pub(crate) fn commit(mut self) -> Result<()> {
        let sql = if self.nested {
            "RELEASE scribe_step"
        } else {
            "COMMIT"
        };
        self.done = true;
        self.conn.execute_batch(sql).map_err(|error| {
            // A failed COMMIT leaves the transaction open: roll it back so
            // the connection can be used again.
            if !self.nested {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
            write_error(self.action, &self.path, self.started, error)
        })
    }
}

impl std::ops::Deref for Tx<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Tx<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let sql = if self.nested {
            "ROLLBACK TO scribe_step; RELEASE scribe_step"
        } else {
            "ROLLBACK"
        };
        if let Err(source) = self.conn.execute_batch(sql) {
            let error = db_error("roll back", &self.path, source);
            tracing::warn!(%error, "a scribe.db rollback failed");
        }
    }
}

/// The connection of the write in progress under `root` on this thread.
pub(crate) fn active(root: &Path) -> Option<Rc<SqliteWriter>> {
    ACTIVE.with(|actives| {
        actives
            .borrow()
            .iter()
            .rev()
            .find(|active| active.root == root)
            .map(|active| Rc::clone(&active.conn))
    })
}

/// Begin the outermost transaction of a store write: `BEGIN IMMEDIATE`,
/// waiting up to the lock wait for another writer.
///
/// # Errors
///
/// The errors of [`lock`].
pub(crate) fn begin_outer(conn: &SqliteWriter, path: &Path) -> Result<()> {
    lock(conn, path, "write to", Instant::now())
}

/// Take the write lock on `conn` and refuse a store whose schema version is
/// no longer the one `conn` opened at. Its statements are written for that
/// version, and nobody can change the version while the lock is held.
///
/// # Errors
///
/// [`Error::Locked`] past the lock wait. [`Error::NewerFormat`], the refusal
/// of a newer store at open, when another build upgraded the store while
/// this write waited. A database error when the version went down: the next
/// open migrates the store again.
fn lock(conn: &SqliteWriter, path: &Path, action: &'static str, started: Instant) -> Result<()> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|error| write_error(action, path, started, error))?;
    let opened = conn.version();
    let unchanged = conn
        .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
        .map_err(|error| write_error(action, path, started, error))
        .and_then(|found| match found.cmp(&opened) {
            std::cmp::Ordering::Equal => Ok(()),
            std::cmp::Ordering::Greater => Err(Error::NewerFormat {
                path: path.to_path_buf(),
                found,
                supported: opened,
            }),
            std::cmp::Ordering::Less => Err(Error::Database {
                action,
                path: path.to_path_buf(),
                source: format!(
                    "its schema version went from {opened} to {found} while this write waited \
                     for the lock; run the command again"
                )
                .into(),
            }),
        });
    if unchanged.is_err() {
        rollback_outer(conn);
    }
    unchanged
}

/// Commit the outermost transaction; a failed commit is rolled back, so the
/// connection is never left inside one.
pub(crate) fn commit_outer(conn: &Connection, path: &Path) -> Result<()> {
    conn.execute_batch("COMMIT").map_err(|error| {
        rollback_outer(conn);
        write_error("commit to", path, Instant::now(), error)
    })
}

/// Roll the outermost transaction back. A failure is logged: dropping the
/// connection rolls back anyway.
pub(crate) fn rollback_outer(conn: &Connection) {
    if let Err(error) = conn.execute_batch("ROLLBACK") {
        tracing::debug!(%error, "a scribe.db rollback found no transaction");
    }
}
