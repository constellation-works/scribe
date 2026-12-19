//! Test support: a shim that keeps the tests' call syntax
//! (`store.session(id)`, `store.control()`, …) after ORB-27707 step 2c-4c
//! narrowed `Store` to its lifecycle, so their bodies stay as they were.
//! It is not API: production code reads and writes through
//! [`Store::read`] and [`Store::write`]. Compiled for tests and the
//! `test-support` feature only.
//!
//! It also holds what the store's tests share across the two crates
//! (ORB-27707 step 4b): the helpers ([`private_tempdir`], [`seed`], …) and,
//! in the modules named after the store's own, the store internals that
//! scribe-core's store tests reach. Nothing here is in a normal build's
//! public API.
#![allow(
    clippy::unwrap_used,
    reason = "test-support helpers panic on unexpected fixture setup errors"
)]
#![expect(
    clippy::disallowed_methods,
    reason = "test-support helpers stage and inspect store directories directly on disk"
)]

pub mod redact {
    //! The redaction fixtures and field lists the redactor's tests share: the
    //! store's (`tests/redact.rs`) and scribe-core's, which build the redactor
    //! from a `Config`.

    use crate::fixture::{T0, entry, session};
    use crate::proposal::{Proposal, ProposalKind, ProposalState, Quote};
    use crate::session::{SessionRecord, Term};

    pub use crate::redact::{entry_fields, proposal_fields, session_fields};

    /// A configured secret's value.
    pub const SECRET: &str = "sk-live-0123456789abcdef";

    /// A proposal with every free-text field set, so all are listed.
    pub fn proposal() -> Proposal {
        Proposal {
            id: "p-1".parse().unwrap(),
            kind: ProposalKind::Supersedes,
            older: "preferences-1".parse().unwrap(),
            candidate: Some(crate::EntryCandidate {
                tag: "preferences".parse().unwrap(),
                role: crate::Speaker::User,
                quote: String::new(),
                context: Some(String::new()),
                statement: Some(String::new()),
                subject: Some(String::new()),
                evidence: Some(String::new()),
                cite: entry("preferences-1", T0).cite.unwrap(),
                project: crate::Project::sanitized("scribe"),
                provider: crate::Label::sanitized("claude-code", "claude-code"),
                host: crate::Label::sanitized("host", "host"),
                admitted: Some(crate::Admitted {
                    trigger: String::from("I prefer"),
                    matched: String::new(),
                    criteria: Some(String::new()),
                }),
            }),
            newer: Some("preferences-2".parse().unwrap()),
            reason: String::new(),
            quotes: vec![
                Quote {
                    entry: "preferences-1".parse().unwrap(),
                    text: String::new(),
                },
                Quote {
                    entry: "preferences-2".parse().unwrap(),
                    text: String::new(),
                },
            ],
            state: ProposalState::Open,
            opened_at: T0,
            settled_at: None,
            settled_by: None,
            author: crate::record::Author::consistency(),
            updated_by: None,
            settled_author: None,
            closed_reason: None,
            instruction: Some(crate::Instruction {
                session: "s-1".parse().unwrap(),
                message: String::from("m-1"),
                at: T0,
                quote: Some(String::new()),
            }),
        }
    }

    /// A session record with one term, so the term's fields are listed.
    pub fn session_with_term() -> SessionRecord {
        let mut record = session("s-1", T0);
        record.active_change = Some(crate::session::ActiveChange {
            at: T0,
            by: crate::record::Author::user(),
            route: crate::session::ActiveRoute::Manual,
            reason: String::new(),
            cite: None,
        });
        record.terms.push(Term {
            term: String::new(),
            said: String::new(),
            message: String::from("m-1"),
        });
        record
    }

    /// An outcome with both free-text fields set, so both are listed. No
    /// stored entry holds both (each state allows one); the redactor's field
    /// list does not depend on the state.
    pub fn outcome() -> crate::Outcome {
        crate::Outcome {
            state: crate::OutcomeState::Parked,
            reason: Some(String::new()),
            task: Some(String::new()),
        }
    }

    /// Set an entry's decision and open item, with every free-text field.
    pub fn entry_records(entry: &mut crate::Entry) {
        let agent: crate::AuthorName = "0-chief".parse().unwrap();
        entry.decision = Some(crate::Decision {
            decided_by: agent.clone(),
            rationale: Some(String::new()),
            reason_quote: Some(String::new()),
            options: vec![String::new()],
            recommended: None,
            supersedes: None,
            settles: None,
        });
        entry.item = Some(crate::OpenItem {
            asked_by: agent.clone(),
            options: vec![String::new()],
            recommended: None,
            why: Some(String::new()),
            blocked: String::new(),
            answer_in: crate::AnswerIn::Any,
            answer: Some(crate::ItemAnswer {
                words: String::new(),
                session: "s-1".parse().unwrap(),
                at: T0,
                recorded_by: agent.clone(),
            }),
            closed: Some(crate::ItemClosure {
                at: T0,
                by: agent,
                decision: None,
                note: String::new(),
            }),
        });
    }
}

/// Store internals of `codec` that scribe-core's store tests reach.
pub mod codec {
    use std::path::Path;

    pub use crate::codec::{encode_entry, encode_session};

    /// The current export format stamp.
    pub const FORMAT: u32 = crate::codec::FORMAT;

    /// Encode the store's control export document.
    pub fn encode_control(path: &Path, state: &crate::ControlState) -> crate::Result<Vec<u8>> {
        crate::codec::encode_control(path, state)
    }

    /// Encode the store's proposals export document.
    pub fn encode_proposals(path: &Path, proposals: &[crate::Proposal]) -> crate::Result<Vec<u8>> {
        crate::codec::encode_proposals(path, proposals)
    }

    /// Encode the store's tags export document.
    pub fn encode_tags(path: &Path, tags: &[crate::StoreTag]) -> crate::Result<Vec<u8>> {
        crate::codec::encode_tags(path, tags)
    }

    /// Encode the store's pickups export document.
    pub fn encode_pickups(path: &Path, pickups: &[crate::Pickup]) -> crate::Result<Vec<u8>> {
        crate::codec::encode_pickups(path, pickups)
    }

    /// Encode the store's marks export document.
    pub fn encode_marks(path: &Path, marks: &[crate::MarkRecord]) -> crate::Result<Vec<u8>> {
        crate::codec::encode_marks(path, marks)
    }
}

/// Database and transaction internals that scribe-core's store tests reach.
pub mod db {
    /// Store internals of `repository::documents` that scribe-core's store tests reach.
    pub mod docs {
        pub use crate::repository::document::{put_entry, serialized};
    }

    pub use crate::driver::sqlite::schema::group::REMOVE_GROUP_CAPTURE_SCHEMA;
    pub use crate::driver::sqlite::{
        DB_FILE, db_error, execute, meta, open_new_writer, open_writer,
    };
    pub use crate::repository::memory::{memory_view, pending_read};
    pub use crate::store::tx::CRASH_BEFORE_REMOVAL;
}

/// Store internals of `memory` that scribe-core's store tests reach.
pub mod memory {
    pub use crate::repository::memory::CRASH_AFTER_COMMIT;
}

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use crate::group::Group;
use crate::message::{MessageSearch, NewMessage};
use crate::{
    ControlState, Entry, EntryFilter, EntryId, EntryList, Proposal, Redactor, Result, SessionId,
    Store,
};

/// The body of [`session_text`]'s record: every header section filled.
pub const SESSION_BODY: &str =
    "## Summary\nsum\n\n## Goals\ngoal\n\n## Outcome\nout\n\n## Next\n- one\n- two\n";

/// The records [`seed`] writes.
#[derive(Default)]
pub struct Seed {
    /// The session records.
    pub sessions: Vec<crate::SessionRecord>,
    /// The switch state.
    pub control: crate::session::ControlState,
    /// The entries.
    pub entries: Vec<crate::Entry>,
    /// The claims.
    pub claims: Vec<crate::proposal::Proposal>,
    /// The store tags.
    pub tags: Vec<crate::StoreTag>,
    /// The marks.
    pub marks: Vec<crate::MarkRecord>,
    /// The pickups.
    pub pickups: Vec<crate::Pickup>,
}

/// The store reads and writes the tests call by their pre-2c-4c names.
/// Each is one delegation to a repository.
pub trait StoreTestReads {
    /// [`crate::repository::Sessions::control`].
    fn control(&self) -> Result<ControlState>;
    /// [`crate::repository::Sessions::change_control`] in a [`Store::write`].
    fn update_control<T>(&self, change: impl FnOnce(&mut ControlState) -> T) -> Result<T>;
    /// [`crate::repository::Sessions::numbers`].
    fn session_numbers(&self) -> Result<BTreeMap<SessionId, NonZeroU64>>;
    /// [`crate::repository::Entries::get`].
    fn entry(&self, id: &EntryId) -> Result<Entry>;
    /// [`crate::repository::Entries::list`].
    fn list_entries(&self, filter: &EntryFilter) -> Result<EntryList>;
    /// [`crate::repository::Proposals::all`].
    fn proposals(&self) -> Result<Vec<Proposal>>;
    /// [`crate::repository::Groups::all`].
    fn groups(&self) -> Result<Vec<Group>>;
    /// [`crate::repository::Groups::get`].
    fn group(&self, id: &str) -> Result<Group>;
    /// [`crate::repository::Groups::search_messages`].
    fn search_group_messages(&self, group: &str, tokens: &[String]) -> Result<MessageSearch>;
    /// [`crate::repository::Messages::search`].
    fn search_messages(&self, tokens: &[String]) -> Result<MessageSearch>;
    /// [`crate::repository::Messages::put`] in a [`Store::write`].
    fn write_messages(&self, messages: &[NewMessage], redactor: &Redactor) -> Result<usize>;
}

impl StoreTestReads for Store {
    fn control(&self) -> Result<ControlState> {
        self.read().sessions().control()
    }

    fn update_control<T>(&self, change: impl FnOnce(&mut ControlState) -> T) -> Result<T> {
        self.write(|tx| tx.sessions().change_control(change))
    }

    fn session_numbers(&self) -> Result<BTreeMap<SessionId, NonZeroU64>> {
        self.read().sessions().numbers()
    }

    fn entry(&self, id: &EntryId) -> Result<Entry> {
        self.read().entries().get(id)
    }

    fn list_entries(&self, filter: &EntryFilter) -> Result<EntryList> {
        self.read().entries().list(filter)
    }

    fn proposals(&self) -> Result<Vec<Proposal>> {
        self.read().proposals().all()
    }

    fn groups(&self) -> Result<Vec<Group>> {
        self.read().groups().all()
    }

    fn group(&self, id: &str) -> Result<Group> {
        self.read().groups().get(id)
    }

    fn search_group_messages(&self, group: &str, tokens: &[String]) -> Result<MessageSearch> {
        self.read().groups().search_messages(group, tokens)
    }

    fn search_messages(&self, tokens: &[String]) -> Result<MessageSearch> {
        self.read().messages().search(tokens)
    }

    fn write_messages(&self, messages: &[NewMessage], redactor: &Redactor) -> Result<usize> {
        self.write(|tx| tx.messages().put(messages, redactor))
    }
}

/// The store's own methods its tests in scribe-core call, by their names:
/// each is one delegation to the store-private method, so those tests run
/// the same code they did inside the store. Only for tests.
pub trait StoreTestInternals {
    /// How long a write waits for the store lock (`Store::lock_wait`).
    fn lock_wait(&self) -> std::time::Duration;
    /// Group `id`. ([`crate::repository::Groups::get`]).
    fn group(&self, id: &str) -> Result<crate::group::Group>;
    /// Search `group`'s stored messages. ([`crate::repository::Groups::search_messages`]).
    fn search_group_messages(
        &self,
        group: &str,
        tokens: &[String],
    ) -> Result<crate::message::MessageSearch>;
    /// Entry `id`. (`Store::entry`).
    fn entry(&self, id: &crate::EntryId) -> Result<crate::Entry>;
    /// Every claim. (`Store::proposals`).
    fn proposals(&self) -> Result<Vec<crate::Proposal>>;
    /// The entries `filter` selects. (`Store::list_entries`).
    fn list_entries(&self, filter: &crate::EntryFilter) -> Result<crate::EntryList>;
    /// The on/off state. (`crate::repository::Sessions::control`).
    fn control(&self) -> Result<crate::ControlState>;
    /// Store typed turns. (`Messages::put`).
    fn write_messages(
        &self,
        messages: &[crate::message::NewMessage],
        redactor: &crate::Redactor,
    ) -> Result<usize>;
    /// Search the stored messages. (`Messages::search`).
    fn search_messages(&self, tokens: &[String]) -> Result<crate::message::MessageSearch>;
    /// Every session's number. (`crate::repository::Sessions::numbers`).
    fn session_numbers(
        &self,
    ) -> Result<std::collections::BTreeMap<crate::SessionId, std::num::NonZeroU64>>;
    /// Change the on/off state under the store lock.
    fn update_control<T>(&self, change: impl FnOnce(&mut crate::ControlState) -> T) -> Result<T>;
    /// Every entry, and the rows that did not read. (`Store::load_entries`).
    fn load_entries(&self) -> Result<(Vec<crate::Entry>, Vec<crate::Skipped>)>;
    /// The store's tag definitions. (`Store::store_tags`).
    fn store_tags(&self) -> Result<Vec<crate::StoreTag>>;
    /// Every pickup. (`Store::pickups`).
    fn pickups(&self) -> Result<Vec<crate::Pickup>>;
    /// Every mark. (`Store::all_marks`).
    fn all_marks(&self) -> Result<Vec<crate::MarkRecord>>;
    /// Write one entry. (`Store::write_entry`).
    fn write_entry(&self, entry: &crate::Entry, new: bool) -> Result<()>;
    /// Write the claims. (`Store::write_proposals`).
    fn write_proposals(&self, proposals: &[crate::Proposal]) -> Result<()>;
    /// Write the store tags. (`Store::write_tags`).
    fn write_tags(&self, tags: &[crate::StoreTag]) -> Result<()>;
    /// Resolve a session id or prefix. (`crate::repository::Sessions::resolve`).
    fn resolve_session(&self, input: &crate::SessionId) -> Result<crate::SessionId>;
    /// Resolve a session id or prefix, also among `extra_ids`.
    /// (`crate::repository::Sessions::resolve_or_typed_with`).
    fn resolve_session_or_typed_with(
        &self,
        input: &crate::SessionId,
        extra_ids: &[String],
    ) -> Result<crate::SessionId>;
    /// Resolve the session references in `related`, also among `extra_ids`.
    /// (`crate::repository::Sessions::resolve_relateds_with`).
    fn resolve_relateds_with(
        &self,
        related: &[crate::Related],
        extra_ids: &[String],
    ) -> Result<Vec<crate::Related>>;
    /// The entries written from one prompt of `session`. (`Store::entries_from_prompt`).
    fn entries_from_prompt(
        &self,
        session: &crate::SessionId,
        prompt_sha256: &str,
    ) -> Result<Vec<crate::Entry>>;
    /// Erase the stored messages `keys` name. (`Messages::forget_messages`).
    fn forget_messages(&self, keys: &[(crate::SessionId, String)]) -> Result<usize>;
    /// Create `dir` owner-only, or check it is. (`driver::file::prepare_dir`).
    fn prepare_dir(&self, dir: &std::path::Path) -> Result<()>;
    /// The marks of `session`. (`Store::marks`).
    fn marks(&self, session: &crate::SessionId) -> Result<Vec<crate::MarkRecord>>;
    /// The memory files and their revisions.
    fn memory_view(&self) -> Result<crate::MemoryView>;
    /// Every retained history row of a removed `now` item or milestone.
    fn memory_archive(&self) -> Result<Vec<crate::repository::HistoryRow>>;
    /// One memory file by name.
    fn memory_file(&self, input: &str) -> Result<crate::MemoryShown>;
    /// Profile revision `n`.
    fn profile_revision(&self, count: i64) -> Result<crate::ProfileRevision>;
    /// The memory context a pass of `session` reads.
    fn memory_context(
        &self,
        session: &crate::SessionId,
    ) -> Result<(Vec<crate::MemoryContext>, Vec<crate::PendingContext>)>;
    /// Every session record. (`crate::repository::Sessions::loaded`).
    fn load_sessions(&self) -> Result<crate::LoadedSessions>;
    /// Run a pass window's memory step outside a session write.
    fn write_window_memory<F>(
        &self,
        step: crate::MemoryStep<F>,
        now: time::OffsetDateTime,
    ) -> Result<crate::MemoryWritten>
    where
        F: FnOnce(
            &crate::repository::MemoryRows<'_>,
            &crate::repository::MemoryFiles,
        ) -> Result<(crate::repository::MemoryCommit, crate::MemoryWritten)>;
    /// A store write's connection (`Store::with_conn`).
    fn with_conn<T>(
        &self,
        operation: impl FnOnce(&crate::driver::sqlite::Conn, &std::path::Path) -> Result<T>,
    ) -> Result<T>;
}

impl StoreTestInternals for Store {
    fn lock_wait(&self) -> std::time::Duration {
        self.lock_wait()
    }

    fn group(&self, id: &str) -> Result<crate::group::Group> {
        self.read().groups().get(id)
    }

    fn search_group_messages(
        &self,
        group: &str,
        tokens: &[String],
    ) -> Result<crate::message::MessageSearch> {
        self.read().groups().search_messages(group, tokens)
    }

    fn entry(&self, id: &crate::EntryId) -> Result<crate::Entry> {
        self.read().entries().get(id)
    }

    fn proposals(&self) -> Result<Vec<crate::Proposal>> {
        self.read().proposals().all()
    }

    fn list_entries(&self, filter: &crate::EntryFilter) -> Result<crate::EntryList> {
        self.read().entries().list(filter)
    }

    fn control(&self) -> Result<crate::ControlState> {
        self.read().sessions().control()
    }

    fn write_messages(
        &self,
        messages: &[crate::message::NewMessage],
        redactor: &crate::Redactor,
    ) -> Result<usize> {
        self.write(|tx| tx.messages().put(messages, redactor))
    }

    fn search_messages(&self, tokens: &[String]) -> Result<crate::message::MessageSearch> {
        self.read().messages().search(tokens)
    }

    fn session_numbers(
        &self,
    ) -> Result<std::collections::BTreeMap<crate::SessionId, std::num::NonZeroU64>> {
        self.read().sessions().numbers()
    }

    fn update_control<T>(&self, change: impl FnOnce(&mut crate::ControlState) -> T) -> Result<T> {
        self.write(|tx| tx.sessions().change_control(change))
    }

    fn load_entries(&self) -> Result<(Vec<crate::Entry>, Vec<crate::Skipped>)> {
        self.read().entries().all()
    }

    fn store_tags(&self) -> Result<Vec<crate::StoreTag>> {
        self.read().tags().all()
    }

    fn pickups(&self) -> Result<Vec<crate::Pickup>> {
        self.read().pickups().all()
    }

    fn all_marks(&self) -> Result<Vec<crate::MarkRecord>> {
        self.read().marks().all()
    }

    fn write_entry(&self, entry: &crate::Entry, new: bool) -> Result<()> {
        self.write(|tx| tx.entries().put(entry, new))
    }

    fn write_proposals(&self, proposals: &[crate::Proposal]) -> Result<()> {
        self.write(|tx| tx.proposals().put_all(proposals))
    }

    fn write_tags(&self, tags: &[crate::StoreTag]) -> Result<()> {
        self.write(|tx| tx.tags().put_all(tags))
    }

    fn resolve_session(&self, input: &crate::SessionId) -> Result<crate::SessionId> {
        self.read().sessions().resolve(input)
    }

    fn resolve_session_or_typed_with(
        &self,
        input: &crate::SessionId,
        extra_ids: &[String],
    ) -> Result<crate::SessionId> {
        self.read()
            .sessions()
            .resolve_or_typed_with(input, extra_ids)
    }

    fn resolve_relateds_with(
        &self,
        related: &[crate::Related],
        extra_ids: &[String],
    ) -> Result<Vec<crate::Related>> {
        self.read()
            .sessions()
            .resolve_relateds_with(related, extra_ids)
    }

    fn entries_from_prompt(
        &self,
        session: &crate::SessionId,
        prompt_sha256: &str,
    ) -> Result<Vec<crate::Entry>> {
        self.read().entries().from_prompt(session, prompt_sha256)
    }

    fn forget_messages(&self, keys: &[(crate::SessionId, String)]) -> Result<usize> {
        // Outside a write, a forget on a store with no database deletes nothing
        // and creates none; the write below would create the database.
        if keys.is_empty()
            || !crate::driver::sqlite::database_exists(self.root(), self.lock_wait())?
        {
            return Ok(0);
        }
        self.write(|tx| tx.messages().forget_messages(keys))
    }

    fn prepare_dir(&self, dir: &std::path::Path) -> Result<()> {
        crate::driver::file::prepare_dir(dir)
    }

    fn marks(&self, session: &crate::SessionId) -> Result<Vec<crate::MarkRecord>> {
        self.read().marks().of_session(session)
    }

    fn memory_view(&self) -> Result<crate::MemoryView> {
        self.read().memory().view()
    }

    fn memory_archive(&self) -> Result<Vec<crate::repository::HistoryRow>> {
        self.read().memory().archive()
    }

    fn memory_file(&self, input: &str) -> Result<crate::MemoryShown> {
        self.read().memory().file(input)
    }

    fn profile_revision(&self, revision: i64) -> Result<crate::ProfileRevision> {
        self.read().memory().profile_revision(revision)
    }

    fn memory_context(
        &self,
        session: &crate::SessionId,
    ) -> Result<(Vec<crate::MemoryContext>, Vec<crate::PendingContext>)> {
        self.read().memory().context(session, |_| true)
    }

    fn load_sessions(&self) -> Result<crate::LoadedSessions> {
        self.read().sessions().loaded()
    }

    fn write_window_memory<F>(
        &self,
        step: crate::MemoryStep<F>,
        now: time::OffsetDateTime,
    ) -> Result<crate::MemoryWritten>
    where
        F: FnOnce(
            &crate::repository::MemoryRows<'_>,
            &crate::repository::MemoryFiles,
        ) -> Result<(crate::repository::MemoryCommit, crate::MemoryWritten)>,
    {
        use crate::driver::file;
        use crate::driver::sqlite::{DB_FILE, open_writer};
        use crate::repository::stamp;
        use crate::store::tx::request_after_commit;

        let root = self.root();
        file::prepare_dir(root)?;
        file::prepare_subdir(&root.join(crate::MEMORY_DIR))?;
        let written = {
            let conn = open_writer(root, self.lock_wait())?;
            let path = root.join(DB_FILE);
            let handle = self.write_context(&conn, &path).memory();
            handle.write_window_for_test(step, now)?
        };
        stamp::stamp_format(root, request_after_commit)?;
        Ok(written)
    }

    fn with_conn<T>(
        &self,
        operation: impl FnOnce(&crate::driver::sqlite::Conn, &std::path::Path) -> Result<T>,
    ) -> Result<T> {
        Store::with_conn(self, operation)
    }
}

/// A temporary directory that is owner-only whatever the umask, as a store
/// directory must be (STD-05 R9). `tempfile` leaves the mode to the umask.
pub fn private_tempdir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    dir
}

/// Whether any file under `root` (`scribe.db` and its WAL included) holds
/// `needle`: what a forget or a redaction must leave nowhere.
pub fn on_disk(root: &std::path::Path, needle: &str) -> bool {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for item in std::fs::read_dir(&dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if std::fs::read(&path)
                .unwrap()
                .windows(needle.len())
                .any(|bytes| bytes == needle.as_bytes())
            {
                return true;
            }
        }
    }
    false
}

/// A store at `root` (created owner-only if missing) holding `seed`'s
/// records as `scribe.db` rows, written through a store write as the
/// commands write them: every kind lives in the database, as in a store
/// any write since phase 8 left.
pub fn seed(root: &std::path::Path, seed: &Seed) -> super::Store {
    use crate::driver::sqlite;
    if !root.exists() {
        std::fs::create_dir(root).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    let store = super::Store::open(root);
    store
        .with_conn(|conn, path| {
            let fail = |error| sqlite::db_error("seed", path, error);
            for record in &seed.sessions {
                crate::repository::session::put_record(conn, path, record)?;
            }
            let before = crate::session::ControlState::default();
            crate::repository::session::put_control(conn, path, &before, &seed.control)?;
            for entry in &seed.entries {
                crate::repository::document::put_entry(conn, path, entry, true, fail)?;
            }
            crate::repository::document::put_claims(conn, path, &[], &seed.claims, fail)?;
            crate::repository::document::put_tags(conn, path, &seed.tags, fail)?;
            crate::repository::document::put_marks(conn, path, &seed.marks, fail)?;
            crate::repository::document::put_pickups(conn, path, &seed.pickups, fail)?;
            Ok(())
        })
        .unwrap();
    store
}

/// A valid entry file for `preferences-1`, with `extra` frontmatter lines
/// inserted before the closing `---`.
pub fn entry_text(extra: &str) -> String {
    format!(
        "---
format: 1
kind: entry
id: preferences-1
tag: preferences
status: active
project: scribe
topics: [ci]
related: [\"repo:scribe\"]
provider: claude-code
host: host
created: 2026-11-01T10:00:00Z
updated: 2026-11-01T10:00:00Z
said: \"#scribe preferences: run the gate\"
content_from: {{kind: instruction}}
cite: {{session: s-1, message: null, at: 2026-11-01T10:00:00Z, \
      prompt_sha256: \"{sha}\", line: 1, cwd: /work}}
superseded_by: null
review_after: null
{extra}---
run the gate before every push
",
        sha = "0".repeat(64)
    )
}

/// A valid session record for `s-1`, started in November 2026.
pub fn session_text(front_extra: &str, body: &str) -> String {
    format!(
        "---
format: 1
kind: session
id: s-1
status: open
project: scribe
topics: []
related: []
terms: [{{term: level 4, said: \"graduate to level 4\", message: m-1}}]
provider: claude-code
host: host
created: 2026-11-01T10:00:00Z
updated: 2026-11-01T10:00:00Z
title: a session
cwd: /work
started: 2026-11-01T09:00:00Z
on_since: 2026-11-01T09:00:00Z
scribed_through: null
passes: 1
next_open: 0
{front_extra}---
{body}"
    )
}
