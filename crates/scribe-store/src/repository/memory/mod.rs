//! `memory/`: the profile, `now` items and milestones
//! (docs/design/0-scribe/2_design.md §15.5, §15.6), written whole through
//! `write_atomic` and kept in step with `scribe.db` by the memory journal.
//!
//! - **Reads** take no lock and write nothing. With a journal left open by a
//!   crash they print the profile's committed revision from the database
//!   instead of the file and warn `memory_pending`.
//! - **Writes** run inside a store write's transaction and follow one
//!   order: read the files as the open journals leave them; stage the rows
//!   and a journal listing every file operation with its content. Once the
//!   transaction commits, every open journal's operations are applied and
//!   the journal closed, in a write of its own. A rollback leaves no file
//!   written; a crash after the commit leaves an open journal the next
//!   write applies.
//! - Format-24 `m-<n>.md` items are not read: the first store write
//!   archives them with the other files the file store left (§15.7,
//!   phase 8), and a read only counts them.

mod file;
mod row;
mod write;

use std::marker::PhantomData;
use std::path::Path;
use time::OffsetDateTime;

use super::{Access, ReadContext, ReadOnly, tombstone};
use crate::codec;
use crate::error::{Error, Result, refusal};
use crate::record::nullable_date;
use crate::{MEMORY_DIR, RECORD_EXT, SessionId, Skipped, WriteRefusal};
use crate::{MemoryContext, PendingContext};
use crate::{Milestone, NowItem, Pending, ProfileView, Refusal, Stem};
use file::Files;

pub use row::{FileOp, HistoryRow, LEGACY_NOW_REASON, MemoryCommit, PendingRow, Revision};
pub(crate) use write::crash_after_commit;
pub use write::{MemoryJournal, MemoryRows};

#[cfg(any(test, feature = "test-support"))]
#[cfg(any(test, feature = "test-support"))]
pub use row::{memory_view, pending_read};
#[cfg(any(test, feature = "test-support"))]
pub use write::CRASH_AFTER_COMMIT;

/// The `now` items' directory under `MEMORY_DIR`.
pub const NOW_DIR: &str = "now";

/// The milestones' directory under `MEMORY_DIR`.
pub const MILESTONES_DIR: &str = "milestones";

/// The history kinds of a removed `now` item or milestone.
pub const ARCHIVED_KINDS: &[&str] = &["now", "milestones"];

/// The history kinds an old store kept of the profile it wrote then. The
/// first profile request carries a line of each such row as a hint.
pub const HINT_KINDS: &[&str] = &["profile", "projects"];

/// The profile's file under `MEMORY_DIR`.
pub const PROFILE_FILE: &str = "profile.md";

/// `memory/portrait.md`, kept as a journal path so a store written before
/// the portrait job was removed still replays. Closed journals drop its
/// content. Nothing in the product writes or shows the file.
pub const PORTRAIT_FILE: &str = "portrait.md";

/// The descriptive memory. Its reads take any [`Access`]; only the handle
/// from a [`Tx`](crate::Tx) can write.
#[derive(Clone, Copy, Debug)]
pub struct Memory<'s, A: Access = ReadOnly> {
    context: A::Context<'s>,
    access: PhantomData<A>,
}

impl<'s, A: Access> Memory<'s, A> {
    pub(super) fn new(context: A::Context<'s>) -> Self {
        Self {
            context,
            access: PhantomData,
        }
    }

    /// The profile, `now` items and milestones. Reads only, with no
    /// journal replay or migration.
    ///
    /// # Errors
    ///
    /// Anything but a file that does not parse: a link, loose modes, a
    /// newer format, an I/O or database error.
    pub fn view(&self) -> Result<MemoryView> {
        let read = self.read_context();
        if !read.root_exists()? {
            return Ok(MemoryView::default());
        }
        let files = self.files();
        let (mut now, mut skipped) = files.read_items(NOW_DIR, codec::decode_now)?;
        let (mut milestones, more) = files.read_items(MILESTONES_DIR, codec::decode_milestone)?;
        skipped.extend(more);
        let legacy = files.legacy_count()?;
        // Before an interrupted session forget's files are laid, read them
        // as it leaves them: an item with a forgotten source is gone whole
        // (its words may be that session's), and a forgotten raise cleared.
        if let Some(forgotten) = tombstone::read_forgotten_with(read)? {
            let live = |id: &SessionId| !forgotten.contains_key(id);
            now.retain_mut(|item| {
                if item
                    .raised
                    .as_ref()
                    .is_some_and(|raised| !live(&raised.session))
                {
                    item.raised = None;
                }
                item.sources.iter().all(live)
            });
            milestones.retain(|item| item.sources.iter().all(live));
        }
        let dbv = row::memory_view_with(read)?;
        let file = files.profile_text()?;
        let profile = if dbv.open_journal {
            dbv.latest.as_ref().map(|revision| ProfileView {
                text: revision.content.clone(),
                as_of: Some(revision.created.date()),
            })
        } else {
            file.map(|text| ProfileView {
                text,
                as_of: dbv.closed.as_ref().map(|revision| revision.created.date()),
            })
        };
        Ok(MemoryView {
            profile,
            now,
            milestones,
            skipped,
            pending: dbv.open_journal,
            read_only_copy: dbv.read_only_copy,
            unmigrated: legacy,
        })
    }

    /// The newest history row of the `now` item or milestone `id` names.
    /// Reads only.
    pub fn archived(&self, id: &str) -> Result<Option<HistoryRow>> {
        let stem = bare(id);
        if stem.parse::<Stem>().is_err() {
            return Ok(None);
        }
        let rows = row::history_of(self.read_context().root, stem, ARCHIVED_KINDS)?;
        Ok(rows.into_iter().next_back())
    }

    /// Every removed `now` item and milestone whose text history keeps,
    /// oldest first, for `scribe search --kind memory`. Reads only.
    pub fn archive(&self) -> Result<Vec<HistoryRow>> {
        row::history_all(self.read_context().root, ARCHIVED_KINDS)
    }

    /// The file `id` names: `profile`, or a `now` or milestone stem
    /// (with or without its directory). Reads only.
    ///
    /// # Errors
    ///
    /// `memory_not_found`, a file that does not parse, and store failures.
    pub fn file(&self, id: &str) -> Result<MemoryShown> {
        let root = self.read_context().root;
        let view = self.view()?;
        if id.trim() == "profile" {
            return view
                .profile
                .map(MemoryShown::Profile)
                .ok_or_else(|| not_found(id, root));
        }
        let stem = bare(id);
        if let Some(item) = view.now.into_iter().find(|item| item.stem.as_str() == stem) {
            return Ok(MemoryShown::Now(item));
        }
        if let Some(item) = view
            .milestones
            .into_iter()
            .find(|milestone| milestone.stem.as_str() == stem)
        {
            return Ok(MemoryShown::Milestone(item));
        }
        if let Some(bad) = view.skipped.into_iter().find(|skipped| {
            skipped
                .path
                .file_stem()
                .and_then(|text| text.to_str())
                .is_some_and(|text| text == stem)
        }) {
            return Err(bad.error);
        }
        Err(not_found(id, root))
    }

    /// Profile revision `n`. Reads only.
    ///
    /// # Errors
    ///
    /// `revision_not_found`, and store failures.
    pub fn profile_revision(&self, count: i64) -> Result<ProfileRevision> {
        if let Some(revision) = row::revision_at(self.read_context().root, count)? {
            return Ok(ProfileRevision {
                number: revision.number,
                created: revision.created,
                content: revision.content,
            });
        }
        let latest = row::memory_view_with(self.read_context())?.latest;
        let message = match latest.map(|latest| latest.number) {
            Some(number) => format!("no profile revision {count}; the latest is {number}"),
            None => format!("no profile revision {count}; no profile revision has been stored yet"),
        };
        Err(refusal(WriteRefusal::RevisionNotFound, message))
    }

    /// Whether history keeps a row of [`HINT_KINDS`]. Reads only.
    ///
    /// # Errors
    ///
    /// Store failures.
    pub fn hints(&self) -> Result<bool> {
        let rows = row::history_all(self.read_context().root, HINT_KINDS)?;
        Ok(!rows.is_empty())
    }

    /// When the first profile revision was committed: since when a
    /// profile has been there. `None` when none was. Reads only.
    ///
    /// # Errors
    ///
    /// Store failures.
    pub fn profile_since(&self) -> Result<Option<OffsetDateTime>> {
        let first = row::revision_at(self.read_context().root, 1)?;
        Ok(first.map(|first| first.created))
    }

    /// What the session pass reads before its model call: the open `now`
    /// items whose source sessions `sources` admits, and `session`'s pending
    /// candidates. Reads only.
    ///
    /// # Errors
    ///
    /// Read errors. A `now` file that does not parse is left out.
    pub fn context(
        &self,
        session: &SessionId,
        sources: impl Fn(&[SessionId]) -> bool,
    ) -> Result<(Vec<MemoryContext>, Vec<PendingContext>)> {
        let read = self.read_context();
        if !read.root_exists()? {
            return Ok((Vec::new(), Vec::new()));
        }
        let (now, _) = self.files().read_items(NOW_DIR, codec::decode_now)?;
        let forgotten = tombstone::read_forgotten(read.root)?.unwrap_or_default();
        let pending = row::pending_read(read.root, session)?;
        Ok((
            now.iter()
                .filter(|item| {
                    item.closed.is_none()
                        && item.sources.iter().all(|id| !forgotten.contains_key(id))
                        && sources(&item.sources)
                })
                .map(|item| MemoryContext {
                    stem: item.stem.to_string(),
                    date: nullable_date::format(item.date),
                    title: item.title.clone(),
                })
                .collect(),
            pending
                .iter()
                .map(|pending| PendingContext {
                    id: format!("pending-{}", pending.id),
                    subject: pending.subject.clone(),
                })
                .collect(),
        ))
    }

    /// `session`'s pending candidates, each with the message it came from.
    /// Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn pending(&self, session: &SessionId) -> Result<Vec<Pending>> {
        let read = self.read_context();
        if !read.root_exists()? {
            return Ok(Vec::new());
        }
        row::pending_read(read.root, session)
    }

    /// Whether the upgrade has unverified items to retire or an open
    /// journal to finish. Reads neither the profile nor milestone files.
    pub(crate) fn legacy_now_pending(&self) -> Result<bool> {
        let read = self.read_context();
        if !read.root_exists()? {
            return Ok(false);
        }
        let items = self.files().now_for_write()?;
        Ok(items.iter().any(|item| item.said.is_none())
            || row::memory_view_with(read)?.open_journal)
    }

    fn read_context(&self) -> ReadContext<'s> {
        A::read_context(&self.context)
    }

    fn files(&self) -> Files<'s> {
        Files::new(self.read_context().root)
    }
}

/// Memory as a read sees it.
#[derive(Debug, Default)]
pub struct MemoryView {
    /// The profile, when there is one.
    pub profile: Option<ProfileView>,
    /// Every `now` item, in stem order.
    pub now: Vec<NowItem>,
    /// Every milestone, in stem order.
    pub milestones: Vec<Milestone>,
    /// Files that did not parse.
    pub skipped: Vec<Skipped>,
    /// A journal is open (`memory_pending`): the profile shown is the
    /// committed revision, and the files may lag it until the next write.
    pub pending: bool,
    /// The database was opened as a read-only copy.
    pub read_only_copy: bool,
    /// Format-24 `m-<n>` items the next store write archives.
    pub unmigrated: usize,
}

/// One memory file `memory show <id>` prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemoryShown {
    /// `profile`.
    Profile(ProfileView),
    /// A `now` item.
    Now(NowItem),
    /// A milestone.
    Milestone(Milestone),
    /// A `now` item or milestone whose file is gone and whose text is kept
    /// only in history, such as an unverified item the store upgrade
    /// retired.
    Archived(HistoryRow),
}

/// One profile revision, as `memory show --revision` prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRevision {
    /// Its number.
    pub number: i64,
    /// When it was committed.
    pub created: OffsetDateTime,
    /// The profile's text.
    pub content: String,
}

/// What a pass window's memory write did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryWritten {
    /// Each file written, as `memory:now/<stem>` or
    /// `memory:milestones/<stem>`.
    pub written: Vec<String>,
    /// Undated candidates kept.
    pub pending: usize,
    /// Drafts refused under the lock, by code.
    pub refused: Vec<Refusal>,
}

/// What a pass window's write does with memory
/// ([`crate::repository::Sessions::commit_window`]). The caller decides
/// which; the store runs it inside the window's transaction.
pub enum MemoryStep<F> {
    /// The window writes no memory.
    Skip,
    /// Nothing to plan, but a journal a crash left open is still applied:
    /// every pass window is a write.
    Replay,
    /// Plan with `F` against this write's rows and the files as the open
    /// journals leave them; its rows and journal commit with the record.
    Plan(F),
}

/// The memory files a write reads inside its transaction.
#[derive(Clone, Debug, Default)]
pub struct MemoryFiles {
    /// The `now` items, in stem order.
    pub now: Vec<NowItem>,
    /// The milestones, in stem order.
    pub milestones: Vec<Milestone>,
    /// `profile.md`'s text.
    pub profile: Option<String>,
}

/// `memory_not_found` for `input` under the data root `root`.
pub fn not_found(input: &str, root: &Path) -> Error {
    refusal(
        WriteRefusal::MemoryNotFound,
        format!(
            "no memory file {input} under {}; run 'scribe memory show'",
            root.join(MEMORY_DIR).display()
        ),
    )
}

/// `input` without a `now/` or `milestones/` prefix or `.md` suffix.
pub fn bare(input: &str) -> &str {
    let input = input.trim();
    let input = input
        .strip_prefix("now/")
        .or_else(|| input.strip_prefix("milestones/"))
        .unwrap_or(input);
    input.strip_suffix(RECORD_EXT).unwrap_or(input)
}
