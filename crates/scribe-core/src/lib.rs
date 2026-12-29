//! The scribe store as a library: the use cases behind every `scribe`
//! command, over the `scribe-store` crate.
//!
//! The binary (`crates/scribe`) is this crate's only consumer, and the
//! root and facade re-exports a production build makes public are the ones
//! it names:
//!
//! - [`app`]: one module per command family (`entry`, `session`, `group`,
//!   `memory`, …), each with its commands, inputs and outcomes. An app's
//!   rules (its `rule` module) are crate-private; the binary reaches the
//!   ones it renders through the app's `mod.rs` or a root facade.
//! - [`composition`]: running a command through the audit guard and settling
//!   its outcome after output ([`after_output`]).
//! - The root facades [`action`], [`annotation`], [`brief`], [`group`],
//!   [`handoff`], [`memory`], [`message`], [`search`] and [`voice`], and the
//!   re-exports [`activity`] and [`shell_word`] with its printed-command
//!   helpers. They keep the paths the binary names, each listing by name what
//!   it renders for one concern, so the binary does not depend on which app or
//!   crate defines an item.
//! - [`repository`]: a shim for the one repository shape the binary renders,
//!   the history row. The other repository types and the store's transaction
//!   and lock handles are not public.
//! - The root record and store shapes the binary names ([`Entry`],
//!   [`SessionRecord`], [`Proposal`], [`Project`], …) and the crate's typed
//!   [`Error`].
//!
//! The `test-support` feature adds what only tests name: the facades
//! `capture`, `control`, `models` and `text`, the `testing` module, the
//! `*Verbs` traits, a few items of `annotation`, `brief`, `group` and
//! `search`, and root shapes such as `Store` and `Redactor`. Everything else
//! (the consistency, instruction and pass rules, the transcript readers, the
//! quote check, the rule validators, the configuration and the runtime) is
//! crate-private.
//!
//! It never parses arguments, never touches the terminal and never decides
//! where data lives: the caller resolves the data directory and hands it to
//! [`composition::Context`] (STD-02 R3). Anything another surface (the hooks, the
//! Orbit backend) needs to see the same records belongs here, not in the CLI
//! crate.

// Library code never prints; diagnostics go through `tracing` (STD-02 R15).
#![deny(clippy::print_stderr, clippy::print_stdout)]
// Unit tests use unwrap/expect for fixture setup; production call sites remain linted.
#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used))]

// Tests moved from the binary name the crate `scribe_core`, as they did there.
#[cfg(test)]
extern crate self as scribe_core;

/// The action shapes `scribe entry` renders: the pickup (the store's
/// contracts) and its state (`app/entry`).
pub mod action {
    pub use crate::app::entry::rule::ActionState;
    #[cfg(test)]
    pub use crate::app::entry::rule::{CANCEL_WINDOW, STUCK_AFTER, quote_found, state, stuck};
    #[cfg(test)]
    pub use crate::app::tag::rule::tag_counts;
    pub use crate::store::Pickup;
}

/// The mark record `scribe entry mark` renders (the store's contracts). With
/// `test-support`, also its state, for the binary's renderer fixtures.
pub mod annotation {
    pub use scribe_store::MarkRecord;
    #[cfg(test)]
    pub use scribe_tools::marker::marks;

    #[cfg(any(test, feature = "test-support"))]
    pub use scribe_store::MarkState;
}

pub mod app;
pub mod composition;

/// The session-start page the binary renders (`scribe brief` and the
/// session-start hook): its shapes, its limits and the claim review cues
/// (`app/brief`). With `test-support`, also the page builder and the
/// derived-data notice the binary's tests check.
pub mod brief {
    pub use crate::app::brief::rule::{
        Brief, DEFAULT_SESSIONS, LastGroup, MAX_SESSIONS, OpenItem, review_cue, review_proposals,
    };

    #[cfg(any(test, feature = "test-support"))]
    pub use crate::app::brief::rule::{DERIVED_DATA_NOTICE, build};
}

/// `capture` at its old path: the marker scanning and the settling-line
/// parser (`scribe_tools::marker`), a typed turn and its prompt hashes
/// (`app/hook`), and the origin guard and hashes it re-exported.
///
/// Public only with `test-support`, for the binary's tests.
#[cfg(any(test, feature = "test-support"))]
pub mod capture {
    pub use crate::app::hook::rule::{Turn, prompt_hashes};
    pub use scribe_store::digest::{bytes_sha256, prompt_sha256};
    pub use scribe_tools::marker::*;
    pub use scribe_tools::origin::{
        OriginClaims, PromptClaims, agent_originated, present_value, prompt_agent_originated,
    };
}

pub(crate) mod config;

/// The settling and approval rules, at the path they had in the domain:
/// settling and approval (`app/proposal`) and the outcome every verb reports
/// (`app/entry`).
///
/// Compiled for this crate's own tests only; nothing in production names
/// this path.
#[cfg(test)]
pub(crate) mod consistency {
    pub use crate::app::entry::rule::{SettleRefusal, Settled};
    pub use crate::app::proposal::rule::*;
}

/// `control` at its old path: the `/scribe` line's parser
/// (`scribe_tools::marker::control`) and the switch transitions
/// (`app/session`).
///
/// Public only with `test-support`, for the binary's tests.
#[cfg(any(test, feature = "test-support"))]
pub mod control {
    pub use crate::app::session::rule::control::*;
    pub use scribe_tools::marker::control::*;
}

/// The group record `scribe group` renders (the store's contracts). With
/// `test-support`, also a member's seat, for the binary's renderer fixtures.
pub mod group {
    #[cfg(test)]
    pub use crate::app::group::rule::{
        GroupAddition, GroupCloser, GroupConsent, JoinGroup, SeatStart, automatic_seat,
    };
    #[cfg(test)]
    pub use scribe_store::NewGroup;
    pub use scribe_store::{FormationHandoff, Group};

    #[cfg(any(test, feature = "test-support"))]
    pub use scribe_store::Seat;
}

/// The handoff mode the binary parses and renders (the store's contracts).
pub mod handoff {
    #[cfg(test)]
    pub use crate::app::entry::rule::handoff::{
        HandoffError, HandoffSessionError, check, check_related, for_session, is_handoff,
        session_refs_changed,
    };
    #[cfg(test)]
    pub use scribe_store::handoff::MAX_CHARS;
    pub use scribe_store::handoff::Mode;
}

/// `instruction` at its old path: the instruction check (`app/entry`) and
/// what a member's Claude capture has seen (the store's contracts).
///
/// Compiled for this crate's own tests only; nothing in production names
/// this path.
#[cfg(test)]
pub(crate) mod instruction {
    pub use crate::app::entry::rule::instruction::*;
    pub use scribe_store::ClaudeSeen;
}

/// The memory shapes the binary renders (the store's contracts), with the
/// memory app's block selection and fixed limits (`app/memory`).
pub mod memory {
    pub use crate::app::memory::rule::{
        MAX_PENDING, MAX_PER_PASS, MILESTONE_LINES, NOW_KEEP_DAYS, NOW_SHOWN_DAYS, USER_SAYS,
        newest_milestones, shown_now,
    };
    pub use scribe_store::{Milestone, NowItem, ProfileView, Raised};
    // `memory::profile`: the binary names only its limit; the moved rule tests
    // call the whole module.
    #[cfg(test)]
    pub use crate::app::memory::rule::profile;
    #[cfg(not(test))]
    pub use crate::app::memory::rule::profile_limits as profile;
    #[cfg(test)]
    pub use crate::app::memory::rule::{
        CheckReport, Checked, Draft, ElementKind, Guard, PassChange, block, check, drafts, expired,
        plan, route_next, settles, work_reference,
    };
    #[cfg(test)]
    pub use scribe_store::{CloseOutcome, NowClosed, NowKind, Pending, Refusal};
}

/// The new-message shape the hooks build (the store's contracts).
pub mod message {
    #[cfg(test)]
    pub use crate::app::entry::rule::message::{keeps, typed_text};
    #[cfg(test)]
    pub use crate::app::session::rule::message::window;
    pub use scribe_store::{MessageFidelity, NewMessage};
    #[cfg(test)]
    pub use scribe_store::{MessageMatch, MessageSearch};
}

/// Pure request and answer shapes used by Orbit activities.
///
/// Public only with `test-support`, for the binary's tests.
#[cfg(any(test, feature = "test-support"))]
pub mod models {
    pub use crate::app::group::CloseEvidence;
    pub use scribe_tools::memory_refresh::{
        HEADINGS, PROFILE_CHARS, PROFILE_SCHEMA, ProfileAnswer, ProfileMilestoneAnswer,
        ProfileSession,
    };
    pub use scribe_tools::session_distill::*;
}

/// `pass` at its old path: the session pass (`app/session`), its claim
/// checks (`app/proposal`, re-exported by the pass) and its window
/// (`scribe_tools::window`).
///
/// Compiled for this crate's own tests only; nothing in production names
/// this path.
#[cfg(test)]
pub(crate) mod pass {
    pub use crate::app::session::rule::pass::*;
    pub use crate::config::SEGMENT_WINDOWS;
    pub use scribe_tools::session_distill::SEGMENT_CHARS;
    pub use scribe_tools::window::*;
}

/// `proposal` at its old path: the proposal shapes (the store's contracts)
/// and the proposal app's rules over them (`app/proposal`).
pub(crate) mod proposal {
    #[cfg(test)]
    pub use crate::app::proposal::rule::proposal::{CandidateEntry, close_retired_tag_candidates};
    pub use crate::app::proposal::rule::proposal::{
        ProposalChange, ProposalFilter, context_stands_alone,
    };
    pub use scribe_store::{
        Admitted, CONTEXT_CHARS, CONTEXT_SENTENCES, ClosedReason, EntryCandidate, Proposal,
        ProposalError, ProposalId, ProposalKind, ProposalState, Quote, SUBJECT_CHARS,
    };
}

/// `record` at its old path: the shared record metadata (the store's
/// contracts) and the list patch (`app/tag`).
pub(crate) mod record {
    pub use crate::app::tag::rule::patch;
    #[cfg(test)]
    pub use scribe_store::record::nullable_date;
    pub use scribe_store::record::{
        Author, AuthorKind, AuthorName, DateRange, Label, Listing, Project, RecordError, Related,
        RelatedKind, Role, Topic, Topics, is_kebab, parse_day,
    };
}

pub(crate) mod runtime;

/// The `scribe search` query and hit shapes the binary parses and renders
/// (`app/search`). With `test-support`, also the ranking itself, for this
/// crate's paraphrase evaluation.
pub mod search {
    pub use crate::app::search::rule::{DEFAULT_LIMIT, Hit, RecordKind, SearchQuery};

    #[cfg(any(test, feature = "test-support"))]
    pub use crate::app::search::rule::{Corpus, search};
}

/// `session` at its old path: the session shapes and the store's log check
/// (`scribe_store::session`), the cadence (`config`), and the session
/// records' rules (`app/session`).
pub(crate) mod session {
    pub use crate::app::session::rule::session::{Child, tree_order, tree_parent};
    #[cfg(test)]
    pub use crate::app::session::rule::session::{check_link, children};
    pub use crate::config::Cadence;
    #[cfg(test)]
    pub use scribe_store::session::check_log;
    pub use scribe_store::session::{
        ControlState, LinkError, LinkType, PassFailure, ProfileTurn, ProfileWriter, Segment,
        SegmentOrigin, SegmentState, SessionControl, SessionFilter, SessionId, SessionLink,
        SessionOrder, SessionRecord, SessionStatus, ShortIds, Summaries, SummarySwitch, Term,
        Unread, WorkerSetup,
    };
}

pub(crate) mod tag {
    pub use crate::app::entry::rule::MAX_FINDINGS_PER_SESSION;
    #[cfg(test)]
    pub use crate::app::tag::rule::tag::summarize;
    pub use crate::app::tag::rule::tag::{TagPatch, TagSummary};
    pub use scribe_store::{
        ActionTag, CAPTURE_TEXT_CHARS, CaptureFrom, CaptureRoute, CaptureRules, FINDING_TAG, Rule,
        RuleOrigin, StoreTag, TagDef, TagError, TagTable,
    };
}

/// `text` at its old path: the text primitives (`scribe_tools::text`) and
/// the hashes (`scribe_store::digest`).
///
/// Public only with `test-support`, for the binary's tests.
#[cfg(any(test, feature = "test-support"))]
pub mod text {
    pub use scribe_store::digest::{bytes_sha256, prompt_sha256};
    pub use scribe_tools::text::*;
}

/// The voiced lines the binary renders: the entry half
/// (`app::entry::rule::voice`) and the configured name (`config::voice`).
pub mod voice {
    pub use crate::app::entry::rule::voice::{
        INSTRUCTION_YOURS, agent_stated_whose, captured_whose, day, instructed_line_with_time,
        outcome_text, stated_whose_for, words_label,
    };
    pub use crate::config::voice::UserName;
    #[cfg(test)]
    pub use crate::config::voice::{ModelUse, Voice};
}

/// The one repository shape the binary renders: the history row of an
/// archived memory item. The rest of the store's repositories stay private
/// to this crate.
pub mod repository {
    pub use crate::store::repository::HistoryRow;
}

/// Test support: the store's ([`scribe_store::testing`]), and a shim for
/// the reads whose view an app derives (ORB-27921 step 5), so the tests'
/// call syntax (`store.session(id)`, `store.list_tags()`, …) stays as it
/// was. It is not API. Compiled for tests and the `test-support` feature
/// only.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use crate::app::session;
    use crate::app::tag::{self, ConfigReads};
    use crate::store::SignInFile;
    use crate::{
        Config, Result, SessionFilter, SessionId, SessionList, SessionView, Store, TagDef, TagList,
    };

    pub use scribe_store::testing::*;

    /// The reads the tests call by their store names whose view an app now
    /// derives. Each is one call to that app's read.
    pub trait ViewTestReads {
        /// [`crate::app::session::session_view`].
        fn session(&self, id: &SessionId) -> Result<SessionView>;
        /// [`crate::app::session::list_sessions`], unscoped.
        fn list_sessions(&self, filter: &SessionFilter) -> Result<SessionList>;
        /// [`crate::app::tag::list_tags`].
        fn list_tags(&self) -> Result<TagList>;
        /// [`ConfigReads::config`].
        fn config(&self) -> Result<Config>;
        /// [`ConfigReads::definition`].
        fn tag_definition(&self, word: &str) -> Result<(TagDef, &'static str)>;
    }

    impl ViewTestReads for Store {
        fn session(&self, id: &SessionId) -> Result<SessionView> {
            session::session_view(&self.read(), id)
        }

        fn list_sessions(&self, filter: &SessionFilter) -> Result<SessionList> {
            session::list_sessions(&self.read(), filter, None)
        }

        fn list_tags(&self) -> Result<TagList> {
            tag::list_tags(&self.read())
        }

        fn config(&self) -> Result<Config> {
            self.read().tags().config()
        }

        fn tag_definition(&self, word: &str) -> Result<(TagDef, &'static str)> {
            self.read().tags().definition(word)
        }
    }

    /// Have `ctx` take Scribe's own sign-in from its file now, as the host
    /// of a worker does when the worker begins: for a test's substitute
    /// host, which has no sign-in of its own to hand over.
    pub fn take_own_sign_in(ctx: &crate::composition::Context) {
        if let Some(secret) = ctx
            .store()
            .claude_sign_in()
            .ok()
            .and_then(SignInFile::secret)
        {
            ctx.mask_also(crate::composition::OWN_SIGN_IN, &secret);
        }
    }
}

pub(crate) use app::entry::rule::handoff::{HandoffError, HandoffSessionError};
pub(crate) use app::entry::rule::{check_reason, check_unsettled_item};
pub use app::session::rule::activity;
pub(crate) use app::session::{SessionList, SessionView};
pub use app::tag::TagList;
pub(crate) use app::tag::rule::{check_agent_author, check_description};
pub use composition::after_output;
pub(crate) use config::{Config, unresolved_redact_env};
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use entry::{AgentEntry, ItemAnswer};
pub use entry::{
    AnswerIn, Cite, ContentFrom, Decision, Entry, EntryFilter, EntryId, EntryPatch, EntryStatus,
    Instruction, ItemState, OpenItem, Outcome, Speaker, TagName, Window,
};
pub(crate) use entry::{ItemClosure, OutcomeState};
pub use error::Error;
pub(crate) use error::{Result, WriteRefusal};
pub use proposal::{
    Admitted, ClosedReason, EntryCandidate, Proposal, ProposalFilter, ProposalId, ProposalKind,
    ProposalState, Quote,
};
pub(crate) use proposal::{
    CONTEXT_CHARS, CONTEXT_SENTENCES, ProposalChange, ProposalError, SUBJECT_CHARS,
    context_stands_alone,
};
pub use provider::Provider;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use record::Topics;
pub use record::{
    Author, AuthorKind, AuthorName, DateRange, Label, Project, RecordError, Related, Role, Topic,
    parse_day,
};
pub(crate) use record::{Listing, RelatedKind};
pub use runtime::error::CommandError;
#[cfg(not(test))]
pub(crate) use scribe_store as store;
pub(crate) use scribe_store::entry;
pub(crate) use scribe_store::error;
pub(crate) use scribe_store::handoff::HANDOFF_TAG;
pub(crate) use scribe_store::provider;
pub(crate) use scribe_tools::origin;
pub(crate) use scribe_tools::text::claim;
pub(crate) use scribe_tools::text::trigger;
pub(crate) use scribe_tools::text::verbatim;
pub use scribe_tools::text::{output_escapes, printf_word, replay_word, shell_word};
pub(crate) use scribe_tools::transcript;
pub(crate) use session::{Cadence, ControlState, LinkError};
pub use session::{
    Child, PassFailure, Segment, SessionControl, SessionFilter, SessionId, SessionOrder,
    SessionRecord, SessionStatus, ShortIds, Term, tree_order, tree_parent,
};
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use session::{LinkType, SegmentOrigin, SegmentState, SessionLink};
#[cfg(test)]
pub(crate) use store::MIN_SECRET_CHARS;
pub(crate) use store::{
    ClaudeCapturePosition, ClaudeGroupCapture, EntryList, ExportCounts, ImportFacts, Imported,
    MILESTONES_DIR, MemoryStep, MemoryWritten, NOW_DIR, ProfileRevision, SessionForget, Snapshot,
    Tx,
};
pub use store::{DB_FILE, ExportFormat, MemoryShown, MemoryView, Skipped};
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use store::{Redactor, Store};
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use tag::TagTable;
pub use tag::{CaptureRoute, Rule, RuleOrigin, StoreTag, TagDef, TagPatch, TagSummary};
pub(crate) use tag::{FINDING_TAG, MAX_FINDINGS_PER_SESSION, TagError};
pub(crate) use transcript::codex;

// Root shapes and traits only the tests name from outside.
#[cfg(any(test, feature = "test-support"))]
pub use app::entry::EntryVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::entry::PickupVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::group::GroupVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::mark::MarkVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::memory::MemoryVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::proposal::ProposalVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::session::SessionVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::session::{ClaimsWritten, PassVerbs};
#[cfg(any(test, feature = "test-support"))]
pub use app::tag::TagVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use entry::{AgentEntry, ItemAnswer};
#[cfg(any(test, feature = "test-support"))]
pub use record::Topics;
#[cfg(any(test, feature = "test-support"))]
pub use session::{LinkType, SegmentOrigin, SegmentState, SessionLink};
#[cfg(any(test, feature = "test-support"))]
pub use store::{Redactor, Store};
#[cfg(any(test, feature = "test-support"))]
pub use tag::TagTable;

// The store tests that call the use cases live here (`tests/store/`), and
// name the store internals they reach by the paths they had inside it; the
// internals come from `scribe_store::testing`.
#[cfg(test)]
mod store {
    pub(crate) use crate::tests::store as tests;
    pub(crate) use scribe_store::testing::{codec, db, memory};
    pub use scribe_store::*;
    // Use-case types that left the store (ORB-27921 step 4), at the paths
    // the store tests name them by.
    pub(crate) use crate::app::mark::{MarkChange, MarkKey};
    pub(crate) use crate::app::session::PassWrite;
}

#[cfg(test)]
mod tests;
