//! The read-only store view. Each repository call reads independently.

use super::Store;
use crate::error::Result;
use crate::legacy::refuse;
use crate::repository::{
    Entries, Groups, InitTargets, Marks, Memory, Messages, Pickups, Proposals, ReadContext,
    ReadOnly, Sessions, Tags,
};

impl Store {
    /// A read-only view of the store: no lock and no write.
    #[must_use]
    pub fn read(&self) -> Snapshot<'_> {
        Snapshot {
            read: ReadContext::new(&self.root, self.lock_wait, refuse::refuse_file_store),
        }
    }

    /// A read-only view of the store that opens `scribe.db` through
    /// `cw-sqlite`'s snapshot reader without creating missing `-wal` or `-shm`
    /// sidecars.
    #[must_use]
    pub fn read_snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            read: ReadContext::new_snapshot(&self.root, self.lock_wait, refuse::refuse_file_store),
        }
    }
}

/// A read of the store ([`Store::read`]).
#[derive(Clone, Copy, Debug)]
pub struct Snapshot<'s> {
    read: ReadContext<'s>,
}

impl<'s> Snapshot<'s> {
    /// The context its repositories read with.
    pub(crate) fn context(&self) -> ReadContext<'s> {
        self.read
    }

    /// Whether the data root exists yet; nothing is created.
    ///
    /// # Errors
    ///
    /// The privacy errors for a root that is a link, another user's or open
    /// to others.
    pub fn exists(&self) -> Result<bool> {
        self.read.root_exists()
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
        self.read.sessions()
    }

    /// Derived anchors and their replacement generations.
    #[must_use]
    pub fn catalog(&self) -> crate::repository::Catalog<'s, ReadOnly> {
        crate::repository::Catalog::new(self.read)
    }

    /// Stored session messages.
    #[must_use]
    pub fn messages(&self) -> Messages<'s, ReadOnly> {
        Messages::new(self.read)
    }

    /// The descriptive memory.
    #[must_use]
    pub fn memory(&self) -> Memory<'s, ReadOnly> {
        self.read.memory()
    }

    /// Proposals and claims.
    #[must_use]
    pub fn proposals(&self) -> Proposals<'s, ReadOnly> {
        Proposals::new(self.read)
    }

    /// The config and the store tags.
    #[must_use]
    pub fn tags(&self) -> Tags<'s, ReadOnly> {
        Tags::new(self.read)
    }

    /// `#scribe` marker outcomes.
    #[must_use]
    pub fn marks(&self) -> Marks<'s, ReadOnly> {
        Marks::new(self.read)
    }

    /// Consumer pickups of action entries.
    #[must_use]
    pub fn pickups(&self) -> Pickups<'s, ReadOnly> {
        Pickups::new(self.read)
    }

    /// The projects `scribe init` set up through this root.
    #[must_use]
    pub fn init_targets(&self) -> InitTargets<'s, ReadOnly> {
        InitTargets::new(self.read)
    }
}
