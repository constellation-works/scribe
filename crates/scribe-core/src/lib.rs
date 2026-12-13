//! The scribe store as a library.
//!
//! This crate is the domain, split by responsibility so it can grow:
//!
//! - business logic with no I/O: entries ([`Entry`], [`EntryId`],
//!   [`TagName`], [`Cite`]) in `entry`; the tag table ([`TagTable`]) in
//!   `tag`; session records, the on/off state and the due rule
//!   ([`SessionRecord`], its log of [`Segment`]s, [`ControlState`],
//!   [`Cadence`]) in `session`; whether a session is still current and who
//!   cataloged it in [`activity`];
//!   proposals ([`Proposal`]) in `proposal`; the session brief, the last
//!   sessions, the open items and their claim review cues, in [`brief`]; the shared metadata
//!   ([`Project`], [`Topic`], [`Related`], [`Author`]) in `record`; `config.toml`
//!   ([`Config`]) in `config`; parsing a typed turn into `#scribe`
//!   instructions and an action entry's transcript window in [`capture`];
//!   action entries' cancel window, pickups and stuck count in [`action`];
//!   `/scribe on|off|status` and the switch
//!   transitions in [`control`]; a session pass, from transcript to record,
//!   in [`pass`]; the consistency routine's candidates and checks and the
//!   settling verbs (`approve`, `reject`, `retire`, `forget`) in
//!   [`consistency`]; reading a Claude Code transcript in [`transcript`]; the
//!   quote check in [`verbatim`]; the check of an instruction Daniel typed
//!   for an agent's write (word lists, freshness, interactive entry points)
//!   in [`instruction`]; and the Orbit activity shapes in [`models`];
//! - persistence in `store`, the `scribe-store` crate: the file-backed
//!   [`Store`], its formats, the audit log (cw-app) and the
//!   filesystem mechanisms, and nothing else;
//! - the crate's typed [`Error`].
//!
//! It never parses arguments, never touches the terminal and never decides
//! where data lives: the caller resolves the data directory and hands it to
//! [`Store::open`] (STD-02 R3). Anything another surface (the hooks, the
//! Orbit backend) needs to see the same records belongs here, not in the CLI
//! crate.

// Library code never prints; diagnostics go through `tracing` (STD-02 R15).
#![deny(clippy::print_stderr, clippy::print_stdout)]
// Unit tests use unwrap/expect for fixture setup; production call sites remain linted.
#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used))]

// Tests moved from the binary name the crate `scribe_core`, as they did there.
#[cfg(test)]
extern crate self as scribe_core;

/// Action entries at the path they had in the domain: the pickup shape
/// (the store's contracts), the cancel window, state, stuck count and
/// quote check (`app/entry`), and the per-tag counts (`app/tag`).
pub mod action {
    pub use crate::app::entry::rule::{
        ActionState, CANCEL_WINDOW, STUCK_AFTER, quote_found, state, stuck,
    };
    pub use crate::app::tag::rule::tag_counts;
    pub use crate::store::Pickup;
}

/// `annotation` at its old path: the marker scanning (the domain's
/// `capture`, now `scribe_tools::marker`), the mark shapes (the store's
/// contracts) and the refusal of a marker (`app/mark`).
pub mod annotation {
    pub use crate::app::mark::rule::{CheckRefusal, record_tag_refusal};
    pub use scribe_store::{AGENT_HANDOFF, MAX_ATTEMPTS, MODEL_FAILED, MarkRecord, MarkState};
    pub use scribe_tools::marker::{MAX_MARKS, Mark, MarkProblem, marks, turn_marks};
}

pub mod app;
pub mod composition;

/// `capture` at its old path: the marker scanning and the settling-line
/// parser (`scribe_tools::marker`), a typed turn and its prompt hashes
/// (`app/hook`), and the origin guard and hashes it re-exported.
pub mod capture {
    pub use crate::app::hook::rule::{Turn, prompt_hashes};
    pub use scribe_store::digest::{bytes_sha256, prompt_sha256};
    pub use scribe_tools::marker::*;
    pub use scribe_tools::origin::{
        OriginClaims, PromptClaims, agent_originated, present_value, prompt_agent_originated,
    };
}

pub(crate) mod config;

/// The consistency rules and the settling verbs, at the path they had in
/// the domain: the stale step (`app/consistency`), settling and approval
/// (`app/proposal`) and `forget` with the outcome every verb reports
/// (`app/entry`).
pub mod consistency {
    pub use crate::app::consistency::rule::*;
    pub use crate::app::entry::rule::{SettleRefusal, Settled, forget};
    pub use crate::app::proposal::rule::*;
}

/// `control` at its old path: the `/scribe` line's parser
/// (`scribe_tools::marker::control`) and the switch transitions
/// (`app/session`).
pub mod control {
    pub use crate::app::session::rule::control::*;
    pub use scribe_tools::marker::control::*;
}

/// `group` at its old path: the group shapes (the store's contracts), the
/// group app's requests, outcomes and consent (`app/group`), and the
/// membership of an entry (`app/entry`).
pub mod group {
    pub use crate::app::entry::rule::entry_belongs;
    pub use crate::app::group::rule::{
        Added, GroupAdded, GroupAddition, GroupCloser, GroupConsent, JoinGroup, OpenedGroup,
        SeatStart, automatic_seat,
    };
    pub use crate::models::CloseEvidence;
    pub use scribe_store::{Group, NewGroup, Seat, SeatHold};
}

/// `handoff` at its old path: the handoff record's shape (the store's
/// contracts) and the checks a handoff write must pass (`app/entry`).
pub mod handoff {
    pub use crate::app::entry::rule::handoff::*;
    pub use scribe_store::handoff::*;
}

/// `instruction` at its old path: the instruction check (`app/entry`) and
/// what a member's Claude capture has seen (the store's contracts).
pub mod instruction {
    pub use crate::app::entry::rule::instruction::*;
    pub use scribe_store::ClaudeSeen;
}

/// `memory` at its old path: the memory shapes (the store's contracts) and
/// the memory app's checks, planning, block and profile (`app/memory`).
pub mod memory {
    pub use crate::app::memory::rule::*;
    pub use scribe_store::{
        CloseOutcome, Milestone, MilestoneFront, NowClosed, NowFront, NowItem, NowKind, Pending,
        ProfileView, Raised, Refusal, SLUG_CHARS, Stem, TEXT_CHARS, TITLE_CHARS,
    };
}

/// `message` at its old path: the message shapes (the store's contracts),
/// which typed turns are kept (`app/entry`) and a pass window's messages
/// (`app/session`).
pub mod message {
    pub use crate::app::entry::rule::message::{keeps, typed_text, typed_turn};
    pub use crate::app::session::rule::message::window;
    pub use scribe_store::{MessageMatch, MessageSearch, NewMessage};
}

/// Pure request and answer shapes used by Orbit activities.
pub mod models {
    pub use scribe_tools::group_close::CloseEvidence;
    pub use scribe_tools::memory_refresh::{
        HEADINGS, PROFILE_CHARS, ProfileAnswer, ProfileMilestoneAnswer, ProfileSession,
    };
    pub use scribe_tools::session_distill::*;
}

/// `pass` at its old path: the session pass (`app/session`), its claim
/// checks (`app/proposal`, re-exported by the pass) and its window
/// (`scribe_tools::window`).
pub mod pass {
    pub use crate::app::session::rule::pass::*;
    pub use scribe_tools::window::*;
}

/// `proposal` at its old path: the proposal shapes (the store's contracts)
/// and the proposal app's rules over them (`app/proposal`).
pub(crate) mod proposal {
    pub use crate::app::proposal::rule::proposal::*;
    pub use scribe_store::{
        Admitted, CONTEXT_CHARS, CONTEXT_SENTENCES, ClosedReason, EntryCandidate, Proposal,
        ProposalError, ProposalId, ProposalKind, ProposalState, Quote, SUBJECT_CHARS,
    };
}

/// `record` at its old path: the shared record metadata (the store's
/// contracts) and the list patch (`app/tag`).
pub(crate) mod record {
    pub use crate::app::tag::rule::patch;
    pub use scribe_store::record::*;
}

pub(crate) mod runtime;

/// `session` at its old path: the session shapes and the store's log check
/// (`scribe_store::session`), the cadence (`config`), and the session
/// records' rules (`app/session`).
pub(crate) mod session {
    pub use crate::app::session::rule::session::*;
    pub use crate::config::Cadence;
    pub use scribe_store::session::*;
}

pub(crate) mod tag {
    pub use crate::app::entry::rule::MAX_FINDINGS_PER_SESSION;
    pub use crate::app::tag::rule::tag::*;
    pub use scribe_store::{
        ActionTag, CAPTURE_TEXT_CHARS, CaptureFrom, CaptureRoute, CaptureRules, FINDING_TAG, Rule,
        RuleOrigin, StoreTag, TagDef, TagError, TagTable,
    };
}

/// `text` at its old path: the text primitives (`scribe_tools::text`) and
/// the hashes (`scribe_store::digest`).
pub mod text {
    pub use scribe_store::digest::{bytes_sha256, prompt_sha256};
    pub use scribe_tools::text::*;
}

pub mod voice {
    //! Compat path: the prompt half is `config::voice`, the entry half
    //! `app::entry::rule::voice`.

    pub use crate::app::entry::rule::voice::*;
    pub use crate::config::voice::*;
}

/// Test support: the store's ([`scribe_store::testing`]), and a shim for
/// the reads whose view an app derives (ORB-27921 step 5), so the tests'
/// call syntax (`store.session(id)`, `store.list_tags()`, …) stays as it
/// was. It is not API. Compiled for tests and the `test-support` feature
/// only.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use crate::app::tag::ConfigReads;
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
            crate::app::session::session_view(&self.read(), id)
        }

        fn list_sessions(&self, filter: &SessionFilter) -> Result<SessionList> {
            crate::app::session::list_sessions(&self.read(), filter, None)
        }

        fn list_tags(&self) -> Result<TagList> {
            crate::app::tag::list_tags(&self.read())
        }

        fn config(&self) -> Result<Config> {
            self.read().tags().config()
        }

        fn tag_definition(&self, word: &str) -> Result<(TagDef, &'static str)> {
            self.read().tags().definition(word)
        }
    }
}

pub use app::brief::rule as brief;
pub use app::entry::rule::{
    check_content, check_handoff_related, check_reason, check_unsettled_item,
};
pub use app::search::rule as search;
pub use app::session::rule::activity;
pub use app::session::{SessionList, SessionView};
pub use app::tag::TagList;
pub use app::tag::rule::{check_agent_author, check_description};
pub use composition::after_output;
pub use config::{Config, ConfigError, SessionsConfig, unresolved_redact_env};
pub use entry::{
    AgentEntry, AnswerIn, Cite, ContentFrom, Decision, Entry, EntryError, EntryFilter, EntryId,
    EntryPatch, EntryStatus, Instruction, InvalidAnswerIn, InvalidItemState, ItemAnswer,
    ItemClosure, ItemState, NewEntry, OpenItem, Outcome, OutcomeState, Speaker, TagName, Window,
    WindowTurn,
};
pub use error::{Error, Result, WriteRefusal};
pub use handoff::{HANDOFF_TAG, HandoffError, HandoffSessionError};
pub use proposal::{
    Admitted, CONTEXT_CHARS, CONTEXT_SENTENCES, ClosedReason, EntryCandidate, Proposal,
    ProposalChange, ProposalError, ProposalFilter, ProposalId, ProposalKind, ProposalState, Quote,
    SUBJECT_CHARS, close_retired_tag_candidates, context_stands_alone,
};
pub use provider::Provider;
pub use record::{
    Author, AuthorKind, AuthorName, DateRange, Label, Listing, Project, RecordError, Related,
    RelatedKind, Topic, Topics, parse_day,
};
pub use runtime::audit::{Audit, AuditMeta, AuditSubject};
pub use runtime::error::CommandError;
#[cfg(not(test))]
pub(crate) use scribe_store as store;
pub(crate) use scribe_store::entry;
pub(crate) use scribe_store::error;
pub(crate) use scribe_store::provider;
pub use scribe_tools::origin;
pub(crate) use scribe_tools::text::claim;
pub use scribe_tools::text::trigger;
pub use scribe_tools::text::verbatim;
pub use scribe_tools::transcript;
pub use session::{
    Cadence, Child, ControlState, HEADER_SECTIONS, LOG_SECTION, LinkError, LinkType, LogError,
    PassFailure, SEGMENT_HEADING_CHARS, SHORT_ID_MIN, Segment, SegmentOrigin, SegmentState,
    SessionControl, SessionError, SessionFilter, SessionId, SessionLink, SessionOrder,
    SessionRecord, SessionStatus, ShortIds, Term, check_link, check_log, children, tree_order,
    tree_parent,
};
pub use store::repository;
pub use store::{
    ClaudeCapturePosition, ClaudeGroupCapture, DB_FILE, EntryList, ExportCounts, ExportFormat,
    ImportFacts, Imported, MILESTONES_DIR, MIN_SECRET_CHARS, MemoryShown, MemoryStep, MemoryView,
    MemoryWritten, NOW_DIR, PROFILE_FILE, ProfileRevision, REDACTED_FIELDS, Redactor,
    SessionForget, SessionLock, SessionRow, Skipped, Snapshot, Store, Tx,
};
pub use tag::{
    ActionTag, CAPTURE_TEXT_CHARS, CaptureFrom, CaptureRoute, CaptureRules, FINDING_TAG,
    MAX_FINDINGS_PER_SESSION, Rule, RuleOrigin, StoreTag, TagDef, TagError, TagPatch, TagSummary,
    TagTable,
};
pub use transcript::codex;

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
pub use app::session::RebuildVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::session::SessionVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use app::session::{ClaimsWritten, PassVerbs};
#[cfg(any(test, feature = "test-support"))]
pub use app::tag::TagVerbs;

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
