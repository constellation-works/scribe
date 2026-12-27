//! Payloads and rendering for `scribe brief`.

use cw_cli::Mode;
use serde::Serialize;
use std::fmt::Write as _;
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::{Sink, notice};
use super::common::detail::emit_detail;
use super::common::record::Timestamp;
use super::common::table::Result;
use super::memory::MemoryBlockPayload;

/// One session in the brief.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BriefSessionPayload {
    pub(crate) id: String,
    pub(crate) project: String,
    pub(crate) title: String,
    /// What the newest handoff of a session without a record is about, one
    /// plain line; `null` for a recorded session and for a handoff with no
    /// words under `## State`.
    pub(crate) subject: Option<String>,
    /// Its last recorded activity.
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) at: Timestamp,
    /// Whether scribe holds a session record; `false` for a handoff-only session.
    pub(crate) has_record: bool,
    /// The newest active handoff entry id, or `null` when none.
    pub(crate) handoff: Option<String>,
    /// How many active handoff entries this session has.
    pub(crate) handoffs: usize,
    pub(crate) handoff_mode: Option<scribe_core::handoff::Mode>,
}

/// One open claim: an open proposal, settled by its `id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BriefClaimPayload {
    /// `p-<n>`.
    pub(crate) id: String,
    /// `candidate`, `supersedes` or `stale`.
    pub(crate) kind: &'static str,
    /// The words its line quotes: a candidate's verbatim words, or a
    /// consistency proposal's first quoted span (its reason when it has none).
    pub(crate) quote: String,
    /// A candidate's statement (its quote when it has none), or a
    /// consistency proposal's reason.
    pub(crate) statement: String,
    pub(crate) subject: Option<String>,
    /// The entry it would supersede or retire; `null` for a candidate.
    pub(crate) older: Option<String>,
    pub(crate) newer: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) opened_at: Timestamp,
}

/// The open claims under one tag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BriefClaimGroupPayload {
    pub(crate) tag: String,
    pub(crate) claims: Vec<BriefClaimPayload>,
}

/// `scribe brief`: the last sessions and the open claims
/// (docs/design/0-scribe/specs/output-contract.md). Field names are a contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BriefPayload {
    /// The memory block: `{profile, now, milestones}`.
    pub(crate) memory: MemoryBlockPayload,
    /// Warnings about the memory block (`memory_pending`, a read-only
    /// copy), each also a stderr line.
    pub(crate) warnings: Vec<String>,
    /// Why session summaries need attention; absent when they do not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) summaries_warning: Option<String>,
    /// The project whose sessions come first; `null` for none.
    pub(crate) project: Option<String>,
    /// The project's most recently opened group, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_group: Option<scribe_core::brief::LastGroup>,
    /// The last sessions: the project's first, each part newest first.
    pub(crate) sessions: Vec<BriefSessionPayload>,
    /// How many sessions without a record `sessions` leaves out because
    /// their newest handoff is older than 14 days: those of `project`, or
    /// of every project when it is `null`.
    pub(crate) hidden_handoffs: usize,
    /// How many open claims `claims` holds.
    pub(crate) claim_count: usize,
    /// Total open and answered items, including those beyond the display cap.
    pub(crate) open_item_count: usize,
    /// Open and answered items, in display order.
    pub(crate) open_items: Vec<scribe_core::brief::OpenItem>,
    /// The open claims, grouped by tag.
    pub(crate) claims: Vec<BriefClaimGroupPayload>,
    /// The brief as text, exactly as it prints and as the hook injects it.
    #[serde(skip)]
    pub(crate) text: String,
}

impl BriefPayload {
    /// The payload of `b`, whose memory block is `memory`.
    pub(crate) fn new(brief: &scribe_core::brief::Brief, memory: MemoryBlockPayload) -> Self {
        let warnings = memory.warnings.clone();
        Self {
            memory,
            warnings,
            summaries_warning: brief.warning.clone(),
            project: brief.project.as_ref().map(ToString::to_string),
            last_group: brief.last_group.clone(),
            sessions: brief
                .sessions
                .iter()
                .map(|session| BriefSessionPayload {
                    id: session.id.to_string(),
                    project: session.project.to_string(),
                    title: session.title.clone(),
                    subject: session.subject.clone(),
                    at: session.at,
                    has_record: session.has_record,
                    handoff: session.handoff.as_ref().map(ToString::to_string),
                    handoffs: session.handoffs,
                    handoff_mode: session.handoff_mode,
                })
                .collect(),
            hidden_handoffs: brief.hidden.map_or(0, |hidden| hidden.count),
            claim_count: brief.claim_count(),
            open_item_count: brief.open_items.len(),
            open_items: brief.open_items.iter().take(10).cloned().collect(),
            claims: brief
                .claims
                .iter()
                .map(|group| BriefClaimGroupPayload {
                    tag: group.tag.to_string(),
                    claims: group
                        .claims
                        .iter()
                        .map(|claim| BriefClaimPayload {
                            id: claim.id.to_string(),
                            kind: claim.kind.as_str(),
                            quote: claim.quote.clone(),
                            statement: claim.statement.clone(),
                            subject: claim.subject.clone(),
                            older: claim.older.as_ref().map(ToString::to_string),
                            newer: claim.newer.as_ref().map(ToString::to_string),
                            opened_at: claim.opened_at,
                        })
                        .collect(),
                })
                .collect(),
            text: brief.text(),
        }
    }
}

/// Render `scribe brief`, emitting its memory-block warnings to stderr first.
pub(crate) fn show<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    brief: &BriefPayload,
) -> Result {
    for warning in &brief.warnings {
        notice(sink, warning);
    }
    emit_detail(sink, now, brief, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain | Mode::Table => write!(out, "{}", brief.text),
    })
}
