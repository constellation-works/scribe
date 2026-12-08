//! The store's access surface (ORB-27707 step 2): [`Store::read`] gives a
//! [`Snapshot`] and [`Store::write`] runs a closure with a [`Tx`], and each
//! exposes one repository per record kind over `scribe.db`.
//!
//! A repository holds no rule: it reads and writes records as they are.
//! Validation is the caller's, run inside the `write` closure so that a check
//! and its write share one transaction. The use-case verbs
//! still on [`Store`] move onto this surface in the steps that follow, and
//! are then removed.
//!
//! One module per record holds its repository and the reads and
//! writes under it: `entries`, `sessions`, `proposals`, `tags`, `groups`,
//! `memory`, `messages`, `marks`, `pickups` and `audit`; `ids` resolves an
//! exact id or a unique prefix for any of them.
//!
//! A [`Snapshot`]'s repositories are [`ReadOnly`]: only their reads are
//! callable, so a holder of a read cannot write. A [`Tx`]'s are
//! [`ReadWrite`], and their writes join that transaction.
//!
//! Each repository also holds a context its [`Access`] gives it: a
//! [`ReadContext`] from a [`Snapshot`], a [`WriteContext`] (which carries a
//! read context) from a [`Tx`]. A context names neither [`Store`] nor
//! `legacy/` nor `db/write.rs`: what a read does when there is no database,
//! and the work a write leaves for after its commit, reach it through the
//! ports [`NoDatabase`] and [`AfterCommit`], which the [`Snapshot`] and the
//! [`Tx`] supply. The messages, entries, proposals, tags, groups, marks, pickups
//! and sessions handles use their contexts. The remaining record-family folds
//! move the bodies of the remaining [`Store`] methods onto their handles.
//! `documents` holds the SQL and row mapping the entries, proposals, tags,
//! marks and pickups handles share. `stamps` holds the format stamps.
//!
//! A [`Snapshot`] reads as each read runs: every repository call opens its
//! own read of the database (or, inside a write, sees that write's pending
//! rows), as the store's reads always have. It does not pin one read
//! transaction across calls.

pub(crate) mod documents;
pub(crate) mod entries;
pub(crate) mod groups;
pub(crate) mod ids;
pub(crate) mod marks;
pub(crate) mod memory;
pub(crate) mod messages;
pub(crate) mod pickups;
pub(crate) mod proposals;
pub(crate) mod sessions;
pub(crate) mod stamps;
pub(crate) mod tags;
pub(crate) mod tombstone;

mod sealed {
    pub trait Sealed {}

    impl Sealed for super::ReadOnly {}

    impl Sealed for super::ReadWrite {}
}

use std::fmt::Debug;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::driver::files;
use crate::driver::sqlite::scope;
use crate::driver::sqlite::{Conn, DB_FILE, WriteConn};
use crate::error::{Error, Result};
use crate::{Store, db};

pub use crate::db::{FileOp, HistoryRow, MemoryCommit, PendingRow, Revision};
pub use groups::{
    CaptureState, ClaudeSeenIds, CloseHeader, GroupRows, Groups, MemberWindow, ReadGroupRows,
    RowError,
};
pub use memory::{ARCHIVED_KINDS, MemoryFiles, MemoryJournal, MemoryRows};
pub use sessions::Sessions;

macro_rules! repositories {
    ($($(#[$doc:meta])* $name:ident => $repo:ident;)*) => {
        impl<'s> Snapshot<'s> {
            $($(#[$doc])* #[must_use] pub fn $name(&self) -> $repo<'s, ReadOnly> {
                $repo { store: self.store, context: self.read, access: PhantomData }
            })*
        }
        impl<'s> Tx<'s> {
            $($(#[$doc])* #[must_use] pub fn $name(&self) -> $repo<'s, ReadWrite> {
                $repo { store: self.store, context: self.write, access: PhantomData }
            })*
        }
        $(
            $(#[$doc])*
            ///
            /// Its reads take any [`Access`]; its writes need [`ReadWrite`],
            /// the capability only a [`Tx`] gives.
            #[derive(Clone, Copy, Debug)]
            pub struct $repo<'s, A: Access = ReadOnly> {
                #[allow(dead_code, reason = "folded handles no longer use this field")]
                store: &'s Store,
                #[allow(dead_code, reason = "unfolded handles do not use their context yet")]
                context: A::Context<'s>,
                access: PhantomData<A>,
            }
        )*
    };
}

/// Entries: notes, findings, handoffs, decisions and open items.
#[derive(Clone, Copy, Debug)]
pub struct Entries<'s, A: Access = ReadOnly> {
    context: A::Context<'s>,
    access: PhantomData<A>,
}

/// Stored session messages.
#[derive(Clone, Copy, Debug)]
pub struct Messages<'s, A: Access = ReadOnly> {
    context: A::Context<'s>,
    access: PhantomData<A>,
}

/// The descriptive memory.
#[derive(Clone, Copy, Debug)]
pub struct Memory<'s, A: Access = ReadOnly> {
    store: &'s Store,
    access: PhantomData<A>,
}

impl Store {
    /// A read-only view of the store: no lock and no write.
    #[must_use]
    pub fn read(&self) -> Snapshot<'_> {
        Snapshot {
            store: self,
            read: self.read_context(),
        }
    }

    /// Run `f` as one store write with a [`Tx`] for its reads and writes: the
    /// store's lock and `BEGIN IMMEDIATE` are taken before `f` runs, inside
    /// the command's transaction when there is one ([`Store::transaction`]),
    /// and `f`'s writes commit when it returns `Ok`; an `Err` rolls back
    /// everything `f` wrote. No model call may run inside.
    ///
    /// # Errors
    ///
    /// `f`'s error, and [`Store::transaction`]'s.
    pub fn write<T, E: From<Error>>(
        &self,
        f: impl FnOnce(&Tx<'_>) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.step(|| self.in_tx(f))
    }

    /// [`Store::write`] that keeps its committed result when the cleanup after
    /// the commit fails, and returns that cleanup's outcome beside it: the
    /// store's write-with-cleanup step. Run it outside a pending write, so
    /// the commit is its own.
    ///
    /// # Errors
    ///
    /// `f`'s error, and [`Store::transaction`]'s.
    pub fn write_with_cleanup<T>(
        &self,
        f: impl FnOnce(&Tx<'_>) -> Result<T>,
    ) -> Result<(T, Result<()>)> {
        self.write_step_with_cleanup(|| self.in_tx(f))
    }

    /// The root, the lock wait and the refusal of a read of this store.
    fn read_context(&self) -> ReadContext<'_> {
        ReadContext {
            root: &self.root,
            lock_wait: self.lock_wait,
            missing: self,
        }
    }

    /// Run `f` with a [`Tx`] on the connection of the write under way, which
    /// the caller's step has begun.
    fn in_tx<T, E: From<Error>>(
        &self,
        f: impl FnOnce(&Tx<'_>) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        let conn = db::open_writer(&self.root, self.lock_wait)?;
        let path = self.root.join(DB_FILE);
        let write = WriteContext {
            read: self.read_context(),
            conn: &conn,
            path: &path,
            after: self,
            memory: Memory {
                store: self,
                access: PhantomData,
            },
        };
        f(&Tx { store: self, write })
    }
}

/// A read of the store ([`Store::read`]).
#[derive(Clone, Copy, Debug)]
pub struct Snapshot<'s> {
    store: &'s Store,
    read: ReadContext<'s>,
}

impl<'s> Snapshot<'s> {
    /// The context its repositories read with.
    pub(crate) fn context(&self) -> ReadContext<'_> {
        self.read
    }

    /// Whether the data root exists yet; nothing is created.
    ///
    /// # Errors
    ///
    /// The privacy errors for a root that is a link, another user's or open
    /// to others.
    pub fn exists(&self) -> Result<bool> {
        self.store.root_exists()
    }

    /// Session groups and their seats.
    #[must_use]
    pub fn groups(&self) -> Groups<'s, ReadOnly> {
        self.read.groups()
    }

    /// Entries: notes, findings, handoffs, decisions and open items.
    #[must_use]
    pub fn entries(&self) -> Entries<'s, ReadOnly> {
        self.read.entries()
    }

    /// Session records, numbers, and on/off state.
    #[must_use]
    pub fn sessions(&self) -> Sessions<'s, ReadOnly> {
        Sessions {
            context: self.read,
            access: PhantomData,
        }
    }

    /// Stored session messages.
    #[must_use]
    pub fn messages(&self) -> Messages<'s, ReadOnly> {
        Messages {
            context: self.read,
            access: PhantomData,
        }
    }

    /// The descriptive memory.
    #[must_use]
    pub fn memory(&self) -> Memory<'s, ReadOnly> {
        Memory {
            store: self.store,
            access: PhantomData,
        }
    }
}

/// The reads and writes of one store transaction ([`Store::write`]). Its
/// reads see the transaction's own pending writes.
#[derive(Clone, Copy, Debug)]
pub struct Tx<'s> {
    store: &'s Store,
    write: WriteContext<'s>,
}

impl<'s> Tx<'s> {
    /// Session groups and their seats.
    #[must_use]
    pub fn groups(&self) -> Groups<'s, ReadWrite> {
        Groups {
            context: self.write,
        }
    }

    /// Entries: notes, findings, handoffs, decisions and open items.
    #[must_use]
    pub fn entries(&self) -> Entries<'s, ReadWrite> {
        Entries {
            context: self.write,
            access: PhantomData,
        }
    }

    /// Session records, numbers, and on/off state.
    #[must_use]
    pub fn sessions(&self) -> Sessions<'s, ReadWrite> {
        Sessions {
            context: self.write,
            access: PhantomData,
        }
    }

    /// Stored session messages.
    #[must_use]
    pub fn messages(&self) -> Messages<'s, ReadWrite> {
        Messages {
            context: self.write,
            access: PhantomData,
        }
    }

    /// The descriptive memory.
    #[must_use]
    pub fn memory(&self) -> Memory<'s, ReadWrite> {
        self.write.memory
    }
}

/// What a repository may do: [`ReadOnly`] from a [`Snapshot`], [`ReadWrite`]
/// from a [`Tx`]. Sealed, so no other capability exists.
pub trait Access: sealed::Sealed + Clone + Copy + Debug {
    /// What a repository of this capability holds.
    type Context<'s>: Clone + Copy + Debug;

    #[doc(hidden)]
    fn read_context<'s>(context: &Self::Context<'s>) -> ReadContext<'s>;
}

/// The capability of a [`Snapshot`]'s repositories: their reads only. A
/// record write is not callable on them, so a caller handed a read cannot
/// start a write of its own outside the use case's transaction and audit.
///
/// ```compile_fail
/// # fn put(store: &scribe_store::Store, entry: &scribe_store::entry::Entry) {
/// store.read().entries().put(entry, true).unwrap();
/// # }
/// ```
///
/// The same writes compile on a [`Tx`]'s repositories, and its reads on
/// either:
///
/// ```
/// # fn put(
/// #     store: &scribe_store::Store,
/// #     entry: &scribe_store::entry::Entry,
/// # ) {
/// let _ = store.read().entries().get(&entry.id);
/// let _: scribe_store::repository::Entries<'_> = store.read().entries();
/// let _ = store.write(|tx| tx.entries().put(entry, true));
/// let _ = store.write(|tx| tx.entries().get(&entry.id).map(drop));
/// # }
/// ```
#[derive(Clone, Copy, Debug)]
pub enum ReadOnly {}

impl Access for ReadOnly {
    type Context<'s> = ReadContext<'s>;

    fn read_context<'s>(context: &Self::Context<'s>) -> ReadContext<'s> {
        *context
    }
}

/// The capability of a [`Tx`]'s repositories: their reads and their writes,
/// which join the transaction [`Store::write`] holds.
#[derive(Clone, Copy, Debug)]
pub enum ReadWrite {}

impl Access for ReadWrite {
    type Context<'s> = WriteContext<'s>;

    fn read_context<'s>(context: &Self::Context<'s>) -> ReadContext<'s> {
        context.read
    }
}

repositories! {
    /// Proposals and claims.
    proposals => Proposals;
    /// The config and the store tags.
    tags => Tags;
    /// `#scribe` marker outcomes.
    marks => Marks;
    /// Consumer pickups of action entries.
    pickups => Pickups;
}

/// What a read of the store holds: the root, the lock wait, and what to do
/// when there is no database (a [`Snapshot`] supplies the [`NoDatabase`]
/// port). It names neither [`Store`] nor `legacy/`.
#[derive(Clone, Copy, Debug)]
pub struct ReadContext<'s> {
    root: &'s Path,
    lock_wait: Duration,
    missing: &'s dyn NoDatabase,
}

impl<'s> ReadContext<'s> {
    /// Run `f` on `scribe.db` under `root`, as the folded handles read it:
    /// the write's own connection inside a store write on this thread, so a
    /// [`Tx`] read sees its pending writes, else a read-only connection.
    pub(crate) fn read_database<T: Default>(
        root: &Path,
        f: impl FnOnce(&db::Conn, u32, &Path) -> Result<T>,
    ) -> Result<(T, bool)> {
        db::memory::read(root, f)
    }

    /// Whether entries, claims, tags, marks and pickups live in `scribe.db`.
    /// Reads only.
    pub(crate) fn documents_moved(&self) -> Result<bool> {
        if !files::inspect_root(self.root)? {
            return Ok(false);
        }
        Ok(documents::read(self.root, |_, _, _| Ok(()))?.is_some())
    }

    /// Run `f` on the document tables when the documents live in the
    /// database (after checking the format stamp), else `None`.
    pub(crate) fn read_db<T>(
        &self,
        f: impl FnOnce(&db::Conn, u32, &Path) -> Result<T>,
    ) -> Result<Option<T>> {
        if !files::inspect_root(self.root)? {
            return Ok(None);
        }
        let found = documents::read(self.root, f)?;
        if found.is_some() {
            self.check_stamp()?;
        }
        Ok(found)
    }

    /// `f` on the document tables, or nothing for a store with no
    /// database yet, as the port decides: a file store is refused.
    pub(crate) fn read_or_empty<T>(
        &self,
        f: impl FnOnce(&db::Conn, &Path) -> Result<Vec<T>>,
    ) -> Result<Vec<T>> {
        match self.read_db(|conn, _version, path| f(conn, path))? {
            Some(found) => Ok(found),
            None => {
                self.missing.refuse()?;
                Ok(Vec::new())
            }
        }
    }

    /// Refuses a store whose `control.json` stamp is newer than this
    /// binary: the stamp is all that file holds. Read as plain JSON.
    pub(crate) fn check_stamp(&self) -> Result<()> {
        stamps::check_stamp(self.root)
    }

    fn entries(&self) -> Entries<'s, ReadOnly> {
        Entries {
            context: *self,
            access: PhantomData,
        }
    }

    fn groups(&self) -> Groups<'s, ReadOnly> {
        Groups { context: *self }
    }

    fn root_exists(&self) -> Result<bool> {
        files::inspect_root(self.root)
    }
}

/// What a write of the store holds: its read context, the connection of the
/// write under way, the database path, and the work it may leave for after
/// the commit (the [`AfterCommit`] port, which a [`Tx`] supplies). It names
/// neither [`Store`], `legacy/` nor `db/write.rs`.
#[derive(Clone, Copy, Debug)]
pub struct WriteContext<'s> {
    read: ReadContext<'s>,
    conn: &'s WriteConn,
    path: &'s Path,
    after: &'s dyn AfterCommit,
    // Until the memory fold, session writes compose with this handle.
    memory: Memory<'s, ReadWrite>,
}

impl WriteContext<'_> {
    /// Run `f` as one step of the write under way, on its connection and the
    /// database path: a savepoint inside the write's transaction, rolled back
    /// when `f` refuses and released into the write when it returns. `action`
    /// names the step in a lock or database error.
    pub(crate) fn step<T>(
        &self,
        action: &'static str,
        f: impl FnOnce(&Conn, &Path) -> Result<T>,
    ) -> Result<T> {
        let step = scope::Tx::begin(self.conn, self.path, action)?;
        let out = f(&step, self.path)?;
        step.commit()?;
        Ok(out)
    }

    /// Ask for the memory journals left open to be applied after the commit;
    /// `false` when no write is under way, so the caller does it now.
    pub(crate) fn journals(&self) -> bool {
        self.after.ask(Later::Journals)
    }

    /// Ask for the format stamps to be rewritten after the commit; `false`
    /// when no write is under way, so the caller does it now.
    #[expect(dead_code, reason = "only the memory fold asks for it")]
    pub(crate) fn stamp(&self) -> bool {
        self.after.ask(Later::Stamp)
    }

    /// Ask for an imported archive path to be removed after the commit;
    /// `false` when no write is under way, so the caller does it now.
    #[expect(dead_code, reason = "only the importer's fold asks for it")]
    pub(crate) fn remove_archive(&self, path: PathBuf) -> bool {
        self.after.ask(Later::RemoveArchive(path))
    }
}

/// The work a write leaves for after its commit.
#[derive(Debug)]
pub(crate) enum Later {
    /// Apply the memory journals left open.
    Journals,
    /// Rewrite the format stamps.
    Stamp,
    /// Remove an archive directory (or leftover file) whose records are now
    /// in the archive tables.
    RemoveArchive(PathBuf),
}

/// What a read does when there is no database: `Err` refuses it, `Ok` reads
/// empty. [`Store`] supplies it, from `legacy/`.
pub(crate) trait NoDatabase: Debug {
    /// Refuse the read of a root with no database, or accept it as empty.
    fn refuse(&self) -> Result<()>;
}

impl NoDatabase for Store {
    fn refuse(&self) -> Result<()> {
        self.refuse_file_store()
    }
}

/// Where a write asks for work after its commit. [`Store`] supplies it: the
/// request is noted on the pending write of `db/write.rs`.
pub(crate) trait AfterCommit: Debug {
    /// Note `work` for after the commit; `false` when no write is under
    /// way, so the caller does it now.
    fn ask(&self, work: Later) -> bool;
}

impl AfterCommit for Store {
    fn ask(&self, work: Later) -> bool {
        self.after(|after| match work {
            Later::Journals => after.journals = true,
            Later::Stamp => after.stamp = true,
            Later::RemoveArchive(path) => after.archive_removals.push(path),
        })
    }
}
