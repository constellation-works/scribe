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
//!   tables in its own transaction ([`import::import_at_write`]), checking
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
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use time::OffsetDateTime;

use super::Store;
use crate::driver::file;
use crate::driver::sqlite::{self, DB_FILE, WriteConn, scope};
use crate::error::{Error, Result};
use crate::legacy::forget;
use crate::legacy::import::{self, ImportCheck, ImportFacts, Imported, Move};
use crate::legacy::refuse;
use crate::repository::{
    Entries, Groups, InitTargets, Later, Marks, Memory, Messages, Pickups, Proposals, ReadWrite,
    Sessions, Tags, WriteContext, stamp,
};
use crate::{Entry, Proposal, SessionErasure, SessionId};

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests: fail the next write after its transaction commits and before
    /// the imported archives are removed, as an interruption there would.
    pub static CRASH_BEFORE_REMOVAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What a write leaves to do once it commits.
#[derive(Debug, Default)]
struct After {
    /// Apply the memory journals left open.
    journals: bool,
    /// Archive directories (and leftover files) whose records are now in
    /// the archive tables, to remove.
    archive_removals: Vec<PathBuf>,
    /// Rewrite the format stamps.
    stamp: bool,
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
    conn: Rc<WriteConn>,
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
    /// Run test setup on the connection of the write under way, beginning
    /// it if needed.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_conn<T>(
        &self,
        operation: impl FnOnce(&sqlite::Conn, &Path) -> Result<T>,
    ) -> Result<T> {
        self.write_step(|| {
            let conn = self.begin()?;
            operation(&conn, &self.root.join(DB_FILE))
        })
    }

    /// Run `operation` as one store write with a [`Tx`] for its reads and writes:
    /// the store's lock and `BEGIN IMMEDIATE` are taken before `operation`
    /// runs, inside the command's transaction when there is one
    /// ([`Store::transaction`]), and `operation`'s writes commit when it
    /// returns `Ok`; an `Err` rolls back everything `operation` wrote. No
    /// model call may run inside.
    ///
    /// # Errors
    ///
    /// `operation`'s error, and [`Store::transaction`]'s.
    pub fn write<T, E: From<Error>>(
        &self,
        operation: impl FnOnce(&Tx<'_>) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.step(|| self.in_tx(operation))
    }

    /// [`Store::write`] that keeps its committed result when the cleanup after
    /// the commit fails, and returns that cleanup's outcome beside it: the
    /// store's write-with-cleanup step. Run it outside a pending write, so
    /// the commit is its own.
    ///
    /// # Errors
    ///
    /// `operation`'s error, and [`Store::transaction`]'s.
    pub fn write_with_cleanup<T>(
        &self,
        operation: impl FnOnce(&Tx<'_>) -> Result<T>,
    ) -> Result<(T, Result<()>)> {
        self.write_step_with_cleanup(|| self.in_tx(operation))
    }

    /// The connection and after-commit port of the write under way.
    pub(crate) fn write_context<'s>(
        &'s self,
        conn: &'s WriteConn,
        path: &'s Path,
    ) -> WriteContext<'s> {
        WriteContext::new(self.read().context(), conn, path, request_after_commit)
    }

    /// Whether `store migrate` has anything to move or recover, without
    /// opening a writer or making an audit record.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn migration_pending(&self) -> Result<bool> {
        import::migration_pending(&self.root, self.read().context())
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
            let legacy_now = self.write(|tx| tx.memory().archive_legacy_now(now, known_names))?;
            let mut moved = self.moved_now().unwrap_or_default();
            moved.legacy_now = legacy_now;
            Ok::<_, Error>(moved)
        })
    }

    /// Run `operation` as one transaction on `scribe.db`: every store write
    /// inside it joins one `BEGIN IMMEDIATE`, begun at the first of them,
    /// and commits when `operation` returns `Ok`; an `Err` rolls every
    /// write back. A call inside another transaction joins it.
    ///
    /// No model call may run inside: the transaction holds the database's
    /// write lock until `operation` returns.
    ///
    /// # Errors
    ///
    /// `operation`'s error; [`Error::Locked`] when the commit waited past the lock
    /// wait; store failures from the commit or the work after it.
    pub fn transaction<T, E: From<Error>>(
        &self,
        operation: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.transaction_as(Move::AtWrite, None, OffsetDateTime::now_utc(), operation)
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
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, Result<()>), E> {
        self.transaction_with_cleanup(Move::AtWrite, None, OffsetDateTime::now_utc(), operation)
    }

    /// Whether a write transaction is pending on this thread for this
    /// store (begun or not): the transaction state [`Store::write`] keeps.
    #[must_use]
    pub fn in_write(&self) -> bool {
        with_pending(&self.root, |pending| pending.is_some())
    }

    /// Whether the current write has recovery effects to commit or finish.
    #[must_use]
    pub fn pending_recovery(&self) -> bool {
        with_pending(&self.root, |other_pending| {
            other_pending.is_some_and(|pending| {
                pending.after.journals
                    || !pending.after.archive_removals.is_empty()
                    || pending
                        .moved
                        .as_ref()
                        .is_some_and(|imported| imported.archives > 0 || imported.archived > 0)
            })
        })
    }

    /// Run `f` with a [`Tx`] on the connection of the write under way, which
    /// the caller's step has begun.
    fn in_tx<T, E: From<Error>>(
        &self,
        operation: impl FnOnce(&Tx<'_>) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let conn = sqlite::open_writer(&self.root, self.lock_wait)?;
        let path = self.root.join(DB_FILE);
        let write = self.write_context(&conn, &path);
        operation(&Tx { write })
    }

    /// [`Store::transaction`] making `mode`'s move, dated `now`; `check`
    /// is `store migrate`'s.
    fn transaction_as<T, E: From<Error>>(
        &self,
        mode: Move,
        check: Option<ImportCheck>,
        now: OffsetDateTime,
        operation: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let (value, cleanup) = self.transaction_with_cleanup(mode, check, now, operation)?;
        cleanup?;
        Ok(value)
    }

    /// Run `f` as one store write: inside the command's transaction when
    /// there is one, else in a transaction of its own. A refusal rolls back
    /// everything `f` wrote.
    fn write_step<T>(&self, operation: impl FnOnce() -> Result<T>) -> Result<T> {
        self.step(operation)
    }

    /// [`Store::write_step`] for any error a store error converts into: the
    /// same lock, transaction and savepoint ([`Store::write`] runs on it).
    fn step<T, E: From<Error>>(
        &self,
        operation: impl FnOnce() -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.transaction(|| {
            let conn = self.begin()?;
            let step = scope::Tx::begin(&conn, &self.root.join(DB_FILE), "write to")?;
            let out = operation()?;
            step.commit()?;
            Ok(out)
        })
    }

    /// Run a write and retain its committed result even if cleanup fails.
    /// The caller must run outside a pending write to observe the commit.
    fn write_step_with_cleanup<T>(
        &self,
        operation: impl FnOnce() -> Result<T>,
    ) -> Result<(T, Result<()>)> {
        self.transaction_with_cleanup(Move::AtWrite, None, OffsetDateTime::now_utc(), || {
            self.write_step(operation)
        })
    }

    /// The connection of the transaction under way, if it began.
    fn open_conn(&self) -> Option<Rc<WriteConn>> {
        with_pending(&self.root, |other_pending| {
            other_pending
                .and_then(|pending| pending.open.as_ref().map(|open| Rc::clone(&open.conn)))
        })
    }

    /// What the pending write's move did, once it began.
    fn moved_now(&self) -> Option<crate::Imported> {
        with_pending(&self.root, |other_pending| {
            other_pending.and_then(|pending| pending.moved.clone())
        })
    }

    /// Return the transaction result and any post-commit error separately.
    /// Nested calls leave cleanup to the outer transaction.
    fn transaction_with_cleanup<T, E: From<Error>>(
        &self,
        mode: Move,
        check: Option<ImportCheck>,
        now: OffsetDateTime,
        operation: impl FnOnce() -> Result<T, E>,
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
            return operation().map(|value| (value, Ok(())));
        }
        let depth = PENDING.with(|pending| {
            let mut stack = pending.borrow_mut();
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
        let out = operation();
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
            Err(item) => {
                scope::rollback_outer(&open.conn);
                drop(open.scope);
                Err(item)
            }
        }
    }

    /// Begin the pending transaction at its first write, moving any record
    /// kind still in files in first; or the one already begun.
    fn begin(&self) -> Result<Rc<WriteConn>> {
        if let Some(conn) = self.open_conn() {
            return Ok(conn);
        }
        // Refuse before opening a writer, which creates or upgrades the database.
        // The import checks again in the transaction for changes since this read.
        refuse::refuse_before_write(&self.root, self.lock_wait)?;
        file::prepare_dir(&self.root)?;
        let path = self.root.join(DB_FILE);
        let conn = Rc::new(sqlite::open_new_writer(&self.root, self.lock_wait)?);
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
        self.read().context().check_stamp()?;
        let write = self.write_context(&conn, &path);
        let moved = import::import_at_write(&self.root, write, mode, check, now)?;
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
            sqlite::truncate_wal_of(&self.root, self.lock_wait)?;
        }
        #[cfg(any(test, feature = "test-support"))]
        if !after.archive_removals.is_empty()
            && CRASH_BEFORE_REMOVAL.with(|crash_before_removal| crash_before_removal.replace(false))
        {
            return Err(Error::io(
                "remove",
                self.root.join(DB_FILE),
                std::io::Error::other("a crash injected by a test before the archives are removed"),
            ));
        }
        for path in &after.archive_removals {
            import::remove_archive(&self.root, path)?;
        }
        if after.stamp || !after.archive_removals.is_empty() {
            stamp::stamp_format(&self.root, request_after_commit)?;
        }
        if after.journals {
            crate::repository::memory::crash_after_commit(&self.root)?;
            self.write(|tx| tx.memory().replay_open())?;
        }
        Ok(())
    }
}

/// The reads and writes of one store transaction ([`Store::write`]). Its
/// reads see the transaction's own pending writes.
#[derive(Clone, Copy, Debug)]
pub struct Tx<'s> {
    write: WriteContext<'s>,
}

impl<'s> Tx<'s> {
    /// The context of the transaction under way.
    pub(crate) fn context(&self) -> WriteContext<'s> {
        self.write
    }

    /// Session groups and their seats.
    #[must_use]
    pub fn groups(&self) -> Groups<'s, ReadWrite> {
        self.write.groups()
    }

    /// Entries: notes, findings, handoffs, decisions and open items.
    #[must_use]
    pub fn entries(&self) -> Entries<'s, ReadWrite> {
        Entries::new(self.write)
    }

    /// Session records, numbers, and on/off state.
    #[must_use]
    pub fn sessions(&self) -> Sessions<'s, ReadWrite> {
        self.write.sessions()
    }

    /// Derived anchors and their replacement generations.
    #[must_use]
    pub fn catalog(&self) -> crate::repository::Catalog<'s, ReadWrite> {
        crate::repository::Catalog::new(self.write)
    }

    /// Stored session messages.
    #[must_use]
    pub fn messages(&self) -> Messages<'s, ReadWrite> {
        Messages::new(self.write)
    }

    /// The descriptive memory.
    #[must_use]
    pub fn memory(&self) -> Memory<'s, ReadWrite> {
        self.write.memory()
    }

    /// Proposals and claims.
    #[must_use]
    pub fn proposals(&self) -> Proposals<'s, ReadWrite> {
        Proposals::new(self.write)
    }

    /// The config and the store tags.
    #[must_use]
    pub fn tags(&self) -> Tags<'s, ReadWrite> {
        Tags::new(self.write)
    }

    /// `#scribe` marker outcomes.
    #[must_use]
    pub fn marks(&self) -> Marks<'s, ReadWrite> {
        Marks::new(self.write)
    }

    /// Consumer pickups of action entries.
    #[must_use]
    pub fn pickups(&self) -> Pickups<'s, ReadWrite> {
        Pickups::new(self.write)
    }

    /// The projects `scribe init` set up through this root.
    #[must_use]
    pub fn init_targets(&self) -> InitTargets<'s, ReadWrite> {
        InitTargets::new(self.write)
    }
}

impl Tx<'_> {
    /// Erase the stored messages that `entry` cites, then scrub the archive
    /// rows in the same write. `proposals` are the claims before the forget.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn erase_entry_residue(&self, entry: &Entry, proposals: &[Proposal]) -> Result<()> {
        self.messages().forget_cited_messages(entry, proposals)?;
        self.context()
            .step("write to", |conn, path| {
                forget::scrub_entry(conn, path, entry, proposals)
            })
            .map(drop)
    }

    /// Register the session if needed, then erase its archives, live rows,
    /// documents and memory within one write step.
    ///
    /// # Errors
    ///
    /// [`Error::SessionNotFound`] when it has no row, the document erasure's
    /// error, and the store's write errors.
    pub fn erase_session(
        &self,
        id: &SessionId,
        number: Option<NonZeroU64>,
        now: OffsetDateTime,
        documents: impl FnOnce() -> Result<bool>,
    ) -> Result<SessionErasure> {
        let write = self.context();
        let sessions = self.sessions();
        write.step("write to", |conn, path| {
            if number.is_none() {
                sessions.register_for_forget(conn, id)?;
            }
            let (files, archive_changed) = forget::scrub_session(conn, path, id, number)?;
            let mut erased = sessions.erase_rows(conn, id, now)?;
            erased.changed |= documents()?;
            erased.changed |= self.memory().erase_session(id, now)?;
            erased.changed |= archive_changed;
            erased.files = files;
            if erased.changed || files > 0 {
                write.truncate_wal()?;
            }
            Ok(erased)
        })
    }
}

/// Record work on the current write, or return false so the caller runs it now.
pub(crate) fn request_after_commit(root: &Path, work: Later) -> bool {
    with_pending(root, |pending| match pending {
        Some(pending) if pending.open.is_some() => {
            match work {
                Later::Journals => pending.after.journals = true,
                Later::Stamp => pending.after.stamp = true,
                Later::RemoveArchive(path) => pending.after.archive_removals.push(path),
            }
            true
        }
        _ => false,
    })
}

/// Pop this write's pending entry (and any left above it).
fn pop_pending(depth: usize) -> Vec<Pending> {
    PENDING.with(|pending| {
        let mut stack = pending.borrow_mut();
        let at = depth.min(stack.len());
        stack.split_off(at)
    })
}

/// Run `f` on the innermost pending write of `root` on this thread.
fn with_pending<R>(root: &Path, operation: impl FnOnce(Option<&mut Pending>) -> R) -> R {
    PENDING.with(|pendings| {
        operation(
            pendings
                .borrow_mut()
                .iter_mut()
                .rev()
                .find(|pending| pending.root == root),
        )
    })
}
