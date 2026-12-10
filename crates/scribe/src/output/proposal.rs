//! Payloads and rendering for `scribe proposal`.

use cw_cli::{Column, Mode, Role};
use scribe_core::{Proposal, Quote, ShortIds};
use serde::Serialize;
use std::fmt::{self, Write as _};
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::Sink;
use super::common::detail::{Detail, emit_wrapped_detail, field};
use super::common::record::{
    AuthorPayload, CitePayload, InstructionPayload, Timestamp, WarningPayload, admitted, envelope,
};
use super::common::table::{
    Cell, Clock, Result, cut, left, list_timestamp, one_line, plain_line, shown_id, table,
};

/// The label an older claim's statement carries where a context would be
/// (2_design.md §15.3).
const OLDER_CLAIM: &str = "older claim";

/// Where `REASON` sits in [`proposal_columns`].
const PROPOSAL_REASON_COLUMN: usize = 6;

/// A verbatim span a proposal rests on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct QuotePayload {
    pub(crate) entry: String,
    pub(crate) text: String,
}

impl From<&Quote> for QuotePayload {
    fn from(quote: &Quote) -> Self {
        Self {
            entry: quote.entry.to_string(),
            text: quote.text.clone(),
        }
    }
}

/// One proposal as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProposalPayload {
    pub(crate) candidate: Option<scribe_core::EntryCandidate>,
    pub(crate) id: String,
    /// `supersedes`, `stale` or `candidate`.
    pub(crate) kind: &'static str,
    pub(crate) older: String,
    pub(crate) newer: Option<String>,
    /// Model text.
    pub(crate) reason: String,
    pub(crate) quotes: Vec<QuotePayload>,
    /// `open`, `approved` or `rejected`.
    pub(crate) state: &'static str,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) opened_at: Timestamp,
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) settled_at: Option<Timestamp>,
    pub(crate) settled_by: Option<CitePayload>,
    /// Who opened it.
    pub(crate) author: AuthorPayload,
    /// Who settled it; `null` while open.
    pub(crate) settled_author: Option<AuthorPayload>,
    pub(crate) updated_by: Option<AuthorPayload>,
    /// Why scribe closed it without the user (`tag_retired`, `instructed`); `null` otherwise.
    pub(crate) closed_reason: Option<&'static str>,
    /// The user's checked instruction that settled this candidate; `null` otherwise.
    pub(crate) instruction: Option<InstructionPayload>,
}

impl From<&Proposal> for ProposalPayload {
    fn from(proposal: &Proposal) -> Self {
        Self {
            candidate: proposal.candidate.clone(),
            id: proposal.id.to_string(),
            kind: proposal.kind.as_str(),
            older: proposal.older.to_string(),
            newer: proposal.newer.as_ref().map(ToString::to_string),
            reason: proposal.reason.clone(),
            quotes: proposal.quotes.iter().map(QuotePayload::from).collect(),
            state: proposal.state.as_str(),
            opened_at: proposal.opened_at,
            settled_at: proposal.settled_at,
            settled_by: proposal.settled_by.as_ref().map(CitePayload::from),
            author: AuthorPayload::from(&proposal.author),
            settled_author: proposal.settled_author.as_ref().map(AuthorPayload::from),
            updated_by: proposal.updated_by.as_ref().map(AuthorPayload::from),
            closed_reason: proposal
                .closed_reason
                .map(scribe_core::ClosedReason::as_str),
            instruction: proposal.instruction.as_ref().map(InstructionPayload::from),
        }
    }
}

/// Render a `proposal list` result.
pub(crate) fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    items: &[ProposalPayload],
    total: usize,
    warnings: &[WarningPayload],
) -> Result {
    let json = envelope("proposals", items, total, warnings);
    let mode = sink.terminal().mode();
    sink.emit(&json, |_| {
        let rows = items
            .iter()
            .flat_map(|payload| proposal_rows(payload, mode, now, shorts))
            .collect();
        table(mode, proposal_columns(), rows)
    })
}

/// Render a single proposal (`proposal show` and proposal write verbs).
pub(crate) fn show<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    proposal: &ProposalPayload,
) -> Result {
    emit_wrapped_detail(sink, now, proposal, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => writeln!(
            out,
            "{}",
            plain_line(&proposal_row(proposal, Mode::Plain, now, shorts))
        ),
        Mode::Table => proposal_detail(out, proposal),
    })
}

/// What a claim says, for the outputs (2_design.md §15.3):
/// its context paragraph, or an older claim's one-line statement labelled
/// [`OLDER_CLAIM`]; `None` for a claim opened before statements.
fn claim_context(candidate: &scribe_core::EntryCandidate) -> Option<String> {
    match (&candidate.context, &candidate.statement) {
        (Some(context), _) => Some(context.clone()),
        (None, Some(statement)) => Some(format!("{OLDER_CLAIM}: {statement}")),
        (None, None) => None,
    }
}

fn proposal_columns() -> Vec<Column> {
    vec![
        left("ID"),
        left("KIND").optional(3),
        left("STATE"),
        left("OLDER"),
        left("NEWER").optional(2),
        left("OPENED"),
        cut("REASON"),
        cut("ADMITTED").optional(0),
        left("CLOSED REASON").optional(1),
    ]
}

/// A proposal's rows: one, and for a candidate carrying scribe's
/// context (or an older claim's statement), in the table, a second under it holding the user's
/// quote in
/// the `REASON` column (2_design.md §11.1).
fn proposal_rows(
    payload: &ProposalPayload,
    mode: Mode,
    now: OffsetDateTime,
    shorts: &ShortIds,
) -> Vec<Vec<Cell>> {
    let mut rows = vec![proposal_row(payload, mode, now, shorts)];
    if mode == Mode::Table
        && let Some(quote) = stated_candidate_quote(payload)
    {
        let mut under: Vec<Cell> = proposal_columns()
            .iter()
            .map(|_| Cell::plain(String::new()))
            .collect();
        if let Some(cell) = under.get_mut(PROPOSAL_REASON_COLUMN) {
            *cell = Cell {
                text: quote,
                role: Role::Muted,
            };
        }
        rows.push(under);
    }
    if mode == Mode::Table
        && let Some(line) = settled_line(payload, None, Some(Clock(now)))
    {
        let mut under: Vec<Cell> = proposal_columns()
            .iter()
            .map(|_| Cell::plain(String::new()))
            .collect();
        if let Some(cell) = under.get_mut(PROPOSAL_REASON_COLUMN) {
            *cell = Cell {
                text: line,
                role: Role::Muted,
            };
        }
        rows.push(under);
    }
    rows
}

/// `The user's words: "<quote>"` (or the assistant's) for a candidate
/// carrying scribe's context or an older claim's statement.
fn stated_candidate_quote(payload: &ProposalPayload) -> Option<String> {
    let candidate = payload.candidate.as_ref()?;
    candidate.stated()?;
    Some(format!(
        "{} \"{}\"",
        scribe_core::voice::words_label(&scribe_core::voice::UserName::default(), candidate.role),
        one_line(&candidate.quote)
    ))
}

/// A proposal's line. A candidate carrying scribe's context shows the
/// context (an older claim its labelled statement) as its reason; the plain
/// line adds the speaker's quote after it, where the table puts it on the
/// row under.
fn proposal_row(
    payload: &ProposalPayload,
    mode: Mode,
    now: OffsetDateTime,
    shorts: &ShortIds,
) -> Vec<Cell> {
    let reason = match (
        payload.candidate.as_ref().and_then(claim_context),
        stated_candidate_quote(payload),
    ) {
        (Some(context), Some(quote)) if mode != Mode::Table => {
            format!("{} | {quote}", one_line(&context))
        }
        (Some(context), _) => one_line(&context),
        (None, _) => one_line(&payload.reason),
    };
    // The plain line carries the instruction after the reason, where the
    // table puts it on a row under (2_design.md §12.3).
    let reason = match settled_line(payload, (mode == Mode::Plain).then_some(shorts), None) {
        Some(line) if mode != Mode::Table => format!("{reason} | {line}"),
        _ => reason,
    };
    vec![
        Cell::plain(payload.id.clone()),
        Cell::plain(payload.kind),
        Cell {
            text: payload.state.to_owned(),
            role: if payload.state == "open" {
                Role::Warn
            } else {
                Role::Muted
            },
        },
        Cell::plain(payload.older.clone()),
        Cell::plain(payload.newer.clone().unwrap_or_else(|| String::from("-"))),
        Cell::plain(list_timestamp(payload.opened_at, mode, now)),
        Cell::plain(reason),
        Cell::plain(
            payload
                .candidate
                .as_ref()
                .and_then(|candidate| candidate.admitted.as_ref())
                .map_or_else(
                    || String::from("-"),
                    |other_admitted| one_line(&admitted(other_admitted)),
                ),
        ),
        Cell::plain(payload.closed_reason.unwrap_or("-")),
    ]
}

/// How a candidate settled on the user's checked instruction reads. Table
/// output ends with `(<session>, <time>)`, using short UTC (`HH:MM` on the
/// invocation's UTC day, else `MM-DD HH:MM`); plain output uses
/// `(<session>, <date>)`, with the instruction's calendar date. The line
/// begins `approved by <aide> ...` or `rejected by …`; `None` when settled by
/// typing, or still open.
fn settled_line(
    payload: &ProposalPayload,
    shorts: Option<&ShortIds>,
    clock: Option<Clock>,
) -> Option<String> {
    let inst = payload.instruction.as_ref()?;
    let by = payload.settled_author.as_ref()?;
    Some(scribe_core::voice::instructed_line_with_time(
        payload.state,
        &by.name,
        scribe_core::voice::INSTRUCTION_YOURS,
        inst.quote.as_deref(),
        &shown_id(&inst.session, shorts),
        &clock.map_or_else(
            || scribe_core::voice::day(inst.at),
            |clock| clock.time(inst.at),
        ),
    ))
}

fn proposal_detail(out: &mut Detail, proposal_payload: &ProposalPayload) -> fmt::Result {
    field(out, "id", &proposal_payload.id)?;
    field(out, "kind", proposal_payload.kind)?;
    field(out, "state", proposal_payload.state)?;
    field(out, "older", &proposal_payload.older)?;
    if let Some(candidate) = &proposal_payload.candidate {
        if let Some(context) = claim_context(candidate) {
            field(out, "subject", candidate.subject.as_deref().unwrap_or("-"))?;
            field(out, "context", &context)?;
        }
        field(out, "quote", &candidate.quote)?;
        field(out, "tag", candidate.tag.as_str())?;
        field(out, "session", candidate.cite.session.as_str())?;
        field(
            out,
            "message",
            candidate.cite.message.as_deref().unwrap_or("-"),
        )?;
        // An open claim says how to settle it, so it is settled
        // from here without opening its session (2_design.md §15.3).
        if proposal_payload.state == "open" {
            field(
                out,
                "settle",
                &format!(
                    "#scribe approve {0} or #scribe reject {0}",
                    proposal_payload.id
                ),
            )?;
        }
    }
    field(
        out,
        "newer",
        proposal_payload.newer.as_deref().unwrap_or("-"),
    )?;
    field(out, "reason", &proposal_payload.reason)?;
    field(
        out,
        "author",
        &format!(
            "{}:{}",
            proposal_payload.author.kind, proposal_payload.author.name
        ),
    )?;
    field(
        out,
        "updated_by",
        &proposal_payload.updated_by.as_ref().map_or_else(
            || "-".to_owned(),
            |payload| format!("{}:{}", payload.kind, payload.name),
        ),
    )?;
    field(
        out,
        "settled_author",
        &proposal_payload.settled_author.as_ref().map_or_else(
            || "-".to_owned(),
            |payload| format!("{}:{}", payload.kind, payload.name),
        ),
    )?;
    if let Some(reason) = proposal_payload.closed_reason {
        field(out, "closed_reason", reason)?;
    }
    let clock = out.clock();
    if let Some(line) = settled_line(proposal_payload, None, Some(clock)) {
        field(out, "instruction", &line)?;
    }
    field(out, "opened", &clock.time(proposal_payload.opened_at))?;
    field(
        out,
        "settled",
        &proposal_payload
            .settled_at
            .map_or_else(|| "-".to_owned(), |at| clock.time(at)),
    )
}
