//! Payloads and rendering for `scribe entry`.

use cw_cli::{Column, Mode};
use scribe_core::{ContentFrom, DateRange, Entry, ShortIds};
use serde::Serialize;
use std::fmt::{self, Write as _};
use std::io::Write;
use time::OffsetDateTime;

use super::common::color::role_for_status;
use super::common::console::Sink;
use super::common::detail::{Detail, emit_wrapped_detail, field, field_role, joined_lines};
use super::common::record::{
    AuthorPayload, CitePayload, InstructionPayload, Timestamp, WarningPayload, admitted, author,
    envelope, strings,
};
use super::common::table::{
    Cell, Clock, Result, cut, joined, left, list_timestamp, one_line, or_dash, plain_line, right,
    shown_id, table, timestamp,
};

/// What `--window` shows for an entry with no window, in every output mode.
/// No new entry keeps one since the Stop handoff (ORB-27911 step 2a): the
/// agent records the marker with `entry add`, which stores none.
const NO_WINDOW: &str = "none (no new entry keeps a transcript window)";

/// Where an entry's content came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ContentFromPayload {
    /// `instruction`, `message` or `agent`.
    pub(crate) kind: &'static str,
    /// `user` or `assistant` for a message; `null` for an instruction.
    pub(crate) role: Option<&'static str>,
    /// The message's uuid; `null` for an instruction.
    pub(crate) message: Option<String>,
    /// When the message was sent; `null` for an instruction.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) at: Option<Timestamp>,
}

impl From<&ContentFrom> for ContentFromPayload {
    fn from(from: &ContentFrom) -> Self {
        match from {
            ContentFrom::Agent => Self {
                kind: "agent",
                role: None,
                message: None,
                at: None,
            },
            ContentFrom::Instruction => Self {
                kind: "instruction",
                role: None,
                message: None,
                at: None,
            },
            ContentFrom::Message { role, message, at } => Self {
                kind: "message",
                role: Some(role.as_str()),
                message: Some(message.clone()),
                at: Some(*at),
            },
        }
    }
}

/// One turn of a window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct WindowTurnPayload {
    /// `user` or `assistant`.
    pub(crate) role: &'static str,
    /// The transcript message's uuid; `null` for the prompt the line was
    /// typed in.
    pub(crate) message: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) at: Timestamp,
    pub(crate) text: String,
    /// Whether `text` was cut.
    pub(crate) cut: bool,
}

/// An action entry's transcript window (docs/design/0-scribe/2_design.md §4.6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct WindowPayload {
    pub(crate) turns: Vec<WindowTurnPayload>,
    /// Whether older turns were dropped to fit the cap.
    pub(crate) truncated: bool,
    /// How many older turns were dropped.
    pub(crate) omitted: u32,
}

impl From<&scribe_core::Window> for WindowPayload {
    fn from(window: &scribe_core::Window) -> Self {
        Self {
            turns: window
                .turns
                .iter()
                .map(|turn| WindowTurnPayload {
                    role: turn.role.as_str(),
                    message: turn.message.clone(),
                    at: turn.at,
                    text: turn.text.clone(),
                    cut: turn.cut,
                })
                .collect(),
            truncated: window.truncated,
            omitted: window.omitted,
        }
    }
}

/// A consumer's note on an action entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PickupPayload {
    pub(crate) entry: String,
    pub(crate) author: AuthorPayload,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) at: Timestamp,
    /// What the consumer made of it, such as `task:<id>`; `null` when it
    /// named nothing.
    pub(crate) result: Option<String>,
    pub(crate) rejected: bool,
}

impl From<&scribe_core::action::Pickup> for PickupPayload {
    fn from(pickup: &scribe_core::action::Pickup) -> Self {
        Self {
            entry: pickup.entry.to_string(),
            author: AuthorPayload::from(&pickup.author),
            at: pickup.at,
            result: pickup.result.as_ref().map(ToString::to_string),
            rejected: pickup.rejected,
        }
    }
}

/// An action entry's state for an intake, at the time of the command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ActionPayload {
    /// Seconds since it was created.
    pub(crate) age_seconds: i64,
    /// When an agent-written entry's cancel window ends; `null` for
    /// the user's, which have none.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) cancel_window_ends: Option<Timestamp>,
    /// Whether an intake may take it now.
    pub(crate) past_cancel_window: bool,
    /// Whether a consumer recorded a pickup.
    pub(crate) picked_up: bool,
    /// Whether a consumer recorded that the user rejected its result.
    pub(crate) rejected: bool,
    pub(crate) pickups: Vec<PickupPayload>,
}

impl From<&scribe_core::action::ActionState> for ActionPayload {
    fn from(state: &scribe_core::action::ActionState) -> Self {
        Self {
            age_seconds: state.age.whole_seconds(),
            cancel_window_ends: state.cancel_window_ends,
            past_cancel_window: state.past_cancel_window,
            picked_up: state.picked_up,
            rejected: state.rejected,
            pickups: state.pickups.iter().map(PickupPayload::from).collect(),
        }
    }
}

/// One entry as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct EntryPayload {
    pub(crate) id: String,
    pub(crate) tag: String,
    /// `active`, `superseded`, `retired` or `forgotten`.
    pub(crate) status: &'static str,
    pub(crate) project: String,
    pub(crate) topics: Vec<String>,
    pub(crate) related: Vec<String>,
    pub(crate) provider: String,
    pub(crate) host: String,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) created: Timestamp,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) updated: Timestamp,
    /// The `#scribe` line as typed.
    pub(crate) said: String,
    /// What the entry records, verbatim.
    pub(crate) content: String,
    pub(crate) content_from: ContentFromPayload,
    pub(crate) cite: Option<CitePayload>,
    pub(crate) superseded_by: Option<String>,
    /// `YYYY-MM-DD`.
    pub(crate) review_after: Option<String>,
    /// Who wrote it; `user` for a typed `#scribe` line.
    pub(crate) author: AuthorPayload,
    /// Who last updated or retired it through a CLI verb.
    pub(crate) updated_by: Option<AuthorPayload>,
    pub(crate) retirement_reason: Option<String>,
    /// An agent entry's quote of the user's correction, or the user's verbatim
    /// words beside scribe's statement of them (`stated_by` set); `null`
    /// otherwise.
    pub(crate) quote: Option<String>,
    /// A finding's evidence pointer; `null` for other entries.
    pub(crate) evidence: Option<String>,
    /// The date a finding's result was true, `YYYY-MM-DD`; `null` otherwise.
    pub(crate) as_of: Option<String>,
    /// How many turns the entry's transcript window holds; `null` when it
    /// has none (no new entry keeps one; only already-stored entries do).
    pub(crate) window_turns: Option<usize>,
    /// The window itself, only with `--window`; otherwise `null`.
    pub(crate) window: Option<WindowPayload>,
    /// Whether `--window` asked for the window, so a view of an entry with
    /// none says so instead of printing nothing; not in JSON.
    #[serde(skip)]
    pub(crate) window_requested: bool,
    /// For an entry under an action tag, where it stands for an intake
    /// (`entry list`, `entry show`, `entry add`, `entry pickup`); `null`
    /// for any other entry and in other commands' output.
    pub(crate) action: Option<ActionPayload>,
    /// For an entry approved from a pass claim, what admitted the claim
    /// (`entry show` only); `null` for any other entry and in other
    /// commands' output.
    pub(crate) admitted: Option<scribe_core::Admitted>,
    /// The agent that approved this candidate on the user's instruction; `null` otherwise.
    pub(crate) approved_by: Option<AuthorPayload>,
    /// The user's checked instruction `approved_by` approved this candidate
    /// on; `null` otherwise. A later retirement or forgetting never
    /// replaces it.
    pub(crate) instruction: Option<InstructionPayload>,
    /// Whose words `content` is when it is a statement of a quoted turn:
    /// `{kind: scribe, name: session-pass}` or `{kind: scribe, name: annotation}`
    /// when scribe wrote it, or `{kind: agent, name: <author>}` when an agent
    /// wrote it on the user's spoken instruction (their words are then in
    /// `quote`); `null` otherwise.
    pub(crate) stated_by: Option<AuthorPayload>,
    /// Where an idea the session pass captured itself stands: `{state:
    /// open|parked|task, reason, task}`, `reason` the user's own words
    /// parking it; `null` for every other entry.
    pub(crate) outcome: Option<scribe_core::Outcome>,
    pub(crate) handoff_mode: Option<scribe_core::handoff::Mode>,
    pub(crate) decision: Option<scribe_core::Decision>,
    pub(crate) item: Option<scribe_core::OpenItem>,
    /// For an entry under `open-item`, its derived state: `open`,
    /// `answered`, `closed` or `withdrawn` (2_design.md §18.4); `null`
    /// for every other entry.
    pub(crate) state: Option<&'static str>,
    /// The user's checked instruction that retired, superseded, or forgot
    /// this entry; `null` otherwise.
    pub(crate) removal_instruction: Option<InstructionPayload>,
    /// For an entry under `open-item` in `entry list` and `entry show`, the
    /// open proposals an open question of the selected project links, once
    /// each in reference order (`[]` when none qualify); omitted otherwise
    /// (specs/preference-claim-review.md).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) review_proposals: Option<Vec<String>>,
}

impl EntryPayload {
    /// With the action state an `entry` command computed.
    pub(crate) fn with_action(mut self, state: Option<&scribe_core::action::ActionState>) -> Self {
        self.action = state.map(ActionPayload::from);
        self
    }

    /// With the admission of the claim it was approved from, for `entry show`.
    pub(crate) fn with_admitted(mut self, admitted: Option<scribe_core::Admitted>) -> Self {
        self.admitted = admitted;
        self
    }

    /// With the review cue of an open item, as
    /// [`scribe_core::brief::review_proposals`] selects it for `project`
    /// against the `open` proposals; other entries carry none.
    pub(crate) fn with_review(
        mut self,
        entry: &Entry,
        project: Option<&scribe_core::Project>,
        open: &std::collections::BTreeSet<scribe_core::ProposalId>,
    ) -> Self {
        self.review_proposals = self.state.is_some().then(|| {
            scribe_core::brief::review_proposals(entry, project, open)
                .iter()
                .map(ToString::to_string)
                .collect()
        });
        self
    }

    /// With the window included, for `--window`; an entry with none is
    /// marked as asked, so its view can say so.
    pub(crate) fn with_window(mut self, entry: &Entry) -> Self {
        self.window = entry.window.as_ref().map(WindowPayload::from);
        self.window_requested = true;
        self
    }
}

impl From<&Entry> for EntryPayload {
    fn from(entry: &Entry) -> Self {
        Self {
            id: entry.id.to_string(),
            tag: entry.tag.to_string(),
            status: entry.status.as_str(),
            project: entry.project.to_string(),
            topics: strings(entry.topics.as_slice()),
            related: strings(&entry.related),
            provider: entry.provider.to_string(),
            host: entry.host.to_string(),
            created: entry.created,
            updated: entry.updated,
            said: entry.said.clone(),
            content: entry.content.clone(),
            content_from: ContentFromPayload::from(&entry.content_from),
            cite: entry.cite.as_ref().map(CitePayload::from),
            superseded_by: entry.superseded_by.as_ref().map(ToString::to_string),
            review_after: entry.review_after.map(DateRange::day),
            author: AuthorPayload::from(&entry.author),
            updated_by: entry.updated_by.as_ref().map(AuthorPayload::from),
            retirement_reason: entry.retirement_reason.clone(),
            quote: entry.quote.clone(),
            evidence: entry.evidence.clone(),
            as_of: entry.as_of.map(DateRange::day),
            window_turns: entry.window.as_ref().map(|window| window.turns.len()),
            window: None,
            window_requested: false,
            action: None,
            admitted: None,
            approved_by: entry.approved_by.as_ref().map(AuthorPayload::from),
            instruction: entry.instruction.as_ref().map(InstructionPayload::from),
            stated_by: entry.stated_by.as_ref().map(AuthorPayload::from),
            outcome: entry.outcome.clone(),
            handoff_mode: entry.handoff_mode,
            decision: entry.decision.clone(),
            item: entry.item.clone(),
            state: scribe_core::ItemState::of(entry).map(scribe_core::ItemState::as_str),
            removal_instruction: entry
                .removal_instruction
                .as_ref()
                .map(InstructionPayload::from),
            review_proposals: None,
        }
    }
}

/// A window's lines: the cut count first when older turns were dropped, then
/// one line per turn, oldest first, each time read by `time`.
fn window_lines(window: &WindowPayload, time: impl Fn(OffsetDateTime) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    if window.truncated {
        lines.push(format!("({} older turns cut)", window.omitted));
    }
    for turn in &window.turns {
        lines.push(format!(
            "{} {}: {}{}",
            time(turn.at),
            turn.role,
            one_line(&turn.text),
            if turn.cut { " [… cut]" } else { "" }
        ));
    }
    lines
}

/// Render an `entry list` result.
pub(crate) fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    items: &[EntryPayload],
    total: usize,
    warnings: &[WarningPayload],
) -> Result {
    let json = envelope("entries", items, total, warnings);
    let mode = sink.terminal().mode();
    sink.emit(&json, |_| {
        // A STATE column, last so the other columns keep their places, only
        // when the list holds an open item (2_design.md §18.5).
        let (mut columns, mut rows): (Vec<Column>, Vec<Vec<Cell>>) =
            if items.iter().any(|payload| payload.state.is_some()) {
                (
                    entry_columns().into_iter().chain([left("STATE")]).collect(),
                    items
                        .iter()
                        .map(|entry| {
                            let mut row = entry_row(entry, mode, now);
                            row.push(Cell::plain(entry.state.unwrap_or("-")));
                            row
                        })
                        .collect(),
                )
            } else {
                (
                    entry_columns(),
                    items
                        .iter()
                        .map(|entry| entry_row(entry, mode, now))
                        .collect(),
                )
            };
        // Then a REVIEW column, only when an open question cues a proposal.
        if items.iter().any(|payload| {
            payload
                .review_proposals
                .as_ref()
                .is_some_and(|ids| !ids.is_empty())
        }) {
            columns.push(left("REVIEW"));
            for (row, entry) in rows.iter_mut().zip(items) {
                let ids = entry.review_proposals.as_deref().unwrap_or_default();
                row.push(Cell::plain(if ids.is_empty() {
                    String::from("-")
                } else {
                    ids.join(",")
                }));
            }
        }
        table(mode, columns, rows)
    })
}

/// Render a single entry (`entry show` and entry write verbs).
pub(crate) fn show<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    entry: &EntryPayload,
) -> Result {
    emit_wrapped_detail(sink, now, entry, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => entry_plain(out, shorts, now, entry),
        Mode::Table => entry_detail(out, entry),
    })
}

/// On a terminal the kit leaves out `TOPICS`, then `PROJECT`, then `AUTHOR`
/// while `CONTENT` would be cut below its readable width.
fn entry_columns() -> Vec<Column> {
    vec![
        left("ID"),
        left("STATUS"),
        left("PROJECT").optional(1),
        left("TOPICS").optional(0),
        left("CREATED"),
        cut("CONTENT"),
        left("AUTHOR").optional(2),
        right("AGE"),
    ]
}

fn entry_row(payload: &EntryPayload, mode: Mode, now: OffsetDateTime) -> Vec<Cell> {
    vec![
        Cell::plain(payload.id.clone()),
        Cell {
            text: payload.status.to_owned(),
            role: role_for_status(payload.status),
        },
        Cell::plain(payload.project.clone()),
        Cell::plain(joined(&payload.topics)),
        Cell::plain(list_timestamp(payload.created, mode, now)),
        Cell::plain(one_line(&payload.content)),
        Cell::plain(author(&payload.author)),
        Cell::plain(
            payload
                .action
                .as_ref()
                .map_or_else(|| String::from("-"), |action| age(action.age_seconds)),
        ),
    ]
}

fn entry_plain(
    out: &mut Detail,
    shorts: &ShortIds,
    now: OffsetDateTime,
    entry: &EntryPayload,
) -> fmt::Result {
    writeln!(out, "{}", plain_line(&entry_row(entry, Mode::Plain, now)))?;
    // Scribe's statement is the row's content; the user's words
    // follow on their line, with whose statement it is.
    if let (Some(by), Some(quote)) = (&entry.stated_by, &entry.quote) {
        writeln!(out, "stated_by\t{}\t{}", author(by), one_line(quote))?;
    }
    // An approval an agent made on his instruction (2_design.md §12.3).
    if let Some(line) = approved_line(entry, Some(shorts), None) {
        writeln!(out, "approved\t{line}")?;
    }
    // An idea the pass captured: where it stands, then the parking
    // words or the task (`-` for neither).
    if let Some(outcome) = &entry.outcome {
        writeln!(
            out,
            "outcome\t{}\t{}",
            outcome.state,
            one_line(
                outcome
                    .reason
                    .as_deref()
                    .or(outcome.task.as_deref())
                    .unwrap_or("-")
            )
        )?;
    }
    if entry.decision.is_some()
        && let Some(quote) = &entry.quote
    {
        writeln!(out, "quote\t{}", one_line(quote))?;
    }
    for (label, value) in entry_record_fields(entry, timestamp) {
        writeln!(out, "{label}\t{}", one_line(&value))?;
    }
    if let Some(admitted) = &entry.admitted {
        writeln!(
            out,
            "admitted\t{}\t{}\t{}",
            one_line(&admitted.trigger),
            one_line(&admitted.matched),
            one_line(admitted.criteria.as_deref().unwrap_or("-"))
        )?;
    }
    // The window goes last, as the detail view places it: one `window` line
    // per turn, or the reason there is none.
    if let Some(window) = &entry.window {
        for line in window_lines(window, timestamp) {
            writeln!(out, "window\t{line}")?;
        }
    } else if entry.window_requested {
        writeln!(out, "window\t{NO_WINDOW}")?;
    }
    Ok(())
}

fn entry_detail(out: &mut Detail, payload: &EntryPayload) -> fmt::Result {
    entry_metadata(out, payload)?;
    field(out, "content", or_dash(&payload.content))
}

fn entry_metadata(out: &mut Detail, payload: &EntryPayload) -> fmt::Result {
    let clock = out.clock();
    let from = match (
        payload.content_from.role,
        &payload.content_from.message,
        payload.content_from.at,
    ) {
        (Some(role), Some(message), Some(at)) => {
            format!("{role} message {message} at {}", clock.time(at))
        }
        _ if payload.content_from.kind == "agent" => {
            format!("agent note ({})", payload.author.name)
        }
        _ => String::from("the #scribe line"),
    };
    let cite = payload
        .cite
        .as_ref()
        .map(|cite| {
            if cite.session == "deleted" && cite.line == 0 {
                return String::from("session:deleted");
            }
            format!(
                "session {}, line {}, message {}, at {}",
                cite.session,
                cite.line,
                cite.message.as_deref().unwrap_or("-"),
                clock.time(cite.at)
            )
        })
        .unwrap_or_else(|| format!("agent note ({})", payload.author.name));
    field(out, "id", &payload.id)?;
    field(out, "tag", &payload.tag)?;
    field_role(
        out,
        "status",
        payload.status,
        role_for_status(payload.status),
    )?;
    field(out, "project", &payload.project)?;
    field(out, "topics", &joined(&payload.topics))?;
    field(out, "related", &joined(&payload.related))?;
    field(out, "provider", &payload.provider)?;
    field(out, "host", &payload.host)?;
    field(out, "created", &clock.time(payload.created))?;
    field(out, "updated", &clock.time(payload.updated))?;
    field(
        out,
        "review",
        payload.review_after.as_deref().unwrap_or("-"),
    )?;
    field(
        out,
        "superseded",
        payload.superseded_by.as_deref().unwrap_or("-"),
    )?;
    field(out, "from", &from)?;
    field(out, "cite", &cite)?;
    if let Some(line) = approved_line(payload, None, Some(clock)) {
        field(out, "approved", &line)?;
    }
    field(
        out,
        "cwd",
        payload.cite.as_ref().map_or("-", |cite| cite.cwd.as_str()),
    )?;
    field(out, "said", or_dash(&payload.said))?;
    if let Some(reason) = &payload.retirement_reason {
        field(out, "retirement_reason", reason)?;
    }
    field(out, "author", &author(&payload.author))?;
    if let Some(by) = &payload.stated_by {
        // Output carries no config, so it names the user generically.
        let user = scribe_core::voice::UserName::default();
        let speaker = if payload.content_from.role == Some("assistant") {
            scribe_core::Speaker::Assistant
        } else {
            scribe_core::Speaker::User
        };
        let whose = if payload.outcome.is_some() {
            scribe_core::voice::captured_whose(&user, speaker)
        } else if by.kind == "agent" {
            scribe_core::voice::agent_stated_whose(&user, &by.name)
        } else {
            scribe_core::voice::stated_whose_for(&user, speaker)
        };
        field(
            out,
            "stated_by",
            &format!("{} (content is {whose})", author(by)),
        )?;
    }
    if let Some(quote) = &payload.quote {
        field(out, "quote", quote)?;
    }
    for (label, value) in entry_record_fields(payload, |at| clock.time(at)) {
        field(out, label, &value)?;
    }
    if let Some(outcome) = &payload.outcome {
        field(
            out,
            "outcome",
            &scribe_core::voice::outcome_text(outcome, &scribe_core::voice::UserName::default()),
        )?;
    }
    if let Some(other_admitted) = &payload.admitted {
        field(out, "admitted", &admitted(other_admitted))?;
    }
    if let Some(action) = &payload.action {
        let cancel = match (action.cancel_window_ends, action.past_cancel_window) {
            (None, _) if payload.author.kind == "scribe" => {
                String::from("none (written by scribe, not an agent)")
            }
            (None, _) => String::from("none (the user's own line)"),
            (Some(ends), true) => format!("ended {}", clock.time(ends)),
            (Some(ends), false) => format!("open until {}", clock.time(ends)),
        };
        field(out, "age", &age(action.age_seconds))?;
        field(out, "cancel", &cancel)?;
        let pickups: Vec<String> = action
            .pickups
            .iter()
            .map(|pickup| {
                format!(
                    "{} by {}:{}{}{}",
                    clock.time(pickup.at),
                    pickup.author.kind,
                    pickup.author.name,
                    pickup
                        .result
                        .as_ref()
                        .map_or_else(String::new, |reply| format!(", result {reply}")),
                    if pickup.rejected { ", rejected" } else { "" }
                )
            })
            .collect();
        field(out, "pickups", &joined_lines(&pickups))?;
    }
    if let Some(window) = &payload.window {
        let lines = window_lines(window, |at| clock.time(at));
        field(out, "window", &joined_lines(&lines))?;
    } else if payload.window_requested {
        field(out, "window", NO_WINDOW)?;
    } else if let Some(turns) = payload.window_turns {
        field(
            out,
            "window",
            &format!("{turns} turns (show with --window)"),
        )?;
    }
    Ok(())
}

fn entry_record_fields(
    entry: &EntryPayload,
    time: impl Fn(OffsetDateTime) -> String,
) -> Vec<(&'static str, String)> {
    let mut fields = Vec::new();
    if let Some(state) = entry.state {
        fields.push(("state", state.to_owned()));
    }
    if let Some(ids) = entry
        .review_proposals
        .as_deref()
        .filter(|ids| !ids.is_empty())
    {
        let cue = scribe_core::brief::review_cue(ids);
        fields.push(("review_proposals", cue.trim_start_matches(" · ").to_owned()));
    }
    let (options, recommended) = if let Some(decision) = &entry.decision {
        fields.push(("decided_by", decision.decided_by.to_string()));
        if let Some(rationale) = &decision.rationale {
            fields.push(("rationale", rationale.clone()));
        }
        if let Some(reason) = &decision.reason_quote {
            fields.push(("reason_quote", reason.clone()));
        }
        if let Some(id) = &decision.supersedes {
            fields.push(("supersedes", id.to_string()));
        }
        if let Some(id) = &decision.settles {
            fields.push(("settles", id.to_string()));
        }
        (&decision.options, decision.recommended)
    } else if let Some(item) = &entry.item {
        fields.push(("asked_by", item.asked_by.to_string()));
        fields.push(("blocked", item.blocked.clone()));
        fields.push(("answer_in", item.answer_in.to_string()));
        if let Some(why) = &item.why {
            fields.push(("why", why.clone()));
        }
        (&item.options, item.recommended)
    } else {
        return fields;
    };
    fields.extend(
        options
            .iter()
            .enumerate()
            .map(|(index, option)| ("option", format!("{}. {option}", index + 1))),
    );
    if let Some(count) = recommended {
        fields.push(("recommended", count.to_string()));
    }
    if let Some(item) = &entry.item {
        if let Some(answer) = &item.answer {
            fields.push(("answer", answer.words.clone()));
            fields.push((
                "answered",
                format!(
                    "{} in session:{} (recorded by {})",
                    time(answer.at),
                    answer.session,
                    answer.recorded_by
                ),
            ));
        }
        if let Some(closed) = &item.closed {
            fields.push(("closed", format!("{} by {}", time(closed.at), closed.by)));
            if let Some(decision) = &closed.decision {
                fields.push(("closed_decision", decision.to_string()));
            }
            fields.push(("closed_note", closed.note.clone()));
        }
    }
    fields
}

/// `approved by <aide> on your instruction "<quote>" (<session>, <time>)`
/// in table output, where `<time>` is short UTC (`HH:MM` on the invocation's
/// UTC day, else `MM-DD HH:MM`); plain output uses the instruction's calendar
/// date. `None` when the agent typed the approval (2_design.md §12.3).
fn approved_line(
    payload: &EntryPayload,
    shorts: Option<&ShortIds>,
    clock: Option<Clock>,
) -> Option<String> {
    let by = payload.approved_by.as_ref()?;
    let inst = payload.instruction.as_ref()?;
    Some(scribe_core::voice::instructed_line_with_time(
        "approved",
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

/// An age in its largest whole unit: `45s`, `12m`, `3h`, `9d`.
fn age(seconds: i64) -> String {
    let other_seconds = seconds.max(0);
    if other_seconds < 60 {
        format!("{other_seconds}s")
    } else if other_seconds < 3_600 {
        format!("{}m", other_seconds / 60)
    } else if other_seconds < 86_400 {
        format!("{}h", other_seconds / 3_600)
    } else {
        format!("{}d", other_seconds / 86_400)
    }
}
