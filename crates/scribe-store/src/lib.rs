//! Persistence: the scribe store (`scribe.db` and the memory files) and
//! everything that touches disk.
//!
//! The record shapes are this crate's `contract/` (`entry`, `tag`,
//! `session`, `proposal`, `record`, …), with no I/O, and the rules over
//! them are scribe-core's apps; this crate is the only one
//! that reads or writes the data root, so a second backend replaces this
//! crate and nothing else. `scribe-core` re-exports it as its `store`
//! module. It is split by responsibility:
//!
//! - `store/` holds the public facade, transaction coordination and export.
//! - `legacy/` handles file-store import, refusal and archive erasure.
//! - `repository/` holds the handles, queries and row mapping for each record.
//! - `codec/` converts records and bytes.
//! - `driver/` supplies the file and SQLite mechanisms.
//! - `contract/` defines the record shapes.
//!
//! The layout (docs/design/0-scribe/2_design.md §3, §15.7):
//!
//! ```text
//! <root>/config.toml                        read-only to scribe
//! <root>/scribe.db                          every record kind (SQLite, WAL)
//! <root>/memory/                            profile.md, now/, milestones/
//! <root>/audit.jsonl                     kit write-ahead audit log
//! <root>/control.json, proposals.json,      empty format stamps, so an older
//!   tags.json, marks.json, pickups.json       build refuses the store
//! <root>/locks/                             advisory locks (Codex catalog, rebuild)
//! ```
//!
//! The file store's `pre-sqlite-<date>/` and `pre-issue-<date>/` archives
//! are imported into `scribe.db` at the first write and then removed; a
//! file store whose records never moved in is refused, since this build has
//! no file decoder (2_design.md §15.7, phase 8).
//!
//! Reads take no lock and write nothing (STD-01 R31): SQLite's WAL gives a
//! reader a committed snapshot, and the CLI works on a read-only root. Every
//! load refuses state that is a link, another user's, or open to any group or
//! other mode bit (STD-05 R7–R9), and a newer format (STD-03 R10). A record
//! that does not read is refused naming it; a listing skips it and reports it
//! in [`Skipped`], so one bad record does not hide the rest (4_decisions.md,
//! "One malformed record makes its file corrupt").

#![deny(clippy::print_stderr, clippy::print_stdout)]
#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used))]

mod codec;
mod contract;
pub mod digest;
mod driver;
pub mod error;
#[cfg(any(test, feature = "test-support"))]
pub mod fixture;
mod legacy;
mod printable;
mod redact;
pub mod repository;
mod store;

/// The session shapes (the store's contracts) and the log check the store
/// applies to every record it reads or writes (`codec/log.rs`), at one path:
/// `scribe_store::session::SessionRecord`, `scribe_store::session::check_log`.
pub mod session {
    pub use crate::codec::log::{LogError, check_log};
    pub use crate::contract::session::*;
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use contract::action::Pickup;
pub(crate) use contract::entry::{
    ContentFrom, Entry, EntryFilter, EntryId, EntryStatus, Instruction, Speaker,
};
#[cfg(test)]
pub(crate) use contract::entry::{Window, WindowTurn};
pub use contract::group::number as group_number;
pub use contract::group::{
    ClaudeCapturePosition, ClaudeSeen, FormationHandoff, Group, LastGroup, NewGroup, Seat, SeatHold,
};
pub use contract::mark::{AGENT_HANDOFF, MAX_ATTEMPTS, MODEL_FAILED, MarkRecord, MarkState};
pub use contract::memory::{
    CloseOutcome, MemoryContext, Milestone, MilestoneFront, NowClosed, NowFront, NowItem, NowKind,
    Pending, PendingContext, ProfileView, Raised, Refusal, SLUG_CHARS, Stem, TEXT_CHARS,
    TITLE_CHARS,
};
pub use contract::message::{
    MessageAround, MessageCoverage, MessageFidelity, MessageListFilter, MessageMatch, MessagePage,
    MessagePageCursor, MessageReadScope, MessageRecord, MessageSearch, NewMessage, OrderCertainty,
    PassageSpan, SnapshotTurn,
};
pub use contract::proposal::{
    Admitted, CONTEXT_CHARS, CONTEXT_SENTENCES, ClosedReason, EntryCandidate,
    INSTRUCTED_SAID_PREFIX, Proposal, ProposalError, ProposalId, ProposalKind, ProposalState,
    Quote, SUBJECT_CHARS,
};
pub(crate) use contract::record::{Author, AuthorKind, Label, Project, Related, RelatedKind};
#[cfg(test)]
pub(crate) use contract::session::ShortIds;
pub(crate) use contract::session::{
    ControlState, LinkType, SessionError, SessionId, SessionRecord, SessionStatus,
};
pub use contract::tag::{
    ActionTag, CAPTURE_TEXT_CHARS, CaptureFrom, CaptureRoute, CaptureRules, FINDING_TAG, Rule,
    RuleOrigin, StoreTag, TagDef, TagError, TagTable,
};
pub(crate) use contract::{group, message, proposal, tag};
pub(crate) use cw_app::audit::FILE as AUDIT_FILE;
pub(crate) use driver::file::{
    CONFIG_FILE, CONTROL_FILE, ENTRIES_DIR, MARKS_FILE, MEMORY_DIR, PICKUPS_FILE, PROPOSALS_FILE,
    RECORD_EXT, SESSIONS_DIR, TAGS_FILE,
};
pub use driver::file::{with_package_archive, with_private_workdir};
pub use driver::sqlite::DB_FILE;
pub use error::{Error, Result, Skipped, WriteRefusal, forgotten_refusal, refusal};
pub use legacy::import::{ImportFacts, Imported};
pub use printable::output_escapes;
pub use provider::Provider;
pub use redact::{MIN_SECRET_CHARS, REDACTED_FIELDS, Redactor};
pub use repository::entry::EntryList;
pub use repository::group::ClaudeGroupCapture;
pub use repository::memory::{
    LEGACY_NOW_REASON, MILESTONES_DIR, MemoryShown, MemoryStep, MemoryView, MemoryWritten, NOW_DIR,
    PORTRAIT_FILE, PROFILE_FILE, ProfileRevision,
};
pub use repository::memory::{bare, not_found};
pub use repository::session::{
    LoadedSessions, ProfileTurn, ProfileWriter, SessionErasure, SessionForget, SessionLock,
    SessionResolver, SessionRow, SignInRefusal, Summaries, SummarySwitch, WorkerEnd, WorkerSetup,
};
pub use store::{
    ExportCounts, ExportFormat, HookRun, Running, SIGN_IN_DIR, SignIn, SignInFile, Snapshot, Store,
    Swept, Tx, WorkerLock, WorkerTurn,
};
// The entry and handoff shapes, as modules: callers name them by path
// (`scribe_store::entry::Entry`, `scribe_store::handoff::MAX_CHARS`).
pub use contract::{entry, handoff, provider, record};

#[cfg(any(test, feature = "test-support"))]
pub(crate) use contract::entry::{
    AnswerIn, Decision, ItemAnswer, ItemClosure, OpenItem, Outcome, OutcomeState,
};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use contract::record::AuthorName;

#[cfg(test)]
mod tests;
