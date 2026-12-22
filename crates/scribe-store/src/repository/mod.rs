//! Record handles and their read and write contexts.
//!
//! A handle holds only its access context. Reads open the committed
//! database on demand, or see pending rows on the current write connection.
//! Writes use that connection and savepoints. The contexts accept callbacks
//! for missing databases and post-commit work.

pub(crate) mod catalog;
pub(crate) mod document;
pub(crate) mod entry;
pub(crate) mod group;
pub(crate) mod id;
pub(crate) mod init_target;
pub(crate) mod mark;
pub(crate) mod memory;
pub(crate) mod message;
pub(crate) mod pickup;
pub(crate) mod proposal;
pub(crate) mod session;
pub(crate) mod stamp;
pub(crate) mod tag;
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

use crate::driver::file;
use crate::driver::sqlite::scope;
use crate::driver::sqlite::{self, Conn, WriteConn};
use crate::error::Result;

pub use group::{
    CaptureState, ClaudeSeenIds, CloseHeader, GroupRows, Groups, MemberWindow, ReadGroupRows,
    RowError,
};
pub use memory::{
    ARCHIVED_KINDS, FileOp, HistoryRow, Memory, MemoryCommit, MemoryFiles, MemoryJournal,
    MemoryRows, PendingRow, Revision,
};
pub use session::Sessions;

macro_rules! repositories {
    ($($(#[$doc:meta])* $repo:ident;)*) => {
        $(
            $(#[$doc])*
            ///
            /// Its reads take any [`Access`]; its writes need [`ReadWrite`],
            /// the capability of a store transaction.
            #[derive(Clone, Copy, Debug)]
            pub struct $repo<'s, A: Access = ReadOnly> {
                context: A::Context<'s>,
                access: PhantomData<A>,
            }

            impl<'s, A: Access> $repo<'s, A> {
                pub(crate) fn new(context: A::Context<'s>) -> Self {
                    Self { context, access: PhantomData }
                }
            }
        )*
    };
}

/// What a repository may do: [`ReadOnly`] or [`ReadWrite`]. Sealed, so no
/// other capability exists.
pub trait Access: sealed::Sealed + Clone + Copy + Debug {
    /// What a repository of this capability holds.
    type Context<'s>: Clone + Copy + Debug;

    #[doc(hidden)]
    fn read_context<'s>(context: &Self::Context<'s>) -> ReadContext<'s>;
}

/// The capability of a [`crate::Snapshot`]'s repositories: their reads only. A
/// record write is not callable on them, so a caller handed a read cannot
/// start a write of its own outside the use case's transaction and audit.
///
/// ```compile_fail
/// # fn put(store: &scribe_store::Store, entry: &scribe_store::entry::Entry) {
/// store.read().entries().put(entry, true).unwrap();
/// # }
/// ```
///
/// The same writes compile on a [`crate::Tx`]'s repositories, and its reads on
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

/// The capability of a [`crate::Tx`]'s repositories: their reads and their writes,
/// which join the transaction [`crate::Store::write`] holds.
#[derive(Clone, Copy, Debug)]
pub enum ReadWrite {}

impl Access for ReadWrite {
    type Context<'s> = WriteContext<'s>;

    fn read_context<'s>(context: &Self::Context<'s>) -> ReadContext<'s> {
        context.read
    }
}

repositories! {
    /// Derived anchors and their replacement generations.
    Catalog;
    /// Entries: notes, findings, handoffs, decisions and open items.
    Entries;
    /// Stored session messages.
    Messages;
    /// Proposals and claims.
    Proposals;
    /// The config and the store tags.
    Tags;
    /// `#scribe` marker outcomes.
    Marks;
    /// Consumer pickups of action entries.
    Pickups;
    /// The projects `scribe init` set up through this root.
    InitTargets;
}

/// What a read of the store holds: the root, the lock wait, and what to do
/// when there is no database (a [`crate::Snapshot`] supplies the [`NoDatabase`]
/// port).
#[derive(Clone, Copy, Debug)]
pub struct ReadContext<'s> {
    root: &'s Path,
    lock_wait: Duration,
    missing: NoDatabase,
    snapshot: bool,
}

impl<'s> ReadContext<'s> {
    pub(crate) fn new(root: &'s Path, lock_wait: Duration, missing: NoDatabase) -> Self {
        Self {
            root,
            lock_wait,
            missing,
            snapshot: false,
        }
    }

    pub(crate) fn new_snapshot(root: &'s Path, lock_wait: Duration, missing: NoDatabase) -> Self {
        Self {
            root,
            lock_wait,
            missing,
            snapshot: true,
        }
    }

    /// Run `f` on `scribe.db` under `root`, as the folded handles read it:
    /// the write's own connection inside a store write on this thread, so a
    /// [`crate::Tx`] read sees its pending writes, else a read-only connection.
    pub(crate) fn read_database<T: Default>(
        root: &Path,
        operation: impl FnOnce(&Conn, u32, &Path) -> Result<T>,
    ) -> Result<(T, bool)> {
        sqlite::read(root, operation)
    }

    /// Run `operation` on `scribe.db` under `self.root` using the context's
    /// reader mode: `cw-sqlite`'s sidecar-free snapshot reader when opened via
    /// [`crate::Store::read_snapshot`], or the standard reader otherwise.
    pub(crate) fn read_with<T: Default>(
        &self,
        operation: impl FnOnce(&Conn, u32, &Path) -> Result<T>,
    ) -> Result<(T, bool)> {
        if self.snapshot {
            sqlite::read_snapshot(self.root, self.lock_wait, operation)
        } else {
            sqlite::read(self.root, operation)
        }
    }

    pub(crate) fn root_exists(&self) -> Result<bool> {
        file::inspect_root(self.root)
    }

    /// Run `f` on the document tables when the documents live in the
    /// database (after checking the format stamp), else `None`.
    pub(crate) fn read_db<T>(
        &self,
        operation: impl FnOnce(&Conn, u32, &Path) -> Result<T>,
    ) -> Result<Option<T>> {
        if !self.root_exists()? {
            return Ok(None);
        }
        let found = document::read_with(*self, operation)?;
        self.check_stamp()?;
        Ok(found)
    }

    /// `f` on the document tables, or nothing for a store with no
    /// database yet, as the port decides: a file store is refused.
    pub(crate) fn read_or_empty<T>(
        &self,
        operation: impl FnOnce(&Conn, &Path) -> Result<Vec<T>>,
    ) -> Result<Vec<T>> {
        match self.read_db(|conn, _version, path| operation(conn, path))? {
            Some(found) => Ok(found),
            None => {
                (self.missing)(self.root)?;
                Ok(Vec::new())
            }
        }
    }

    /// Refuses a store whose `control.json` stamp is newer than this
    /// binary: the stamp is all that file holds. Read as plain JSON.
    pub(crate) fn check_stamp(&self) -> Result<()> {
        stamp::check_stamp(self.root)
    }

    /// Ask the port whether a root without database records may read empty.
    pub(crate) fn refuse_missing_database(&self) -> Result<()> {
        (self.missing)(self.root)
    }

    pub(crate) fn sessions(&self) -> Sessions<'s, ReadOnly> {
        Sessions {
            context: *self,
            access: PhantomData,
        }
    }

    pub(crate) fn memory(&self) -> Memory<'s, ReadOnly> {
        Memory::new(*self)
    }

    pub(crate) fn entries(&self) -> Entries<'s, ReadOnly> {
        Entries::new(*self)
    }

    pub(crate) fn groups(&self) -> Groups<'s, ReadOnly> {
        Groups { context: *self }
    }
}

/// What a write of the store holds: its read context, the connection of the
/// write under way, the database path, and the work it may leave for after
/// the commit (the [`AfterCommit`] port).
#[derive(Clone, Copy, Debug)]
pub struct WriteContext<'s> {
    read: ReadContext<'s>,
    conn: &'s WriteConn,
    path: &'s Path,
    after: AfterCommit,
}

impl<'s> WriteContext<'s> {
    pub(crate) fn new(
        read: ReadContext<'s>,
        conn: &'s WriteConn,
        path: &'s Path,
        after: AfterCommit,
    ) -> Self {
        Self {
            read,
            conn,
            path,
            after,
        }
    }

    pub(crate) fn groups(&self) -> Groups<'s, ReadWrite> {
        Groups { context: *self }
    }

    pub(crate) fn sessions(&self) -> Sessions<'s, ReadWrite> {
        Sessions {
            context: *self,
            access: PhantomData,
        }
    }

    pub(crate) fn read(&self) -> ReadContext<'s> {
        self.read
    }

    pub(crate) fn connection(&self) -> &'s WriteConn {
        self.conn
    }

    pub(crate) fn truncate_wal(&self) -> Result<()> {
        sqlite::truncate_wal_of(self.read.root, self.read.lock_wait)
    }

    pub(crate) fn memory(&self) -> Memory<'s, ReadWrite> {
        Memory::new(*self)
    }

    /// Run `f` as one step of the write under way, on its connection and the
    /// database path: a savepoint inside the write's transaction, rolled back
    /// when `f` refuses and released into the write when it returns. `action`
    /// names the step in a lock or database error.
    pub(crate) fn step<T>(
        &self,
        action: &'static str,
        operation: impl FnOnce(&Conn, &Path) -> Result<T>,
    ) -> Result<T> {
        let step = scope::Tx::begin(self.conn, self.path, action)?;
        let out = operation(&step, self.path)?;
        step.commit()?;
        Ok(out)
    }

    /// Ask for the memory journals left open to be applied after the commit;
    /// `false` when no write is under way, so the caller does it now.
    pub(crate) fn journals(&self) -> bool {
        (self.after)(self.read.root, Later::Journals)
    }

    /// Rewrite the format stamps after the commit, or now if no write is
    /// under way.
    pub(crate) fn stamp(&self) -> Result<()> {
        stamp::stamp_format(self.read.root, self.after)
    }

    /// Ask for an imported archive path to be removed after the commit;
    /// `false` when no write is under way, so the caller does it now.
    pub(crate) fn remove_archive(&self, path: PathBuf) -> bool {
        (self.after)(self.read.root, Later::RemoveArchive(path))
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

/// Whether a read of a root with no database is refused or reads empty.
pub(crate) type NoDatabase = fn(&Path) -> Result<()>;

/// Record work for after the commit. Return false if it should run now.
pub(crate) type AfterCommit = fn(&Path, Later) -> bool;
