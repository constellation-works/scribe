//! Payloads and rendering for `scribe session` (records, logs, handoffs,
//! pass reports and catch-up).

use cw_cli::{Column, Mode, Role};
use scribe_core::PassFailure;
use scribe_core::activity::{ActiveChange, CatalogedBy};
use scribe_core::app::session::CaughtUp;
use scribe_core::{
    Child, Entry, Segment, SessionControl, SessionId, SessionRecord, ShortIds, Term,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::{Sink, notice};
use super::common::detail::{
    Detail, emit_detail, emit_wrapped_detail, field, field_role, joined_lines,
};
use super::common::record::{AuthorPayload, Timestamp, WarningPayload, author, envelope, strings};
use super::common::table::{
    Cell, Result, cut, due_role, joined, left, list_shorts, list_timestamp, one_line, or_dash,
    plain_line, right, shown_id, table, timestamp, yes_no,
};
use crate::error::CliError;

pub(crate) use scribe_core::app::session::{PassPayload, PassReport};

/// Whether `session list` includes an `ACTIVE` column (`--include-inactive`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActiveColumn {
    Hidden,
    Shown,
}

impl ActiveColumn {
    pub(crate) fn from_flag(shown: bool) -> Self {
        if shown { Self::Shown } else { Self::Hidden }
    }

    fn is_shown(self) -> bool {
        match self {
            Self::Hidden => false,
            Self::Shown => true,
        }
    }
}

/// The last change of a session's `active` or `keep_active`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ActiveChangePayload {
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) at: Timestamp,
    pub(crate) by: AuthorPayload,
    /// `age`, `removed` or `manual`.
    pub(crate) route: &'static str,
    pub(crate) reason: String,
    pub(crate) cite: Option<String>,
}

impl From<&ActiveChange> for ActiveChangePayload {
    fn from(change: &ActiveChange) -> Self {
        Self {
            at: change.at,
            by: AuthorPayload::from(&change.by),
            route: change.route.as_str(),
            reason: change.reason.clone(),
            cite: change.cite.clone(),
        }
    }
}

/// Who cataloged a session by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CatalogedByPayload {
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) at: Timestamp,
    pub(crate) by: AuthorPayload,
}

impl From<&CatalogedBy> for CatalogedByPayload {
    fn from(cataloged_by: &CatalogedBy) -> Self {
        Self {
            at: cataloged_by.at,
            by: AuthorPayload::from(&cataloged_by.by),
        }
    }
}

/// One segment of a session's log, with its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SegmentPayload {
    #[serde(rename = "n")]
    pub(crate) number: u32,
    pub(crate) heading: String,
    pub(crate) first_message: Option<String>,
    pub(crate) last_message: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) from: Timestamp,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) to: Timestamp,
    /// `open` or `sealed`.
    pub(crate) state: &'static str,
    pub(crate) windows: u32,
    /// `pass`, `rebuild`, `catalog` or `upgrade`.
    pub(crate) origin: &'static str,
    pub(crate) topics: Vec<String>,
    pub(crate) related: Vec<String>,
    /// Model-written, never the user's words.
    pub(crate) text: String,
}

impl From<&Segment> for SegmentPayload {
    fn from(segment: &Segment) -> Self {
        Self {
            number: segment.number.get(),
            heading: segment.heading.clone(),
            first_message: segment.first_message.clone(),
            last_message: segment.last_message.clone(),
            from: segment.from,
            to: segment.to,
            state: segment.state.as_str(),
            windows: segment.windows.get(),
            origin: segment.origin.as_str(),
            topics: strings(segment.topics.as_slice()),
            related: strings(&segment.related),
            text: segment.text.clone(),
        }
    }
}

/// A phrase the user coined or defined, with their defining words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct TermPayload {
    pub(crate) term: String,
    /// Verbatim from the user's turn.
    pub(crate) said: String,
    /// The uuid of that turn's message.
    pub(crate) message: String,
}

impl From<&Term> for TermPayload {
    fn from(other_term: &Term) -> Self {
        Self {
            term: other_term.term.clone(),
            said: other_term.said.clone(),
            message: other_term.message.clone(),
        }
    }
}

/// A link a session record stores: how it relates to another session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LinkPayload {
    /// `spawned_from` or `continues`.
    #[serde(rename = "type")]
    pub(crate) kind: &'static str,
    /// The session linked to.
    pub(crate) session: String,
    /// That session's record title; `null` when it has no record.
    pub(crate) title: Option<String>,
}

/// A session that links to this one, derived at read time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ChildPayload {
    /// How the child relates to this session: `spawned_from` or `continues`.
    #[serde(rename = "type")]
    pub(crate) kind: &'static str,
    /// The child session.
    pub(crate) session: String,
    /// Its record title.
    pub(crate) title: String,
}

impl From<&Child> for ChildPayload {
    fn from(child: &Child) -> Self {
        Self {
            kind: child.kind.as_str(),
            session: child.session.to_string(),
            title: child.title.clone(),
        }
    }
}

/// What a session payload shows besides its own record: the sessions that
/// link to it and the titles of the records it links to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kin<'a> {
    pub(crate) children: &'a [Child],
    pub(crate) titles: &'a BTreeMap<SessionId, String>,
}

impl<'a> Kin<'a> {
    /// `id`'s kin from a listing's derived children and titles.
    pub(crate) fn of(
        id: &SessionId,
        children: &'a BTreeMap<SessionId, Vec<Child>>,
        titles: &'a BTreeMap<SessionId, String>,
    ) -> Self {
        Self {
            children: children.get(id).map_or(&[][..], Vec::as_slice),
            titles,
        }
    }
}

/// One agent-written handoff entry shown beside a session's header
/// (docs/design/0-scribe/2_design.md §16).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HandoffPayload {
    pub(crate) id: String,
    pub(crate) author: AuthorPayload,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) created: Timestamp,
    pub(crate) project: String,
    pub(crate) quote: Option<String>,
    pub(crate) content: String,
    pub(crate) handoff_mode: Option<scribe_core::handoff::Mode>,
}

impl From<&Entry> for HandoffPayload {
    fn from(entry: &Entry) -> Self {
        Self {
            id: entry.id.to_string(),
            author: AuthorPayload::from(&entry.author),
            created: entry.created,
            project: entry.project.to_string(),
            quote: entry.quote.clone(),
            content: entry.content.clone(),
            handoff_mode: entry.handoff_mode,
        }
    }
}

/// `session show <id>` for a session with no session record, only
/// agent-written handoffs (2_design.md §16). Carries its switch state when
/// switched on before its first pass, and never fabricates record timestamps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SessionHandoffsPayload {
    pub(crate) id: String,
    pub(crate) has_record: bool,
    pub(crate) project: String,
    pub(crate) on: bool,
    pub(crate) due: bool,
    pub(crate) summary: String,
    pub(crate) goals: String,
    pub(crate) next: String,
    pub(crate) handoffs: Vec<HandoffPayload>,
}

impl SessionHandoffsPayload {
    pub(crate) fn new(
        id: &SessionId,
        control: Option<&SessionControl>,
        handoffs: &[Entry],
    ) -> Self {
        let project = handoffs
            .first()
            .map_or_else(|| String::from("global"), |entry| entry.project.to_string());
        Self {
            id: id.to_string(),
            has_record: false,
            project,
            on: control.is_some_and(|control| control.on),
            due: control.is_some_and(|control| control.due),
            summary: String::new(),
            goals: String::new(),
            next: String::new(),
            handoffs: handoffs.iter().map(HandoffPayload::from).collect(),
        }
    }
}

/// One session record, with its switch, as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SessionPayload {
    pub(crate) id: String,
    /// The session's `s-<n>` (2_design.md §15.7), accepted wherever an id
    /// is; `id` stays the provider's session id, which cites use.
    pub(crate) short_id: Option<String>,
    /// `open` or `final`.
    pub(crate) status: &'static str,
    /// When `#scribe forget` erased the session's words (2_design.md
    /// §15.7), or `null`.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) forgotten: Option<Timestamp>,
    pub(crate) project: String,
    pub(crate) topics: Vec<String>,
    pub(crate) related: Vec<String>,
    /// The links this session stores (`spawned_from`, `continues`).
    pub(crate) links: Vec<LinkPayload>,
    /// The sessions that link to this one, derived at read time.
    pub(crate) children: Vec<ChildPayload>,
    /// The user's own words, unlike the four model-written sections.
    pub(crate) terms: Vec<TermPayload>,
    pub(crate) provider: String,
    pub(crate) host: String,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) created: Timestamp,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) updated: Timestamp,
    pub(crate) title: String,
    pub(crate) cwd: String,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) started: Timestamp,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) on_since: Timestamp,
    pub(crate) scribed_through: Option<String>,
    pub(crate) passes: u32,
    pub(crate) next_open: u32,
    /// Model-written, never the user's words.
    pub(crate) summary: String,
    pub(crate) goals: String,
    /// Always `""` from store format 4: what it held is in `log`. Kept so
    /// no reader of the field breaks.
    pub(crate) outcome: String,
    pub(crate) next: String,
    /// Whether cataloging is on now (`control.json`); `false` when the
    /// session has no switch.
    pub(crate) on: bool,
    /// Whether a pass is due and not yet run.
    pub(crate) due: bool,
    /// Failed passes since the last one that succeeded; `0` when the
    /// latest pass succeeded or none has failed.
    pub(crate) failures: u32,
    /// The latest failed pass's code (`model_timeout`, ...) while
    /// `failures` is above 0; `null` otherwise.
    pub(crate) last_error: Option<String>,
    /// When that pass failed; `null` with `last_error`.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) last_failed: Option<Timestamp>,
    /// When the next automatic pass may start while failures defer it;
    /// `null` otherwise.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) retry_after: Option<Timestamp>,
    /// Whether the record still describes something current.
    pub(crate) active: bool,
    /// Exempt from automatic deactivation.
    pub(crate) keep_active: bool,
    pub(crate) active_change: Option<ActiveChangePayload>,
    pub(crate) cataloged_by: Option<CatalogedByPayload>,
    /// The agent that ran `session rebuild` to write this record, or `null`.
    pub(crate) rebuilt_by: Option<AuthorPayload>,
    /// The log's segments with their text, oldest first (one with
    /// `--segment`); absent from a list, whose rows carry no log.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) log: Option<Vec<SegmentPayload>>,
    /// Active agent-written handoffs for this session, newest first; absent
    /// from a list, whose rows carry no handoffs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) handoffs: Option<Vec<HandoffPayload>>,
    /// Whether the table view prints each segment's text (`--log`,
    /// `--segment`) or only the table of contents.
    #[serde(skip)]
    pub(crate) log_text: bool,
}

impl SessionPayload {
    pub(crate) fn new(
        record: &SessionRecord,
        control: Option<&SessionControl>,
        kin: Kin<'_>,
    ) -> Self {
        Self {
            id: record.id.to_string(),
            short_id: None,
            status: record.status.as_str(),
            forgotten: None,
            project: record.project.to_string(),
            topics: strings(record.topics.as_slice()),
            related: strings(&record.related),
            links: record
                .links
                .iter()
                .map(|link| LinkPayload {
                    kind: link.kind.as_str(),
                    session: link.session.to_string(),
                    title: kin.titles.get(&link.session).cloned(),
                })
                .collect(),
            children: kin.children.iter().map(ChildPayload::from).collect(),
            terms: record.terms.iter().map(TermPayload::from).collect(),
            provider: record.provider.to_string(),
            host: record.host.to_string(),
            created: record.created,
            updated: record.updated,
            title: record.title.clone(),
            cwd: record.cwd.clone(),
            started: record.started,
            on_since: record.on_since,
            scribed_through: record.scribed_through.clone(),
            passes: record.passes,
            next_open: record.next_open,
            summary: record.summary.clone(),
            goals: record.goals.clone(),
            outcome: String::new(),
            next: record.next.clone(),
            on: control.is_some_and(|control| control.on),
            due: control.is_some_and(|control| control.due),
            failures: control.map_or(0, |control| control.consecutive_failures),
            last_error: None,
            last_failed: None,
            // A time on a switch without failures is the wait of a chat
            // with nothing to read, which is no retry.
            retry_after: control
                .filter(|control| control.consecutive_failures > 0)
                .and_then(|control| control.retry_after),
            active: record.active,
            keep_active: record.keep_active,
            active_change: record.active_change.as_ref().map(ActiveChangePayload::from),
            cataloged_by: record.cataloged_by.as_ref().map(CatalogedByPayload::from),
            rebuilt_by: record.rebuilt_by.as_ref().map(AuthorPayload::from),
            log: None,
            handoffs: None,
            log_text: false,
        }
    }

    /// With its active handoff entries, newest first, for `session show`.
    pub(crate) fn with_handoffs<'a>(
        mut self,
        handoffs: impl IntoIterator<Item = &'a Entry>,
    ) -> Self {
        self.handoffs = Some(handoffs.into_iter().map(HandoffPayload::from).collect());
        self
    }

    /// With its latest failed pass, shown while its switch counts failures.
    pub(crate) fn with_pass_failure(mut self, failure: Option<&PassFailure>) -> Self {
        if let Some(failure) = failure.filter(|_| self.failures > 0) {
            self.last_error = Some(failure.code.clone());
            self.last_failed = Some(failure.at);
        }
        self
    }

    /// With when it was forgotten.
    pub(crate) fn with_forgotten(mut self, at: Option<Timestamp>) -> Self {
        self.forgotten = at;
        self
    }

    /// With its `s-<n>`.
    pub(crate) fn with_number(mut self, number: Option<std::num::NonZeroU64>) -> Self {
        self.short_id = number.map(|number| format!("s-{number}"));
        self
    }

    /// With `segments` as its `log`: a `show` carries the whole log, or the
    /// one segment asked for.
    pub(crate) fn with_log<'a>(mut self, segments: impl IntoIterator<Item = &'a Segment>) -> Self {
        self.log = Some(segments.into_iter().map(SegmentPayload::from).collect());
        self
    }
}

/// One row of `session list --tree`. Its JSON is the session's alone: the
/// nesting is in each session's `links` and `children`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct TreeRow {
    /// How deep it nests: 0 for a root.
    #[serde(skip)]
    pub(crate) depth: usize,
    /// The session it nests under, if it has one in the list.
    #[serde(skip)]
    pub(crate) parent: Option<String>,
    pub(crate) session: SessionPayload,
}

/// A chat that missed messages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SavedPayload {
    session: String,
    /// How many messages were saved.
    messages: usize,
}

/// A chat that could not be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FailedPayload {
    session: String,
    error_code: &'static str,
}

/// `scribe session catch-up`. Field names are a contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CatchUpPayload {
    /// Recorded Claude Code chats read to their end.
    chats: usize,
    /// Those that missed messages.
    saved: Vec<SavedPayload>,
    /// Recorded chats with no transcript on this host.
    no_transcript: usize,
    /// Those that could not be read.
    failed: Vec<FailedPayload>,
}

impl CatchUpPayload {
    /// The payload of `done`.
    pub(crate) fn new(done: &CaughtUp) -> Self {
        Self {
            chats: done.chats,
            saved: done
                .saved
                .iter()
                .map(|(session, messages)| SavedPayload {
                    session: session.to_string(),
                    messages: *messages,
                })
                .collect(),
            no_transcript: done.no_transcript,
            failed: done
                .failed
                .iter()
                .map(|chat| FailedPayload {
                    session: chat.session.to_string(),
                    error_code: chat.code,
                })
                .collect(),
        }
    }

    /// The run's error when a chat could not be read.
    pub(crate) fn failure(&self) -> Option<CliError> {
        let failed: Vec<_> = self
            .failed
            .iter()
            .map(|chat| format!("{} {}", chat.session, chat.error_code))
            .collect();
        (!failed.is_empty()).then(|| {
            CliError::CatchUpFailed(format!(
                "{} chat(s) could not be read: {}; run 'scribe session catch-up' again to retry",
                failed.len(),
                failed.join(", ")
            ))
        })
    }
}

/// The run's error of a [`PassReport`] when any pass failed, naming each
/// failed session, code and short reason; `None` when none did.
pub(crate) fn pass_failure(report: &PassReport) -> Option<crate::error::CliError> {
    let failed: Vec<String> = report
        .passes
        .iter()
        .filter_map(|pass| {
            let code = pass.error_code?;
            let reason = pass.error.as_deref().unwrap_or("reason unavailable");
            Some(format!("{} {code}: {reason}", pass.session))
        })
        .collect();
    (!failed.is_empty()).then(|| {
        if report.catalog {
            return CliError::PassFailed(format!(
                "{} session catalog(s) failed: {}; the switch stays due; {}",
                failed.len(),
                failed.join(", "),
                report.writer.catalog_retry()
            ));
        }
        CliError::PassFailed(format!(
            "{} session pass(es) failed: {}; {}",
            failed.len(),
            failed.join(", "),
            report.writer.pass_retry()
        ))
    })
}

/// Render a `session list` result.
pub(crate) fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    items: &[SessionPayload],
    active_column: ActiveColumn,
    total: usize,
    warnings: &[WarningPayload],
) -> Result {
    let json = envelope("sessions", items, total, warnings);
    let mode = sink.terminal().mode();
    let active = active_column.is_shown();
    sink.emit(&json, |_| {
        let list_ids = list_shorts(mode, shorts);
        let columns = with_active(session_columns(), active, 2);
        let rows = items
            .iter()
            .map(|payload| session_row(payload, active, list_ids.as_deref(), mode, now))
            .collect();
        table(mode, columns, rows)
    })
}

/// Render a `session list --tree` result.
pub(crate) fn list_tree<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    rows: &[TreeRow],
    active_column: ActiveColumn,
    total: usize,
    warnings: &[WarningPayload],
) -> Result {
    let json = envelope("sessions", rows, total, warnings);
    let mode = sink.terminal().mode();
    let active = active_column.is_shown();
    sink.emit(&json, |_| {
        let list_ids = list_shorts(mode, shorts);
        let columns = with_active(session_tree_columns(), active, 3);
        let table_rows = rows
            .iter()
            .map(|row| tree_row(row, list_ids.as_deref(), active, mode, now))
            .collect();
        table(mode, columns, table_rows)
    })
}

/// Render a single session (`session show` and session write verbs).
pub(crate) fn show<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    session: &SessionPayload,
) -> Result {
    emit_wrapped_detail(sink, now, session, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => session_plain(out, shorts, now, session),
        Mode::Table => session_detail(out, session),
    })
}

/// Render `session show` for a handoff-only session.
pub(crate) fn show_handoffs<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    session: &SessionHandoffsPayload,
) -> Result {
    emit_wrapped_detail(sink, now, session, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => session_handoffs_plain(out, shorts, session),
        Mode::Table => session_handoffs_detail(out, session),
    })
}

/// A session pass's report: a table or tab-separated lines, one per
/// session passed, or `{"passes": [...], "remaining": n}`. Nothing passed
/// prints nothing but the JSON object.
pub(crate) fn emit_pass<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    report: &PassReport,
) -> Result {
    for pass in &report.passes {
        for warning in &pass.warnings {
            sink.warn(&format!("session {}: {warning}", pass.session));
        }
    }
    for text in &report.notices {
        notice(sink, text);
    }
    let mode = sink.terminal().mode();
    sink.emit(report, |report| {
        let list_ids = list_shorts(mode, shorts);
        let rows = report
            .passes
            .iter()
            .map(|pass| pass_row(pass, list_ids.as_deref()))
            .collect();
        table(mode, pass_columns(), rows)
    })
}

/// Render a session pass prepare or apply result (always JSON).
pub(crate) fn emit_pass_step<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    value: &serde_json::Value,
) -> Result {
    sink.emit_text(value, |_| String::new())
}

/// Render `scribe session catch-up`.
pub(crate) fn emit_caught_up<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    done: &CatchUpPayload,
) -> Result {
    emit_detail(sink, now, done, |out, mode| {
        if mode == Mode::Json {
            return Ok(());
        }
        let messages: usize = done.saved.iter().map(|chat| chat.messages).sum();
        writeln!(out, "chats read:     {}", done.chats)?;
        writeln!(out, "messages saved: {messages}")?;
        writeln!(out, "no transcript:  {}", done.no_transcript)?;
        for chat in &done.saved {
            writeln!(out, "saved:          {} · {}", chat.session, chat.messages)?;
        }
        for chat in &done.failed {
            writeln!(
                out,
                "failed:         {} · {}",
                chat.session, chat.error_code
            )?;
        }
        Ok(())
    })
}

fn session_columns() -> Vec<Column> {
    vec![
        left("ID"),
        left("STATUS"),
        left("DUE").optional(2),
        left("PROJECT").optional(1),
        cut("TOPICS").optional(0),
        left("UPDATED"),
        cut("TITLE"),
    ]
}

fn session_tree_columns() -> Vec<Column> {
    vec![
        left("ID"),
        left("PARENT"),
        left("STATUS"),
        left("DUE").optional(2),
        left("PROJECT").optional(1),
        cut("TOPICS").optional(0),
        left("UPDATED"),
        cut("TITLE"),
    ]
}

fn pass_columns() -> Vec<Column> {
    vec![
        left("SESSION"),
        left("RESULT"),
        left("CODE"),
        right("PASSES"),
        right("TERMS DROPPED"),
    ]
}

/// `columns` with an `ACTIVE` column inserted at `at` when `active`.
fn with_active(mut columns: Vec<Column>, active: bool, at: usize) -> Vec<Column> {
    if active {
        columns.insert(at, left("ACTIVE"));
    }
    columns
}

/// A `session list --tree` row: the session's row with its parent after
/// the id; in a table the title is indented two spaces per level.
fn tree_row(
    row: &TreeRow,
    shorts: Option<&ShortIds>,
    active: bool,
    mode: Mode,
    now: OffsetDateTime,
) -> Vec<Cell> {
    let mut cells = session_row(&row.session, active, shorts, mode, now);
    cells.insert(
        1,
        Cell::plain(
            row.parent
                .as_deref()
                .map_or_else(|| String::from("-"), |parent| shown_id(parent, shorts)),
        ),
    );
    if mode == Mode::Table
        && let Some(title) = cells.last_mut()
    {
        title.text = format!("{}{}", "  ".repeat(row.depth), title.text);
    }
    cells
}

/// A session's list row; `active` adds its `active` column after the
/// status (`session list --include-inactive`). `shorts` is set for a
/// non-JSON output: it shows the display id. Plain and JSON output
/// keep the full instant; the `updated` cell is the short UTC time
/// in table mode (see [`list_timestamp`]).
fn session_row(
    payload: &SessionPayload,
    active: bool,
    shorts: Option<&ShortIds>,
    mode: Mode,
    now: OffsetDateTime,
) -> Vec<Cell> {
    let updated = list_timestamp(payload.updated, mode, now);
    let mut cells = vec![
        Cell::plain(shown_id(&payload.id, shorts)),
        Cell::plain(payload.status),
        Cell {
            text: yes_no(payload.due).to_owned(),
            role: due_role(payload.due),
        },
        Cell::plain(payload.project.clone()),
        Cell::plain(joined(&payload.topics)),
        Cell::plain(updated),
        Cell::plain(one_line(&payload.title)),
    ];
    if active {
        cells.insert(
            2,
            Cell {
                text: yes_no(payload.active).to_owned(),
                role: if payload.active {
                    Role::Neutral
                } else {
                    Role::Muted
                },
            },
        );
    }
    cells
}

fn pass_row(payload: &PassPayload, shorts: Option<&ShortIds>) -> Vec<Cell> {
    vec![
        Cell::plain(shown_id(&payload.session, shorts)),
        Cell {
            text: payload.result.to_owned(),
            role: if payload.result == "failed" {
                Role::Warn
            } else {
                Role::Neutral
            },
        },
        Cell::plain(payload.error_code.unwrap_or("-")),
        Cell::plain(
            payload
                .passes
                .map_or_else(|| String::from("-"), |count| count.to_string()),
        ),
        Cell::plain(payload.dropped_terms.to_string()),
    ]
}

/// One plain-mode `handoff` line.
fn handoff_plain(out: &mut Detail, handoff: &HandoffPayload) -> fmt::Result {
    writeln!(
        out,
        "handoff\t{}\t{}\t{}\t{}",
        handoff.id,
        author(&handoff.author),
        timestamp(handoff.created),
        format_args!(
            "{}{}",
            handoff
                .handoff_mode
                .map_or(String::new(), |mode| format!("mode: {} ", mode.as_str())),
            one_line(&handoff.content)
        )
    )
}

fn session_plain(
    out: &mut Detail,
    shorts: &ShortIds,
    now: OffsetDateTime,
    session: &SessionPayload,
) -> fmt::Result {
    writeln!(
        out,
        "{}",
        plain_line(&session_row(session, false, Some(shorts), Mode::Plain, now))
    )?;
    if let Some(at) = session.forgotten {
        writeln!(out, "forgotten\t{}", timestamp(at))?;
    }
    for handoff in session.handoffs.iter().flatten() {
        handoff_plain(out, handoff)?;
    }
    for segment in session.log.iter().flatten() {
        writeln!(
            out,
            "segment\t{}\t{}\t{}\t{}\t{}",
            segment.number,
            segment.state,
            timestamp(segment.from),
            timestamp(segment.to),
            one_line(&segment.heading)
        )?;
    }
    Ok(())
}

fn session_handoffs_plain(
    out: &mut Detail,
    shorts: &ShortIds,
    session: &SessionHandoffsPayload,
) -> fmt::Result {
    let latest = session
        .handoffs
        .first()
        .map_or_else(|| String::from("-"), |handoff| timestamp(handoff.created));
    writeln!(
        out,
        "{}\thandoff-only\t{}\t{}\t-\t{}\tno session record",
        shown_id(&session.id, Some(shorts)),
        yes_no(session.due),
        session.project,
        latest
    )?;
    for handoff in &session.handoffs {
        handoff_plain(out, handoff)?;
    }
    Ok(())
}

fn session_detail(out: &mut Detail, session_payload: &SessionPayload) -> fmt::Result {
    let clock = out.clock();
    field(out, "id", &session_payload.id)?;
    if let Some(short) = &session_payload.short_id {
        field(out, "short id", short)?;
    }
    field(out, "title", or_dash(&session_payload.title))?;
    field(out, "status", session_payload.status)?;
    if let Some(at) = session_payload.forgotten {
        field(out, "forgotten", &clock.time(at))?;
    }
    field(out, "active", yes_no(session_payload.active))?;
    field(out, "keep active", yes_no(session_payload.keep_active))?;
    let change = session_payload.active_change.as_ref().map_or_else(
        || String::from("-"),
        |change| {
            format!(
                "{} {} by {}:{} ({}){}",
                clock.time(change.at),
                change.route,
                change.by.kind,
                change.by.name,
                one_line(&change.reason),
                change
                    .cite
                    .as_ref()
                    .map_or_else(String::new, |cite| format!(", cite {cite}"))
            )
        },
    );
    field(out, "change", &change)?;
    let cataloged = session_payload.cataloged_by.as_ref().map_or_else(
        || String::from("-"),
        |payload| {
            format!(
                "{} by {}:{}",
                clock.time(payload.at),
                payload.by.kind,
                payload.by.name
            )
        },
    );
    field(out, "cataloged", &cataloged)?;
    field(out, "on", yes_no(session_payload.on))?;
    field_role(
        out,
        "due",
        yes_no(session_payload.due),
        due_role(session_payload.due),
    )?;
    if session_payload.failures > 0 {
        let last = match (&session_payload.last_error, session_payload.last_failed) {
            (Some(code), Some(at)) => format!(", last {code} at {}", clock.time(at)),
            _ => String::new(),
        };
        field(
            out,
            "failures",
            &format!("{}{last}", session_payload.failures),
        )?;
        if let Some(at) = session_payload.retry_after {
            field(out, "retry after", &clock.time(at))?;
        }
    }
    field(out, "project", &session_payload.project)?;
    field(out, "topics", &joined(&session_payload.topics))?;
    field(out, "related", &joined(&session_payload.related))?;
    let links: Vec<String> = session_payload
        .links
        .iter()
        .map(|link| match &link.title {
            Some(title) => format!("{} {} ({})", link.kind, link.session, one_line(title)),
            None => format!("{} {}", link.kind, link.session),
        })
        .collect();
    field(out, "links", &joined_lines(&links))?;
    let children: Vec<String> = session_payload
        .children
        .iter()
        .map(|payload| {
            format!(
                "{} {} ({})",
                payload.session,
                payload.kind,
                one_line(&payload.title)
            )
        })
        .collect();
    field(out, "children", &joined_lines(&children))?;
    field(out, "provider", &session_payload.provider)?;
    field(out, "host", &session_payload.host)?;
    field(out, "cwd", &session_payload.cwd)?;
    field(out, "started", &clock.time(session_payload.started))?;
    field(out, "on since", &clock.time(session_payload.on_since))?;
    field(out, "updated", &clock.time(session_payload.updated))?;
    field(out, "passes", &session_payload.passes.to_string())?;
    field(out, "next open", &session_payload.next_open.to_string())?;
    field(
        out,
        "through",
        session_payload.scribed_through.as_deref().unwrap_or("-"),
    )?;
    // One line per term: the phrase, then the user's defining words.
    let terms: Vec<String> = session_payload
        .terms
        .iter()
        .map(|term| {
            format!(
                "{}: \"{}\" (message {})",
                term.term, term.said, term.message
            )
        })
        .collect();
    field(out, "terms", &joined_lines(&terms))?;
    if let Some(handoffs) = session_payload
        .handoffs
        .as_deref()
        .filter(|handoff| !handoff.is_empty())
    {
        session_handoffs(out, handoffs)?;
    }
    for (name, text) in [
        ("Summary", &session_payload.summary),
        ("Goals", &session_payload.goals),
        ("Next", &session_payload.next),
    ] {
        writeln!(out)?;
        writeln!(out, "## {name}")?;
        out.body(or_dash(text))?;
    }
    session_log(out, session_payload)
}

fn session_handoffs_detail(out: &mut Detail, payload: &SessionHandoffsPayload) -> fmt::Result {
    field(out, "id", &payload.id)?;
    field(
        out,
        "record",
        if payload.on || payload.due {
            "none (handoff only; no catalog record yet)"
        } else {
            "none (handoff only; session was not switched on)"
        },
    )?;
    field(out, "on", yes_no(payload.on))?;
    field_role(out, "due", yes_no(payload.due), due_role(payload.due))?;
    field(out, "project", &payload.project)?;
    session_handoffs(out, &payload.handoffs)
}

fn session_handoffs(out: &mut Detail, handoffs: &[HandoffPayload]) -> fmt::Result {
    let clock = out.clock();
    writeln!(out)?;
    writeln!(out, "## Handoffs")?;
    for payload in handoffs {
        writeln!(out)?;
        out.body(&format!(
            "### {} · {} · {}",
            payload.id,
            author(&payload.author),
            clock.time(payload.created)
        ))?;
        if let Some(mode) = payload.handoff_mode {
            writeln!(out, "mode: {}", mode.as_str())?;
        }
        out.body(payload.content.trim_end())?;
    }
    Ok(())
}

fn session_log(out: &mut Detail, payload: &SessionPayload) -> fmt::Result {
    let clock = out.clock();
    let log = payload.log.as_deref().unwrap_or_default();
    writeln!(out)?;
    writeln!(out, "## Log")?;
    if log.is_empty() {
        writeln!(out, "-")?;
        return Ok(());
    }
    // The table of contents: one line per segment.
    for segment in log {
        out.body(&format!(
            "{:>3}  {:<6}  {}  {}  {}",
            segment.number,
            segment.state,
            clock.time(segment.from),
            clock.time(segment.to),
            one_line(&segment.heading)
        ))?;
    }
    if payload.log_text {
        for segment in log {
            writeln!(out)?;
            out.body(&format!("### {}. {}", segment.number, segment.heading))?;
            out.body(or_dash(&segment.text))?;
        }
    }
    Ok(())
}
