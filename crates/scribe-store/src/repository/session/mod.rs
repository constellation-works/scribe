//! Session records, switches, checkpoints and tombstones in `scribe.db`.
//! Reads use the snapshot's context. Writes join the transaction under way.

mod checkpoint;
mod export_row;
mod forget;
mod profile;
mod question;
mod resolve;
mod row;
mod summary;
mod write;

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::num::{NonZeroI64, NonZeroU64};
use time::OffsetDateTime;

use super::{Access, ReadContext, ReadOnly};
use crate::codec;
use crate::{
    ControlState, DB_FILE, Error, Result, SESSIONS_DIR, SessionId, SessionRecord, Skipped,
};

pub(crate) use super::tombstone::{forgotten, moved};
pub use crate::session::{
    ProfileTurn, ProfileWriter, SessionForget, SignInRefusal, Summaries, SummarySwitch, WorkerEnd,
    WorkerSetup,
};
pub use checkpoint::SessionLock;
pub(crate) use checkpoint::{checkpoint_files, lock_codex_ingestion};
pub(crate) use export_row::export_rows;
pub use forget::SessionErasure;
pub use resolve::SessionResolver;
pub(crate) use row::{mark_moved, read_moved};

#[cfg(feature = "test-support")]
pub(crate) use row::control;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use row::{put_control, put_record};

/// Session records, numbers, and on/off state.
#[derive(Clone, Copy, Debug)]
pub struct Sessions<'s, A: Access = ReadOnly> {
    pub(super) context: A::Context<'s>,
    pub(super) access: PhantomData<A>,
}

impl<A: Access> Sessions<'_, A> {
    /// Every session scribe knows: records, unreadable rows, numbers,
    /// switches and tombstones.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn loaded(&self) -> Result<LoadedSessions> {
        let read = self.read_context();
        if !read.root_exists()? {
            return Ok(LoadedSessions::default());
        }
        let Some(found) = row::read_sessions(read)? else {
            read.check_stamp()?;
            read.refuse_missing_database()?;
            return Ok(LoadedSessions::default());
        };
        read.check_stamp()?;
        let mut loaded = LoadedSessions {
            numbers: found.numbers,
            control: found.control,
            forgotten: found.forgotten,
            ..LoadedSessions::default()
        };
        for row in found.records {
            match row {
                Ok((_, record)) if !loaded.forgotten.contains_key(&record.id) => {
                    loaded.records.push(record);
                }
                Ok(_) => {}
                Err(bad) => loaded.skipped.push((
                    bad.id,
                    Skipped {
                        path: bad.path,
                        error: bad.error,
                    },
                )),
            }
        }
        Ok(loaded)
    }

    /// Where the sessions are kept, for a not-found error to name.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn place(&self) -> Result<std::path::PathBuf> {
        let read = self.read_context();
        Ok(if read.root_exists()? && row::read_moved_with(read)? {
            read.root.join(DB_FILE)
        } else {
            read.root.join(SESSIONS_DIR)
        })
    }

    /// The database file, for an error to name.
    #[must_use]
    pub fn db_path(&self) -> std::path::PathBuf {
        self.read_context().root.join(crate::DB_FILE)
    }

    /// The rebuild checkpoint of `original`'s session, if any.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn checkpoint(&self, original: &SessionRecord) -> Result<Option<SessionRecord>> {
        let Some(text) = checkpoint::read_checkpoint(self.read_context(), &original.id)? else {
            return Ok(None);
        };
        let path = self.db_path();
        codec::decode_session(&path, text.as_bytes(), original.id.as_str()).map(Some)
    }

    /// The ids of the forgotten sessions.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn forgotten_ids(&self) -> Result<Vec<SessionId>> {
        Ok(super::tombstone::read_forgotten_with(self.read_context())?
            .map(|forgotten| forgotten.into_keys().collect())
            .unwrap_or_default())
    }

    /// Whether a group seats `id`.
    ///
    /// # Errors
    ///
    /// The store's errors.
    pub fn has_group_membership(&self, id: &SessionId) -> Result<bool> {
        let (found, _) = self.read_context().read_with(|conn, version, path| {
            if version < 9 {
                return Ok(false);
            }
            row::has_group_membership(conn, path, id)
        })?;
        Ok(found)
    }

    /// One session's record, its switch and the other records that read.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn get(&self, id: &SessionId) -> Result<SessionRow> {
        let mut loaded = self.loaded()?;
        let record = match loaded.forgotten.get(id).copied() {
            Some(at) => forgotten_record(id, at),
            None => match loaded.take(id) {
                Some(record) => record?,
                None => {
                    return Err(Error::SessionNotFound {
                        id: id.clone(),
                        path: self.place()?,
                    });
                }
            },
        };
        let control = loaded.control;
        let number = loaded.numbers.get(id).copied();
        let forgotten = loaded.forgotten.get(id).copied();
        Ok(SessionRow {
            record,
            control: control.get(id).cloned(),
            number,
            forgotten,
            others: loaded.records,
        })
    }

    /// Every session's `s-<n>`.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn numbers(&self) -> Result<BTreeMap<SessionId, NonZeroU64>> {
        Ok(self.loaded()?.numbers)
    }

    /// Every switch and Codex cursor.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn control(&self) -> Result<ControlState> {
        let read = self.read_context();
        if !read.root_exists()? {
            return Ok(ControlState::default());
        }
        match row::read_control(read)? {
            Some(state) => read.check_stamp().map(|()| state),
            None => {
                read.check_stamp()?;
                read.refuse_missing_database()?;
                Ok(ControlState::default())
            }
        }
    }

    /// Last session number checked by a capped catch-up scan, if any.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn pass_scan_after(&self) -> Result<Option<NonZeroI64>> {
        row::read_pass_scan(self.read_context())
    }

    /// Last session number checked in a capped uncrewed catch-up scan.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn pass_waiting_scan_after(&self) -> Result<Option<NonZeroI64>> {
        row::read_pass_waiting_scan(self.read_context())
    }

    /// Each session's latest failed pass (schema 25); empty for an older
    /// database or a store with none. Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn pass_failures(&self) -> Result<BTreeMap<SessionId, crate::session::PassFailure>> {
        row::read_pass_failures(self.read_context())
    }

    /// Each ended session that passes found unread (schema 38); empty for
    /// an older database or a store with none. Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn unread(&self) -> Result<BTreeMap<SessionId, crate::session::Unread>> {
        row::read_unread(self.read_context())
    }

    /// Whether `#scribe forget` erased `id`. Reads only.
    pub fn is_forgotten(&self, id: &SessionId) -> Result<bool> {
        row::read_is_forgotten(self.read_context(), id)
    }

    fn read_context(&self) -> ReadContext<'_> {
        A::read_context(&self.context)
    }
}

/// One session record with its switch, and the other records it is read
/// beside.
#[derive(Debug)]
pub struct SessionRow {
    /// The record.
    pub record: SessionRecord,
    /// Its switch in `control.json`, if it has one.
    pub control: Option<crate::session::SessionControl>,
    /// Its `s-<n>`.
    pub number: Option<NonZeroU64>,
    /// When `#scribe forget` erased it, if it did.
    pub forgotten: Option<time::OffsetDateTime>,
    /// Every other record that read, in no particular order.
    pub others: Vec<SessionRecord>,
}

/// Every session scribe knows, from wherever they live
/// ([`crate::repository::Sessions::loaded`]).
#[derive(Debug, Default)]
pub struct LoadedSessions {
    /// The records that read, in no particular order.
    pub records: Vec<SessionRecord>,
    /// The records that did not, with their id when known.
    pub skipped: Vec<(Option<SessionId>, Skipped)>,
    /// Every session's `s-<n>`.
    pub numbers: BTreeMap<SessionId, NonZeroU64>,
    /// Every switch and Codex cursor.
    pub control: ControlState,
    /// When each forgotten session was forgotten.
    pub forgotten: BTreeMap<SessionId, OffsetDateTime>,
}

impl LoadedSessions {
    /// The record of `id`, or the error it failed to read with.
    pub fn take(&mut self, id: &SessionId) -> Option<Result<SessionRecord>> {
        if let Some(other_index) = self.records.iter().position(|record| &record.id == id) {
            return Some(Ok(self.records.swap_remove(other_index)));
        }
        let index = self
            .skipped
            .iter()
            .position(|(sid, _)| sid.as_ref() == Some(id))?;
        Some(Err(self.skipped.swap_remove(index).1.error))
    }
}

/// The existing session-show shape, populated solely from a tombstone.
/// It is never listed, exported as a record or offered as evidence.
fn forgotten_record(id: &SessionId, at: OffsetDateTime) -> SessionRecord {
    use crate::{Label, Project, SessionStatus};
    SessionRecord {
        id: id.clone(),
        status: SessionStatus::Final,
        active: false,
        keep_active: false,
        active_change: None,
        cataloged_by: None,
        rebuilt_by: None,
        project: Project::sanitized("deleted"),
        topics: Default::default(),
        related: Vec::new(),
        links: Vec::new(),
        terms: Vec::new(),
        provider: Label::sanitized("deleted", "deleted"),
        host: Label::sanitized("deleted", "deleted"),
        created: at,
        updated: at,
        title: String::new(),
        cwd: String::new(),
        started: at,
        on_since: at,
        scribed_through: None,
        passes: 0,
        next_open: 0,
        log: Vec::new(),
        summary: String::new(),
        goals: String::new(),
        next: String::new(),
    }
}
