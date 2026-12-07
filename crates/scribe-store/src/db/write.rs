//! Store writes as `scribe.db` transactions (docs/design/0-scribe/2_design.md
//! §15.7, phase 7), which replace the store lock and the whole-file
//! rewrite of every document.
//!
//! - **One transaction per write.** [`Store::write`] runs its step inside
//!   one `BEGIN IMMEDIATE` transaction with `cw-sqlite`'s clock-bounded
//!   lock wait; a timeout is [`Error::Locked`], as the lock's was. Its
//!   reads see what it has written so far, and a step that refuses rolls
//!   back to its savepoint, so a refused write changes nothing.
//! - **One transaction per command.** [`Store::transaction`] lets the CLI
//!   group writes and their audit admission before commit. Calls to a model
//!   must take place outside the transaction.
//! - **The archive import.** The first write imports the file store's
//!   `pre-sqlite-<date>/` and `pre-issue-<date>/` archives into the archive
//!   tables in its own transaction ([`Store::import_at_write`]), checking
//!   the row count of each kind. A write that refuses rolls the import back
//!   with it. Each JSON document a format-26 build reads is kept as an
//!   empty stamp at the current format, so that build refuses the store
//!   instead of writing files beside the database (STD-03 R10).
//! - **After the commit.** File work that must follow the commit runs
//!   there: the imported archive directories removed, the stamps written,
//!   the memory journal's files (§15.6), and
//!   the WAL emptied after a forget. A crash before it leaves work the next
//!   write finds and finishes: an archive already imported is only
//!   removed.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use time::OffsetDateTime;

use crate::Store;
use crate::db;
use crate::driver::sqlite::{Conn as Connection, DB_FILE, scope};
use crate::error::{Error, Result};
use crate::session::{ControlState, SessionId};

/// What `scribe store migrate`, or a write's own import, did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// Session records imported (always 0 since phase 8: only archives are
    /// imported).
    pub sessions: usize,
    /// Switches imported (always 0 since phase 8).
    pub switches: usize,
    /// Codex cursors imported (always 0 since phase 8).
    pub cursors: usize,
    /// Rebuild checkpoints imported (always 0 since phase 8).
    pub checkpoints: usize,
    /// Entries imported (always 0 since phase 8).
    pub entries: usize,
    /// Claims imported (always 0 since phase 8).
    pub claims: usize,
    /// Store tags imported (always 0 since phase 8).
    pub tags: usize,
    /// Annotation marks imported (always 0 since phase 8).
    pub marks: usize,
    /// Pickups imported (always 0 since phase 8).
    pub pickups: usize,
    /// Retired migration count (zero).
    pub audit_lines: usize,
    /// Audit lines that did not parse (always 0 since phase 8).
    pub audit_torn: usize,
    /// Where files went (always `None` since phase 8: archives are
    /// imported, then removed).
    pub moved_to: Option<String>,
    /// `pre-sqlite-*` and `pre-issue-*` directories imported into the
    /// archive tables.
    pub archives: usize,
    /// Archived records imported.
    pub archived: usize,
    /// Unverified `now` items moved to memory history.
    pub legacy_now: usize,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests: fail the next write after its transaction commits and before
    /// the imported archives are removed, as an interruption there would.
    pub static CRASH_BEFORE_REMOVAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What a write leaves to do once it commits.
#[derive(Debug, Default)]
pub(crate) struct After {
    /// Apply the memory journals left open.
    pub(crate) journals: bool,
    /// Archive directories (and leftover files) whose records are now in
    /// the archive tables, to remove.
    pub(crate) archive_removals: Vec<PathBuf>,
    /// Rewrite the format stamps.
    pub(crate) stamp: bool,
}

/// Which move a write makes: its own, or `store migrate`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    /// At a write: never refused, so hooks keep working; a rebuild
    /// checkpoint becomes a row.
    AtWrite,
    /// `store migrate`: refused while a session is on, while a rebuild
    /// checkpoint file waits, or when there is no archive to import.
    ByHand,
}

/// The check `store migrate` runs before its import, inside its write
/// ([`Store::import_file_store`]).
pub(crate) type ImportCheck = Box<dyn FnOnce(&ImportFacts<'_>) -> Result<()>>;

/// What `store migrate`'s check reads, inside its write and before
/// anything is imported. Each read is made when asked for.
pub struct ImportFacts<'a> {
    pub(crate) store: &'a Store,
    pub(crate) conn: &'a Connection,
    pub(crate) leftovers: &'a [String],
}

impl ImportFacts<'_> {
    /// Whether any file-store material is left: items only a file store holds,
    /// or a `pre-sqlite-*`/`pre-issue-*` archive not yet in the tables.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn archives_pending(&self) -> Result<bool> {
        Ok(!self.leftovers.is_empty()
            || archives_pending(
                self.conn,
                &self.store.root.join(DB_FILE),
                &self.store.archive_dirs()?,
            )?)
    }

    /// Whether unverified `now` items or open memory journals remain.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn legacy_now_pending(&self) -> Result<bool> {
        self.store.legacy_now_pending()
    }

    /// The sessions' switches.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn control(&self) -> Result<ControlState> {
        self.store.control()
    }

    /// Every rebuild checkpoint file of a file store, by session.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn checkpoint_files(&self) -> Result<Vec<(SessionId, PathBuf)>> {
        self.store.checkpoint_files()
    }
}

/// The write transaction of this thread, until its command ends.
struct Pending {
    root: PathBuf,
    mode: Move,
    /// `store migrate`'s check, until its move runs it.
    check: Option<ImportCheck>,
    /// When the write began: it dates the archive import.
    now: OffsetDateTime,
    open: Option<Open>,
    after: After,
    moved: Option<crate::Imported>,
}

/// The transaction, once the first write began it.
struct Open {
    conn: Rc<cw_sqlite::Writer>,
    scope: scope::Scope,
}

thread_local! {
    /// Every pending write on this thread, outermost first. A write on
    /// another store nested inside one leaves the outer entry in place, so
    /// the outer write's reads still see its pending rows.
    static PENDING: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
}

/// Removes this write's pending entry and rolls back an unfinished
/// transaction, also on a panic.
struct Restore {
    depth: Option<usize>,
}

impl Drop for Restore {
    fn drop(&mut self) {
        let Some(depth) = self.depth.take() else {
            return;
        };
        for pending in pop_pending(depth).into_iter().rev() {
            if let Some(open) = pending.open {
                scope::rollback_outer(&open.conn);
                drop(open.scope);
            }
        }
    }
}

impl Store {
    /// Run `f` on the connection of the write under way, beginning it if
    /// needed: the document writers' way in.
    pub(crate) fn with_conn<T>(
        &self,
        f: impl FnOnce(&Connection, &Path) -> Result<T>,
    ) -> Result<T> {
        self.write_step(|| {
            let conn = self.begin()?;
            f(&conn, &self.root.join(DB_FILE))
        })
    }

    /// Run `f` as one transaction on `scribe.db`: every store write inside
    /// it joins one `BEGIN IMMEDIATE`, begun at the first of them, and
    /// commits when `f` returns `Ok`; an `Err` rolls every write back.
    /// A call inside another transaction joins it.
    ///
    /// No model call may run inside: the transaction holds the database's
    /// write lock until `f` returns.
    ///
    /// # Errors
    ///
    /// `f`'s error; [`Error::Locked`] when the commit waited past the lock
    /// wait; store failures from the commit or the work after it.
    pub fn transaction<T, E: From<Error>>(
        &self,
        f: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.transaction_as(Move::AtWrite, None, OffsetDateTime::now_utc(), f)
    }

    /// Run the command in a transaction and return any failure of post-commit
    /// file cleanup separately. A stepwise caller can record the committed
    /// effects before propagating that failure.
    ///
    /// # Errors
    ///
    /// The outer result reports a command or commit error. The inner result
    /// reports cleanup of files after a successful commit.
    pub fn transaction_and_cleanup<T, E: From<Error>>(
        &self,
        f: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, Result<()>), E> {
        self.transaction_with_cleanup(Move::AtWrite, None, OffsetDateTime::now_utc(), f)
    }

    /// Whether `store migrate` has anything to move or recover, without
    /// opening a writer or making an audit record.
    ///
    /// # Errors
    ///
    /// Store read errors.
    pub fn migration_pending(&self) -> Result<bool> {
        if self.legacy_now_pending()? || !self.file_store_items()?.is_empty() {
            return Ok(true);
        }
        let archives = self.archive_dirs()?;
        if archives.is_empty() {
            return Ok(false);
        }
        let (pending, _) = db::memory::read(&self.root, |conn, version, path| {
            if version < 20 {
                return Ok(None);
            }
            archives_pending(conn, path, &archives).map(Some)
        })?;
        Ok(pending.unwrap_or(true))
    }

    /// `scribe store migrate`'s write: import the file store's archives and
    /// move unverified `now` items to history in one transaction, then remove
    /// their files. `check` runs inside it first, under
    /// its lock and before anything is imported, and its refusal leaves the
    /// store as it was.
    ///
    /// # Errors
    ///
    /// `check`'s refusal; `store_corrupt` for a file store whose records
    /// never moved; store failures.
    pub fn import_file_store(
        &self,
        now: OffsetDateTime,
        known_names: impl FnOnce() -> Result<Vec<String>>,
        check: impl FnOnce(&ImportFacts<'_>) -> Result<()> + 'static,
    ) -> Result<Imported> {
        self.transaction_as(Move::ByHand, Some(Box::new(check)), now, || {
            let legacy_now = self.write_step(|| {
                let conn = db::open_writer(&self.root, self.lock_wait)?;
                self.archive_legacy_now(&mut db::Writer::new(&conn, &self.root), now, known_names)
            })?;
            let mut moved = self.moved_now().unwrap_or_default();
            moved.legacy_now = legacy_now;
            Ok::<_, Error>(moved)
        })
    }

    /// [`Store::transaction`] making `mode`'s move, dated `now`; `check`
    /// is `store migrate`'s.
    pub(crate) fn transaction_as<T, E: From<Error>>(
        &self,
        mode: Move,
        check: Option<ImportCheck>,
        now: OffsetDateTime,
        f: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let (value, cleanup) = self.transaction_with_cleanup(mode, check, now, f)?;
        cleanup?;
        Ok(value)
    }

    /// Run `f` as one store write: inside the command's transaction when
    /// there is one, else in a transaction of its own. A refusal rolls back
    /// everything `f` wrote.
    pub(crate) fn write_step<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.step(f)
    }

    /// [`Store::write_step`] for any error a store error converts into: the
    /// same lock, transaction and savepoint ([`Store::write`] runs on it).
    pub(crate) fn step<T, E: From<Error>>(
        &self,
        f: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.transaction(|| {
            let conn = self.begin()?;
            let step = scope::Tx::begin(&conn, &self.root.join(DB_FILE), "write to")?;
            let out = f()?;
            step.commit()?;
            Ok(out)
        })
    }

    /// Run a write and retain its committed result even if cleanup fails.
    /// The caller must run outside a pending write to observe the commit.
    pub(crate) fn write_step_with_cleanup<T>(
        &self,
        f: impl FnOnce() -> Result<T>,
    ) -> Result<(T, Result<()>)> {
        self.transaction_with_cleanup(Move::AtWrite, None, OffsetDateTime::now_utc(), || {
            self.write_step(f)
        })
    }

    /// Whether a write transaction is pending on this thread for this
    /// store (begun or not): the transaction state [`Store::write`] keeps.
    #[must_use]
    pub fn in_write(&self) -> bool {
        with_pending(&self.root, |p| p.is_some())
    }

    /// Whether the current write has recovery effects to commit or finish.
    #[must_use]
    pub fn pending_recovery(&self) -> bool {
        with_pending(&self.root, |p| {
            p.is_some_and(|p| {
                p.after.journals
                    || !p.after.archive_removals.is_empty()
                    || p.moved
                        .as_ref()
                        .is_some_and(|m| m.archives > 0 || m.archived > 0)
            })
        })
    }

    /// The connection of the transaction under way, if it began.
    pub(crate) fn open_conn(&self) -> Option<Rc<cw_sqlite::Writer>> {
        with_pending(&self.root, |p| {
            p.and_then(|p| p.open.as_ref().map(|o| Rc::clone(&o.conn)))
        })
    }

    /// Note work for after the commit of the pending write; `false` when
    /// there is none, so the caller does it now.
    pub(crate) fn after(&self, f: impl FnOnce(&mut After)) -> bool {
        with_pending(&self.root, |pending| match pending {
            Some(pending) if pending.open.is_some() => {
                f(&mut pending.after);
                true
            }
            _ => false,
        })
    }

    /// What the pending write's move did, once it began.
    pub(crate) fn moved_now(&self) -> Option<crate::Imported> {
        with_pending(&self.root, |p| p.and_then(|p| p.moved.clone()))
    }

    /// Return the transaction result and any post-commit error separately.
    /// Nested calls leave cleanup to the outer transaction.
    fn transaction_with_cleanup<T, E: From<Error>>(
        &self,
        mode: Move,
        check: Option<ImportCheck>,
        now: OffsetDateTime,
        f: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, Result<()>), E> {
        if self.in_write() {
            if mode == Move::ByHand {
                let adopted = with_pending(&self.root, |pending| {
                    let Some(pending) = pending else {
                        return false;
                    };
                    if pending.open.is_some() {
                        return false;
                    }
                    pending.mode = Move::ByHand;
                    pending.check = check;
                    pending.now = now;
                    true
                });
                if !adopted {
                    // `store migrate`'s refusals run at its own move; inside
                    // another write that move has already been made.
                    return Err(Error::corrupt(
                        self.root.join(DB_FILE),
                        "store migrate runs as a transaction of its own, not inside another write",
                    )
                    .into());
                }
            }
            return f().map(|value| (value, Ok(())));
        }
        let depth = PENDING.with(|p| {
            let mut stack = p.borrow_mut();
            let depth = stack.len();
            stack.push(Pending {
                root: self.root.clone(),
                mode,
                check,
                now,
                open: None,
                after: After::default(),
                moved: None,
            });
            depth
        });
        let mut restore = Restore { depth: Some(depth) };
        let out = f();
        restore.depth = None;
        let Some(pending) = pop_pending(depth).into_iter().next() else {
            return out.map(|value| (value, Ok(())));
        };
        let Some(open) = pending.open else {
            return out.map(|value| (value, Ok(())));
        };
        let path = self.root.join(DB_FILE);
        match out {
            Ok(value) => {
                let committed = scope::commit_outer(&open.conn, &path);
                let truncate = open.scope.leave();
                drop(open.conn);
                committed?;
                Ok((
                    value,
                    self.after_commit(pending.after, pending.now, truncate),
                ))
            }
            Err(e) => {
                scope::rollback_outer(&open.conn);
                drop(open.scope);
                Err(e)
            }
        }
    }

    /// Begin the pending transaction at its first write, moving any record
    /// kind still in files in first; or the one already begun.
    fn begin(&self) -> Result<Rc<cw_sqlite::Writer>> {
        if let Some(conn) = self.open_conn() {
            return Ok(conn);
        }
        self.prepare_dir(&self.root)?;
        let path = self.root.join(DB_FILE);
        let conn = Rc::new(db::open_new_writer(&self.root, self.lock_wait)?);
        scope::begin_outer(&conn, &path)?;
        let scope = scope::Scope::enter(&self.root, Rc::clone(&conn));
        let begun = with_pending(&self.root, |pending| {
            let pending = pending?;
            pending.open = Some(Open {
                conn: Rc::clone(&conn),
                scope,
            });
            Some((pending.mode, pending.check.take(), pending.now))
        });
        let Some((mode, check, now)) = begun else {
            // Not reachable: `write` always runs inside `transaction`.
            scope::rollback_outer(&conn);
            return Err(Error::corrupt(
                path,
                "a store write began outside its transaction",
            ));
        };
        self.check_stamp()?;
        let moved = self.import_at_write(mode, check, now)?;
        with_pending(&self.root, |pending| {
            if let Some(pending) = pending {
                pending.moved = Some(moved);
            }
        });
        Ok(conn)
    }

    /// The file work a commit leaves: the WAL emptied after a forget, the
    /// imported archives removed, the stamps written, journals
    /// removed and open memory journals applied.
    fn after_commit(&self, after: After, _now: OffsetDateTime, truncate: bool) -> Result<()> {
        if truncate {
            db::truncate_wal_of(&self.root, self.lock_wait)?;
        }
        #[cfg(any(test, feature = "test-support"))]
        if !after.archive_removals.is_empty() && CRASH_BEFORE_REMOVAL.with(|c| c.replace(false)) {
            return Err(Error::io(
                "remove",
                self.root.join(DB_FILE),
                std::io::Error::other("a crash injected by a test before the archives are removed"),
            ));
        }
        for path in &after.archive_removals {
            self.remove_archive(path)?;
        }
        if after.stamp || !after.archive_removals.is_empty() {
            self.stamp_format()?;
        }
        if after.journals {
            self.apply_open_journals()?;
        }
        Ok(())
    }
}

fn archives_pending(conn: &Connection, path: &Path, names: &[String]) -> Result<bool> {
    for name in names {
        if !db::archive::imported(conn, path, name)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Pop this write's pending entry (and any left above it).
fn pop_pending(depth: usize) -> Vec<Pending> {
    PENDING.with(|p| {
        let mut stack = p.borrow_mut();
        let at = depth.min(stack.len());
        stack.split_off(at)
    })
}

/// Run `f` on the innermost pending write of `root` on this thread.
fn with_pending<R>(root: &Path, f: impl FnOnce(Option<&mut Pending>) -> R) -> R {
    PENDING.with(|p| f(p.borrow_mut().iter_mut().rev().find(|p| p.root == root)))
}
