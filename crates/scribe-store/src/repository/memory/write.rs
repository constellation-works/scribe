//! Memory writes and after-commit journal recovery.

use std::path::Path;
use std::time::Instant;
use time::OffsetDateTime;

#[cfg(any(test, feature = "test-support"))]
use super::PORTRAIT_FILE;
use super::file::sha256;
use super::row::{self, Journal, Writer};
use super::{
    FileOp, HistoryRow, LEGACY_NOW_REASON, MILESTONES_DIR, Memory, MemoryCommit, MemoryFiles,
    MemoryStep, MemoryWritten, NOW_DIR, PROFILE_FILE, Revision,
};
use crate::codec;
use crate::driver::sqlite::{Conn, scope};
use crate::repository::ReadWrite;
use crate::{Milestone, NowItem, Pending, RECORD_EXT, Result, SessionId, Stem};

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests: fail the next memory write after its journal commits and
    /// before any file is touched, as a crash there would.
    pub static CRASH_AFTER_COMMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Memory<'_, ReadWrite> {
    /// Replace `memory/portrait.md` with `text` in the write under way.
    /// The file is written whole, at once after commit, using the memory
    /// journal for recovery. The product no longer calls this; it remains
    /// so a pre-trim journal still recovers and closed journals still drop
    /// the file's text.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    #[cfg(any(test, feature = "test-support"))]
    pub fn replace_portrait(&self, text: &str) -> Result<()> {
        let mut writer = Writer::new(self.context.conn, self.context.read.root);
        let commit = MemoryCommit {
            ops: vec![FileOp {
                path: PORTRAIT_FILE.to_owned(),
                content: Some(text.to_owned()),
            }],
            ..MemoryCommit::default()
        };
        self.commit_memory(&mut writer, &commit, OffsetDateTime::now_utc())?;
        self.context.stamp()
    }

    /// One memory write in the write under way: `operation` reads the rows
    /// and the files as the open journals leave them and returns what to
    /// commit, which is journaled, and applied to the files once the write
    /// commits.
    ///
    /// # Errors
    ///
    /// `operation`'s error, and the store's write errors.
    pub fn commit<T>(
        &self,
        now: OffsetDateTime,
        operation: impl FnOnce(&MemoryRows<'_>, &MemoryFiles) -> Result<(MemoryCommit, T)>,
    ) -> Result<(T, MemoryJournal)> {
        let mut writer = Writer::new(self.context.conn, self.context.read.root);
        let files = self.prepare_memory(&mut writer)?;
        let dir = self.files().dir();
        let (commit, out) = operation(
            &MemoryRows {
                writer: &writer,
                dir: &dir,
            },
            &files,
        )?;
        let journal = self.commit_memory(&mut writer, &commit, now)?;
        self.context.stamp()?;
        Ok((out, MemoryJournal(journal)))
    }

    /// Plan the memory part of a session window on the write's connection.
    pub(in crate::repository) fn plan_window<F>(
        &self,
        step: MemoryStep<F>,
    ) -> Result<(MemoryCommit, MemoryWritten)>
    where
        F: FnOnce(&MemoryRows<'_>, &MemoryFiles) -> Result<(MemoryCommit, MemoryWritten)>,
    {
        if matches!(step, MemoryStep::Skip) {
            return Ok((MemoryCommit::default(), MemoryWritten::default()));
        }
        let mut writer = Writer::new(self.context.conn, self.context.read.root);
        self.window_memory(&mut writer, step)
    }

    /// Stage memory rows and return whether a journal needs to be applied.
    pub(in crate::repository) fn stage_window(
        &self,
        conn: &Conn,
        started: Instant,
        commit: &MemoryCommit,
        now: OffsetDateTime,
    ) -> Result<bool> {
        let (journal, _) = row::stage(conn, self.context.path, started, commit, now)?;
        Ok(journal.is_some())
    }

    /// Remove every item `session` is a source of, and its raised and closed
    /// marks from the rest. An item keeps only its last writer's title, text
    /// and quote, and no field says which source that was, so an item the
    /// session shared with others goes too: none of its words can stay.
    /// The existing journal keeps the file changes in step with the audit.
    pub(crate) fn erase_session(&self, session: &SessionId, now: OffsetDateTime) -> Result<bool> {
        let mut writer = Writer::new(self.context.conn, self.context.read.root);
        let mut files = self.files_after_journals(&mut writer)?;
        let mut commit = MemoryCommit::default();
        let dir = self.files().dir();
        for item in &mut files.now {
            let had_source = item.sources.contains(session);
            let was_raised = item
                .raised
                .as_ref()
                .is_some_and(|raised| &raised.session == session);
            let was_closed = item
                .closed
                .as_ref()
                .is_some_and(|closed| &closed.session == session);
            if had_source || was_raised || was_closed {
                item.sources.retain(|id| id != session);
                if was_raised {
                    item.raised = None;
                }
                if was_closed {
                    item.closed = None;
                }
                let path = dir.join(NOW_DIR).join(format!("{}.md", item.stem));
                commit.ops.push(if had_source {
                    remove_op(NOW_DIR, &item.stem)
                } else {
                    now_op(&path, item)?
                });
            }
        }
        for item in &files.milestones {
            if item.sources.contains(session) {
                commit.ops.push(remove_op(MILESTONES_DIR, &item.stem));
            }
        }
        let changed = writer.forget_session(session)?;
        let journal = self.commit_memory(&mut writer, &commit, now)?;
        let scrubbed = writer.scrub_journal(journal.as_ref(), |op| {
            let (Some(content), Some(stem)) = (&op.content, op.path.strip_suffix(RECORD_EXT))
            else {
                return Ok(false);
            };
            let path = self.files().op_path(&op.path)?;
            if let Some(stem) = stem.strip_prefix("now/") {
                let item = codec::decode_now(&path, content.as_bytes(), stem)?;
                return Ok(item.sources.contains(session)
                    || item
                        .raised
                        .as_ref()
                        .is_some_and(|raised| &raised.session == session)
                    || item
                        .closed
                        .as_ref()
                        .is_some_and(|closed| &closed.session == session));
            }
            if let Some(stem) = stem.strip_prefix("milestones/") {
                return Ok(codec::decode_milestone(&path, content.as_bytes(), stem)?
                    .sources
                    .contains(session));
            }
            if stem.starts_with("m-") {
                return Ok(content.contains(session.as_str()));
            }
            Ok(false)
        })?;
        Ok(changed || scrubbed || journal.is_some())
    }

    /// Discard every copy of the files `journal` removed from the journals,
    /// closed ones included, keeping its own removal, and truncate the log
    /// once the write commits.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn scrub_copies(&self, journal: &MemoryJournal) -> Result<()> {
        let writer = Writer::new(self.context.conn, self.context.read.root);
        writer.scrub_journal(journal.0.as_ref(), |_| Ok(false))?;
        scope::Scope::truncate_later(self.context.read.root);
        Ok(())
    }

    /// Retire all unverified items in the current transaction's one journal.
    /// Lay any earlier journal over the files first so an interrupted
    /// removal cannot create a second history row or removal journal.
    pub(crate) fn archive_legacy_now(
        &self,
        now: OffsetDateTime,
        known_names: impl FnOnce() -> Result<Vec<String>>,
    ) -> Result<usize> {
        let mut writer = Writer::new(self.context.conn, self.context.read.root);
        let mut files = MemoryFiles {
            now: self.files().now_for_write()?,
            ..MemoryFiles::default()
        };
        let open = writer.open_journals()?;
        if !open.is_empty() {
            self.context.journals();
        }
        for op in open.iter().flat_map(|journal| &journal.ops) {
            if op.path.starts_with("now/") {
                self.files().overlay(&mut files, op)?;
            }
        }
        let mut legacy = files
            .now
            .into_iter()
            .filter(|item| item.said.is_none())
            .peekable();
        if legacy.peek().is_none() {
            return Ok(0);
        }
        let mut commit = MemoryCommit::default();
        let names = name_words(&known_names()?);
        for item in legacy {
            let text = format!("{}\n{}", item.title, item.text);
            commit.history.push(HistoryRow {
                item: item.stem.to_string(),
                kind: String::from("now"),
                text: replace_names(&text, &names),
                sources: item.sources.iter().map(ToString::to_string).collect(),
                removed_at: now,
                reason: Some(LEGACY_NOW_REASON.to_owned()),
            });
            commit.ops.push(remove_op(NOW_DIR, &item.stem));
        }
        let count = commit.history.len();
        self.commit_memory(&mut writer, &commit, now)?;
        self.context.stamp()?;
        Ok(count)
    }

    /// After a commit, apply and close every open journal in a new write.
    pub(crate) fn replay_open(&self) -> Result<()> {
        self.files().prepare()?;
        let mut writer = Writer::new(self.context.conn, self.context.read.root);
        self.replay(&mut writer)?;
        Ok(())
    }

    /// Run a pass window's memory step without a session write.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn write_window_for_test<F>(
        &self,
        step: MemoryStep<F>,
        now: OffsetDateTime,
    ) -> Result<MemoryWritten>
    where
        F: FnOnce(&MemoryRows<'_>, &MemoryFiles) -> Result<(MemoryCommit, MemoryWritten)>,
    {
        let mut writer = Writer::new(self.context.conn, self.context.read.root);
        let (commit, written) = self.window_memory(&mut writer, step)?;
        self.commit_memory(&mut writer, &commit, now)?;
        Ok(written)
    }

    /// A pass window's memory step under the lock the caller holds, after
    /// any open journal is replayed: `Plan` runs the caller's planner
    /// against this write's rows and the current files. The pass commits
    /// the returned rows and journal in its own transaction, with the
    /// record.
    fn window_memory<F>(
        &self,
        writer: &mut Writer<'_>,
        step: MemoryStep<F>,
    ) -> Result<(MemoryCommit, MemoryWritten)>
    where
        F: FnOnce(&MemoryRows<'_>, &MemoryFiles) -> Result<(MemoryCommit, MemoryWritten)>,
    {
        let plan = match step {
            MemoryStep::Skip => return Ok((MemoryCommit::default(), MemoryWritten::default())),
            MemoryStep::Replay => {
                if !writer.open_journals()?.is_empty() && !self.context.journals() {
                    self.files().prepare()?;
                    self.replay(writer)?;
                }
                return Ok((MemoryCommit::default(), MemoryWritten::default()));
            }
            MemoryStep::Plan(plan) => plan,
        };
        let dir = self.files().dir();
        let files = self.prepare_memory(writer)?;
        plan(
            &MemoryRows {
                writer: &*writer,
                dir: &dir,
            },
            &files,
        )
    }

    /// Apply a committed journal's file operations, then close it: after
    /// the write's commit when one is under way, so a rollback never leaves
    /// files the database does not record.
    fn finish_journal(&self, writer: &mut Writer<'_>, journal: Option<&Journal>) -> Result<()> {
        let Some(journal) = journal else {
            return Ok(());
        };
        if self.context.journals() {
            return Ok(());
        }
        crash_after_commit(self.context.read.root)?;
        let sha = self.files().apply_ops(&journal.ops)?;
        writer.close(journal, sha.as_deref())
    }

    /// Replay every open journal: apply its operations, then close it.
    fn replay(&self, writer: &mut Writer<'_>) -> Result<usize> {
        let open = writer.open_journals()?;
        for journal in &open {
            let sha = self.files().apply_ops(&journal.ops)?;
            writer.close(journal, sha.as_deref())?;
        }
        Ok(open.len())
    }

    /// Commit `commit`, apply its file operations and close its journal.
    /// Nothing for an empty commit.
    fn commit_memory(
        &self,
        writer: &mut Writer<'_>,
        commit: &MemoryCommit,
        now: OffsetDateTime,
    ) -> Result<Option<Journal>> {
        if commit.is_empty() {
            return Ok(None);
        }
        let journal = writer.commit(commit, now)?;
        self.finish_journal(writer, journal.as_ref())?;
        Ok(journal)
    }

    /// Prepare the directory and read the files as the open journals leave
    /// them, including journals from earlier steps of the same command.
    fn prepare_memory(&self, writer: &mut Writer<'_>) -> Result<MemoryFiles> {
        self.files().prepare()?;
        self.files_after_journals(writer)
    }

    /// The memory files as the open journals leave them: inside a write,
    /// the files on disk with every open journal's operations laid over
    /// them in order, and the journals applied once the write commits, so
    /// a rollback never leaves a file the database does not record. With no
    /// write under way, the journals are replayed now.
    fn files_after_journals(&self, writer: &mut Writer<'_>) -> Result<MemoryFiles> {
        let open = writer.open_journals()?;
        if open.is_empty() || !self.context.journals() {
            self.replay(writer)?;
            return self.files().files_for_write();
        }
        let mut files = self.files().files_for_write()?;
        for op in open.iter().flat_map(|journal| &journal.ops) {
            self.files().overlay(&mut files, op)?;
        }
        Ok(files)
    }
}

/// A committed memory write's journal ([`crate::repository::Memory::commit`]).
#[derive(Debug)]
pub struct MemoryJournal(Option<Journal>);

impl MemoryJournal {
    /// The profile revision the write committed, if any.
    #[must_use]
    pub fn revision(&self) -> Option<i64> {
        self.0.as_ref().and_then(|journal| journal.revision)
    }
}

/// The rows a memory write reads, and the file operations it stages
/// ([`crate::repository::Memory::commit`]).
pub struct MemoryRows<'w> {
    writer: &'w Writer<'w>,
    dir: &'w Path,
}

impl MemoryRows<'_> {
    /// The newest profile revision and the newest whose journal closed.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn revisions(&self) -> Result<(Option<Revision>, Option<Revision>)> {
        self.writer.revisions()
    }

    /// Profile revision `n`.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn revision(&self, count: i64) -> Result<Option<Revision>> {
        self.writer.revision(count)
    }

    /// The profile job's cursor: the last session read, by time and id.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn cursor(&self) -> Result<Option<(OffsetDateTime, String)>> {
        self.writer.cursor()
    }

    /// Each session's pass signal.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn signals(&self) -> Result<std::collections::BTreeMap<String, i64>> {
        self.writer.signals()
    }

    /// A session's stored user text.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn user_text(&self, session: &str) -> Result<String> {
        self.writer.user_text(session)
    }

    /// `session`'s pending (undated) candidates.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn pending(&self, session: &SessionId) -> Result<Vec<Pending>> {
        self.writer.pending(session)
    }

    /// The history rows of these kinds.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn history(&self, kinds: &[&str]) -> Result<Vec<HistoryRow>> {
        self.writer.history(kinds)
    }

    /// The operation that writes `item`'s `now` file.
    ///
    /// # Errors
    ///
    /// An item that does not encode.
    pub fn now_op(&self, item: &NowItem) -> Result<FileOp> {
        now_op(self.dir, item)
    }

    /// The operation that writes `item`'s milestone file.
    ///
    /// # Errors
    ///
    /// An item that does not encode.
    pub fn milestone_op(&self, item: &Milestone) -> Result<FileOp> {
        milestone_op(self.dir, item)
    }

    /// The operation that removes the `now` file `stem`.
    #[must_use]
    pub fn remove_now(&self, stem: &Stem) -> FileOp {
        remove_op(NOW_DIR, stem)
    }

    /// The operation that removes the milestone file `stem`.
    #[must_use]
    pub fn remove_milestone(&self, stem: &Stem) -> FileOp {
        remove_op(MILESTONES_DIR, stem)
    }

    /// The operation that writes `profile.md`.
    #[must_use]
    pub fn profile_op(&self, text: &str) -> FileOp {
        FileOp {
            path: PROFILE_FILE.to_owned(),
            content: Some(text.to_owned()),
        }
    }

    /// The sha256 the journal records for a profile file with `text`.
    #[must_use]
    pub fn digest(&self, text: &str) -> String {
        sha256(text)
    }
}

/// Tests: the crash [`CRASH_AFTER_COMMIT`] injects, once.
#[allow(
    clippy::unnecessary_wraps,
    unused_variables,
    reason = "returns Err only when test crash injection is compiled in"
)]
pub(crate) fn crash_after_commit(root: &Path) -> Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if CRASH_AFTER_COMMIT.with(|crash_after_commit| crash_after_commit.replace(false)) {
        return Err(crate::Error::io(
            "apply the memory journal in",
            root.join(crate::MEMORY_DIR),
            std::io::Error::other("a crash injected by a test"),
        ));
    }
    Ok(())
}

fn now_op(path: &Path, item: &NowItem) -> Result<FileOp> {
    Ok(FileOp {
        path: format!("{NOW_DIR}/{}{RECORD_EXT}", item.stem),
        content: Some(codec::encode_now(path, item)?),
    })
}

fn milestone_op(path: &Path, item: &Milestone) -> Result<FileOp> {
    Ok(FileOp {
        path: format!("{MILESTONES_DIR}/{}{RECORD_EXT}", item.stem),
        content: Some(codec::encode_milestone(path, item)?),
    })
}

fn remove_op(dir: &str, stem: &Stem) -> FileOp {
    FileOp {
        path: format!("{dir}/{stem}{RECORD_EXT}"),
        content: None,
    }
}

fn is_name_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn name_words(names: &[String]) -> std::collections::BTreeSet<String> {
    names
        .iter()
        .flat_map(|name| name.split(|ch| !is_name_word(ch)))
        .filter(|word| word.chars().filter(|ch| ch.is_alphabetic()).count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

fn replace_names(text: &str, names: &std::collections::BTreeSet<String>) -> String {
    let mut out = String::with_capacity(text.len());
    for span in text.split_inclusive(|ch| !is_name_word(ch)) {
        let word = span.trim_end_matches(|ch| !is_name_word(ch));
        if names.contains(&word.to_lowercase()) {
            out.push_str("the user");
            out.push_str(&span[word.len()..]);
        } else {
            out.push_str(span);
        }
    }
    out
}
