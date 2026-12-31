//! The deterministic sides of the session-pass job.

mod crew;
mod selection;

use scribe_tools::activity_output;
use scribe_tools::session_distill::{
    PassMessage, SessionAnswer, SessionHeader, SessionWindowInput,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;

use super::{
    Config, Conversation, Ctx, Job, Known, Label, MemoryTally, Nothing, PassError, PassPayload,
    PassReport, PassRunError, PortError, Redactor, SessionControl, SessionId, SessionRecord,
    Window, control, memory, pass, refuse_forgotten,
};
use crate::Provider;
use crate::app::session::Writer;
use crate::app::session::pass::{PassWrite, SummaryGate};
use crate::app::session::rule::pass::window_digest;
use crate::app::tag::ConfigReads;
use crate::app::tag::{check_agent_author, config_and_redactor};
use crate::config::voice::{ModelUse, Voice};
use crate::runtime::error::ANTIGRAVITY_ORBIT_JOBS;
use crate::session::Summaries;
use selection::ProbeMode;

pub use crew::{CrewDraw, CrewPool};

/// How long after a job's first prepare a later session or window may start.
/// A window started before the cutoff may still take three 300-second
/// activity attempts (the first model, the alternate model after a timeout,
/// and one correction), and the routine's timeout leaves room for them. The
/// first window of a run always starts.
pub const PASS_START_BY_SECONDS: i64 = 50;

/// The most deferred sessions a notice names.
const MAX_DEFERRED_NAMED: usize = 5;

/// Select due sessions, or explicitly name switched-on sessions.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SessionPassInput {
    /// Empty selects due sessions. Named sessions bypass due and backoff.
    pub sessions: Vec<SessionId>,
    /// Resolve named session prefixes.
    pub resolve: bool,
    /// Maximum distinct sessions to admit.
    pub max_sessions: Option<usize>,
    /// Stop starting windows at this Unix time.
    pub deadline_epoch_s: Option<i64>,
    /// The `scribe-session-catalog` job's mode: one named session with a
    /// catalog switch, no start cutoff, audited as `session catalog`.
    pub catalog: Option<CatalogSelection>,
    /// Set by the plugin backend while session windows are bound to their
    /// transcript's provider (`session_provider_only`): the providers that
    /// have a crew. Automatic selection skips the other providers' sessions,
    /// and each window's capture exclusions keep only its own provider's
    /// entries and candidates. Never read from the job's input.
    #[serde(skip)]
    pub bound_providers: Option<Vec<Provider>>,
    /// Set by Scribe's own worker: the provider whose chats this run
    /// summarises, while that provider's summary switch is on. A run without
    /// it is Orbit's plugin's, which summarises a provider only while its
    /// switch was never set (docs/design/worker/2_design.md §9). Never read
    /// from a job's input.
    #[serde(skip)]
    pub worker: Option<Provider>,
}

/// What the `scribe-session-catalog` job passes to each prepare, from its
/// `begin` step.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogSelection {
    /// The agent cataloging it, named on the audit lines.
    pub author: crate::AuthorName,
    /// An explicit first-record project. If omitted, use the saved catalog
    /// project or transcript attribution.
    #[serde(default)]
    pub project: Option<crate::Project>,
}

/// Prepare one window or settle one session without a model.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrepareInput {
    /// Session selection, used on the first iteration.
    #[serde(flatten)]
    pub selection: SessionPassInput,
    /// The previous iteration's cursor (a single fan-in result).
    pub progress: Vec<Progress>,
}

/// The continuation field of an apply result.
#[derive(Debug, Deserialize)]
pub struct Progress {
    cursor: Cursor,
}

/// Job-local continuation and remaining session budget. Prepare and apply
/// return it sealed and refuse one whose fields no longer match the seal.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Cursor {
    sessions: Vec<SessionId>,
    next: usize,
    tally: Tally,
    remaining: usize,
    /// No session or window but the run's first starts at or after this
    /// Unix time.
    #[serde(default)]
    start_by: Option<i64>,
    /// The catalog job's selection, bound for the whole run: a continuation
    /// carries the one `select` validated, never one the caller supplies.
    #[serde(default)]
    catalog: Option<CatalogSelection>,
    #[serde(default)]
    seal: String,
}

impl Cursor {
    fn pending(&self) -> usize {
        self.remaining
            .saturating_add(self.sessions.len().saturating_sub(self.next))
    }

    fn fields(&self) -> CursorFields<'_> {
        CursorFields {
            sessions: &self.sessions,
            next: self.next,
            tally: &self.tally,
            remaining: self.remaining,
            start_by: self.start_by,
            catalog: &self.catalog,
        }
    }

    fn seal_of(&self) -> String {
        seal("cursor", &json!(self.fields()))
    }

    fn advance(&mut self) {
        self.next += 1;
        self.tally = Tally::default();
    }

    /// Refuse a cursor that is not exactly one prepare or apply returned.
    fn checked<E>(self) -> Result<Self, PassRunError<E>> {
        if self.seal == self.seal_of() {
            Ok(self)
        } else {
            Err(PassRunError::Input(
                "the pass cursor was changed since scribe returned it",
            ))
        }
    }
}

impl Serialize for Cursor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Sealed<'a> {
            #[serde(flatten)]
            fields: CursorFields<'a>,
            seal: String,
        }
        Sealed {
            fields: self.fields(),
            seal: self.seal_of(),
        }
        .serialize(serializer)
    }
}

/// The sealed fields of a [`Cursor`].
#[derive(Serialize)]
struct CursorFields<'a> {
    sessions: &'a [SessionId],
    next: usize,
    tally: &'a Tally,
    remaining: usize,
    start_by: Option<i64>,
    // Omitted when absent, so a normal pass's seal is the one it always had.
    #[serde(skip_serializing_if = "Option::is_none")]
    catalog: &'a Option<CatalogSelection>,
}

/// Caps across windows of the same session.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Tally {
    candidates: usize,
    writes: usize,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    written_by_tag: std::collections::BTreeMap<String, usize>,
    memory: usize,
    windows: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guard: Option<memory::Guard>,
}

impl Tally {
    fn after<E>(job: &Job<'_, E>) -> Self {
        Self {
            candidates: job.candidate_slots,
            writes: pass::MAX_COLLECTED.saturating_sub(job.legacy_writes_used),
            written_by_tag: job.written_by_tag.clone(),
            memory: job.memory.slots,
            windows: job.windows,
            guard: job.guard.clone(),
        }
    }
}

impl Default for Tally {
    fn default() -> Self {
        Self {
            candidates: pass::MAX_CANDIDATES,
            writes: pass::MAX_COLLECTED,
            written_by_tag: std::collections::BTreeMap::new(),
            memory: memory::MAX_PER_PASS,
            windows: 0,
            guard: None,
        }
    }
}

/// Optimistic basis from prepare. Carries no transcript text. `digest`
/// binds the transcript window; `seal` binds every other field and the
/// cursor the window was prepared with, so apply and fail refuse a changed
/// value.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Basis {
    session_id: SessionId,
    #[serde(with = "time::serde::rfc3339::option")]
    expected_updated: Option<OffsetDateTime>,
    expected_through: Option<String>,
    switch: SessionControl,
    window_end_uuid: String,
    last_window: bool,
    digest: String,
    /// The stems of the `now` items the window request listed to the model
    /// (2_design.md §15.5): a close may name only one of these, however
    /// many items the store holds when apply reconstructs the window.
    #[serde(default)]
    memory_stems: Vec<String>,
    /// The catalog job's selection, so apply and fail catalog with it.
    #[serde(default)]
    catalog: Option<CatalogSelection>,
    /// This window was discovered without a hook's due flag.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    catch_up: bool,
    /// Prepared while bound to the transcript's provider: apply rebuilds the
    /// window's exclusions from that provider's records only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    provider_bound: bool,
    /// Prepared for Scribe's own worker: the counter of the provider's
    /// summary switch then. A basis without it is the plugin's. Apply
    /// refuses either once the switch no longer gives that turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summaries: Option<u32>,
    #[serde(default)]
    cursor_seal: String,
    #[serde(default)]
    seal: String,
}

impl Basis {
    /// The transcript provider of the stored switch this window was prepared
    /// under; the seal binds it.
    #[must_use]
    pub fn provider(&self) -> Provider {
        self.switch.provider
    }

    /// Whether this window was prepared bound to its transcript's provider.
    #[must_use]
    pub fn provider_bound(&self) -> bool {
        self.provider_bound
    }

    /// The catalog job's selection this window was prepared under.
    #[must_use]
    pub fn catalog(&self) -> Option<&CatalogSelection> {
        self.catalog.as_ref()
    }

    /// The session this window was prepared for.
    #[must_use]
    pub fn session(&self) -> &SessionId {
        &self.session_id
    }

    /// Whose turn this window was prepared in, as its writes require the
    /// provider's summary switch to stand.
    fn gate(&self) -> SummaryGate {
        SummaryGate {
            provider: self.switch.provider,
            changes: self.summaries,
        }
    }

    /// What must still stand for a failure of this window to be recorded.
    fn current(&self) -> Current<'_> {
        Current {
            switch: &self.switch,
            updated: self.expected_updated,
            check_record: true,
            summaries: Some(self.gate()),
        }
    }

    fn failure_due(&self) -> FailureDue {
        FailureDue::of(self.catch_up)
    }

    fn seal_of(&self) -> String {
        let fields = self.sealed_fields(true);
        if self.catch_up {
            seal("catch-up basis", &fields)
        } else {
            seal("basis", &fields)
        }
    }

    /// The seal an earlier scribe computed over a basis, before
    /// `memory_stems` joined the sealed fields. It only recognizes such a
    /// basis to name the remedy; the basis is never accepted.
    fn earlier_seal_of(&self) -> String {
        seal("basis", &self.sealed_fields(false))
    }

    fn sealed_fields(&self, with_stems: bool) -> Value {
        let updated = self.expected_updated.and_then(|at| {
            at.format(&time::format_description::well_known::Rfc3339)
                .ok()
        });
        let mut fields = vec![
            json!(self.session_id),
            json!(updated),
            json!(self.expected_through),
            json!(self.switch),
            json!(self.window_end_uuid),
            json!(self.last_window),
            json!(self.digest),
        ];
        if with_stems {
            fields.push(json!(self.memory_stems));
        }
        fields.push(json!(self.catalog));
        // Sealed only when set, so an unbound basis keeps its seal.
        if self.provider_bound {
            fields.push(json!("provider_bound"));
        }
        // Sealed only when set, so the plugin's basis keeps its seal.
        if let Some(changes) = self.summaries {
            fields.push(json!(["summaries", changes]));
        }
        fields.push(json!(self.cursor_seal));
        Value::Array(fields)
    }

    fn sealed(mut self) -> Self {
        self.seal = self.seal_of();
        self
    }

    /// Refuse a basis that is not exactly one prepare returned. A basis
    /// sealed by an earlier scribe, which listed no `now` items, is refused
    /// with the route to prepare again: it carries no list a close could be
    /// checked against, so it is never accepted.
    fn checked<E>(self) -> Result<Self, PassRunError<E>> {
        if self.seal == self.seal_of() {
            Ok(self)
        } else if !self.catch_up
            && self.memory_stems.is_empty()
            && self.seal == self.earlier_seal_of()
        {
            Err(PassRunError::Input(
                "the prepared basis came from an earlier scribe version; run prepare again for this session",
            ))
        } else {
            Err(PassRunError::Input(
                "the prepared basis was changed since scribe returned it",
            ))
        }
    }
}

/// Whether an unmarked failure should acquire a durable due flag.
#[derive(Clone, Copy)]
enum FailureDue {
    MarkDue,
    ProbeAgain,
}

impl FailureDue {
    /// A catch-up window is found again by probing, so it takes no due flag.
    fn of(catch_up: bool) -> Self {
        if catch_up {
            Self::ProbeAgain
        } else {
            Self::MarkDue
        }
    }
}

/// A selected window, model-free settlement, or end of the run.
#[derive(Debug, Serialize)]
pub struct Prepared {
    /// End the job's loop.
    pub done: bool,
    /// Exactly one window for distillation when true.
    pub needs_model: bool,
    /// Passes settled or left waiting without a model.
    pub settled: Vec<PassPayload>,
    /// Remaining work and slot counts.
    pub cursor: Cursor,
    /// Required for apply or failure backoff.
    pub basis: Option<Basis>,
    /// Bounded, redacted input for the distill activity.
    pub window_request: Option<Value>,
}

/// Apply a first answer, retry one refusal, or carry a model-free cursor.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyInput {
    /// Basis from prepare. Null for a model-free step.
    pub basis: Option<Basis>,
    /// Cursor from prepare.
    pub cursor: Cursor,
    /// First distillation result.
    #[serde(default)]
    pub answer: Option<ActivityAnswer<SessionAnswer>>,
    /// The alternate model's result for the same window, after the first
    /// model timed out. Read only when `answer` holds none, so a window
    /// commits at most one of the two.
    #[serde(default)]
    pub alternate_answer: Option<ActivityAnswer<SessionAnswer>>,
    /// The crew the first attempt ran on, for the attempt report.
    #[serde(default)]
    pub crew: Option<String>,
    /// The crew the alternate attempt ran on, for the attempt report.
    #[serde(default)]
    pub alternate_crew: Option<String>,
    /// Header compression result.
    #[serde(default)]
    pub header: Option<ActivityAnswer<SessionHeader>>,
    /// The crew the header compression ran on, for the attempt report.
    #[serde(default)]
    pub header_crew: Option<String>,
    /// Whole-window retry result.
    #[serde(default)]
    pub retry_answer: Option<ActivityAnswer<SessionAnswer>>,
    /// Only the final attempt may use deterministic repair.
    #[serde(default)]
    pub repair: bool,
    /// The first apply's status, when this is the final attempt.
    pub previous_status: Option<ApplyStatus>,
    /// The first refusal, included in the final diagnostic.
    pub correction: Option<String>,
}

/// A CLI answer or the position-aligned results of an Orbit activity.
///
/// An activity's result is its step output: the model's answer beside Orbit's
/// record of the invocation. Each is read as the answer alone
/// ([`scribe_tools::activity_output`]); the answer type still refuses any
/// field the model itself adds. The record's provider and duration are kept
/// beside it for the attempt report.
#[derive(Debug)]
pub struct ActivityAnswer<T> {
    /// A supplied answer is one result; a fan-in is the first worker's
    /// result followed by a skipped worker.
    results: Vec<Option<(T, Invocation)>>,
}

impl<T> ActivityAnswer<T> {
    /// Whether the first result holds an answer, as [`Self::answered`]
    /// would return one; a failed or skipped worker holds none.
    #[must_use]
    pub fn is_answered(&self) -> bool {
        self.results.first().is_some_and(Option::is_some)
    }

    /// Every position's record of its invocation, `None` for a failed or
    /// skipped worker; empty for a CLI answer.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn invocations(&self) -> Vec<Option<&Invocation>> {
        self.results
            .iter()
            .map(|result| result.as_ref().map(|(_, invocation)| invocation))
            .collect()
    }

    /// Every position's answer, `None` for a failed or skipped worker.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn into_results(self) -> Vec<Option<T>> {
        self.results
            .into_iter()
            .map(|result| result.map(|(answer, _)| answer))
            .collect()
    }

    /// The first result with Orbit's record of its invocation.
    pub(crate) fn answered(self) -> Option<(T, Invocation)> {
        self.results.into_iter().next().flatten()
    }
}

impl<'de, T: serde::de::DeserializeOwned> Deserialize<'de> for ActivityAnswer<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let parse = |value: Value| {
            let invocation = Invocation::of(&value);
            activity_output::from_output(value)
                .map(|answer| (answer, invocation))
                .map_err(serde::de::Error::custom)
        };
        let results = if let Value::Array(results) = value {
            results
                .into_iter()
                .map(|result| {
                    if result.is_null() {
                        Ok(None)
                    } else {
                        parse(result).map(Some)
                    }
                })
                .collect::<Result<_, _>>()?
        } else {
            vec![Some(parse(value)?)]
        };
        Ok(Self { results })
    }
}

/// Orbit's record of one agent invocation, read from beside the answer in
/// its step output: never the answer's text. Empty for a CLI answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Invocation {
    /// The provider Orbit ran (`claude`, `codex`, ...).
    pub provider: Option<String>,
    /// The attempt's wall-clock duration in milliseconds.
    pub duration_ms: Option<u64>,
}

impl Invocation {
    fn of(output: &Value) -> Self {
        let Some(object) = output
            .as_object()
            .filter(|object| object.contains_key("response_result_fields"))
        else {
            return Self::default();
        };
        Self {
            provider: object
                .get("provider")
                .and_then(Value::as_str)
                .map(bounded_name),
            duration_ms: object.get("duration_ms").and_then(Value::as_u64),
        }
    }
}

/// Apply status, cursor and at most one targeted retry request.
#[derive(Debug, Serialize)]
pub struct ApplyOutput {
    /// Outcome of the check.
    pub status: ApplyStatus,
    /// Continuation used by the next prepare.
    pub cursor: Cursor,
    /// The checked window or failure report.
    pub pass: Option<PassPayload>,
    /// Stable failure code, or null.
    pub error_code: Option<&'static str>,
    /// Stable refusal detail for the retry.
    pub correction: Option<String>,
    /// Header compression request on a header-only refusal.
    pub header_request: Option<Value>,
    /// Corrected request on a full-window refusal.
    pub window_request: Option<Value>,
    /// The crew whose answer this apply checked, which a correction
    /// retry reuses; null when no model answered.
    pub answered_by: Option<String>,
    /// The model attempts this step settles, each reported once per window.
    pub attempts: Vec<ModelAttempt>,
    #[serde(skip)]
    pub(crate) persisted_targets: Vec<String>,
    #[serde(skip)]
    pub(crate) memory_targets: Vec<String>,
}

impl ApplyOutput {
    fn new(status: ApplyStatus, cursor: Cursor) -> Self {
        Self {
            status,
            cursor,
            pass: None,
            error_code: None,
            correction: None,
            header_request: None,
            window_request: None,
            answered_by: None,
            attempts: Vec::new(),
            persisted_targets: Vec::new(),
            memory_targets: Vec::new(),
        }
    }

    fn reported(mut self, mut payload: PassPayload, job: &mut Job<'_, impl PortError>) -> Self {
        payload.windows = usize::from(self.status == ApplyStatus::Written);
        self.error_code = payload.error_code;
        self.pass = Some(payload);
        self.persisted_targets = std::mem::take(&mut job.persisted_targets);
        self.memory_targets = std::mem::take(&mut job.memory.targets);
        self
    }
}

/// One model attempt at a window: which crew and provider ran it, how long
/// it took, and how it ended. Ids and codes only, never model text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelAttempt {
    /// `first`, `alternate` (the other model after a first-attempt
    /// timeout), `correction` (the whole-window retry) or `header` (the
    /// header compression).
    pub stage: &'static str,
    /// The crew the attempt ran on; null when the caller named none.
    pub crew: Option<String>,
    /// The provider Orbit ran; null when Orbit recorded no invocation.
    pub provider: Option<String>,
    /// The attempt's wall-clock duration; null when not recorded.
    pub duration_ms: Option<u64>,
    /// `written`, `failed`, `retry_header` or `retry_window` for an
    /// answer, a model failure code (`model_timeout`, ...) for none, or
    /// `no_answer` when a retry returned nothing.
    pub outcome: &'static str,
}

impl ModelAttempt {
    fn new(stage: &'static str, crew: Option<&str>, invocation: Option<&Invocation>) -> Self {
        Self {
            stage,
            crew: crew.map(bounded_name),
            provider: invocation.and_then(|invocation| invocation.provider.clone()),
            duration_ms: invocation.and_then(|invocation| invocation.duration_ms),
            outcome: "no_answer",
        }
    }

    fn ended(mut self, outcome: &'static str) -> Self {
        self.outcome = outcome;
        self
    }
}

/// What `session-pass-fail` reports: the failure it recorded, if its basis
/// was still current, and the model attempts that failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FailReport {
    /// The failed pass; null when the basis was no longer current.
    pub pass: Option<PassPayload>,
    /// The first and alternate attempts that returned no answer.
    pub attempts: Vec<ModelAttempt>,
}

/// Whether to retry a window whose first model attempt failed with the
/// other model, before the session backs off.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FailoverInput {
    /// The first attempt's position-aligned worker errors.
    pub errors: Vec<Option<String>>,
    /// The alternate crew prepare drew; null or empty when there is none.
    pub crew: Option<String>,
}

/// The failover decision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FailoverOutput {
    /// Run the alternate attempt.
    pub retry: bool,
    /// The crew to run it on; null when `retry` is false.
    pub crew: Option<String>,
    /// The first attempt's failure code; null when it did not fail.
    pub error_code: Option<&'static str>,
}

/// Result of checking one window.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyStatus {
    /// Model-free step.
    Idle,
    /// The window committed.
    Written,
    /// The pass failed or the optimistic basis expired.
    Failed,
    /// Compress only the header.
    RetryHeader,
    /// Retry the full window with a correction.
    RetryWindow,
}

impl ApplyStatus {
    /// The status's wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Written => "written",
            Self::Failed => "failed",
            Self::RetryHeader => "retry_header",
            Self::RetryWindow => "retry_window",
        }
    }
}

/// How a session answer fares under the retry rules. The status a retry
/// reports needs only this classification; [`retry_request`] builds the
/// payload for a refused answer.
pub(crate) enum RetryDecision {
    Written,
    Header,
    Window,
}

pub(crate) enum RetryRequest {
    Header(Value),
    Window(Value),
}

/// An Orbit activity failed after prepare selected a window.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailInput {
    /// Current prepared basis, or null when no activity was pending.
    pub basis: Option<Basis>,
    /// Stable, allowlisted model failure code. Without one, the code is
    /// read from `errors`.
    pub error_code: Option<String>,
    /// Optional diagnostic, redacted and bounded before use.
    pub reason: Option<String>,
    /// The failed fan-in's position-aligned worker errors (Orbit's
    /// `fan_in.errors`): null for a worker that succeeded or was skipped.
    #[serde(default)]
    pub errors: Vec<Option<String>>,
    /// The alternate attempt's worker errors, when the first attempt timed
    /// out and the other model was tried; its code is the failure's.
    #[serde(default)]
    pub alternate_errors: Vec<Option<String>>,
    /// The crew the first attempt ran on, for the attempt report.
    #[serde(default)]
    pub crew: Option<String>,
    /// The crew the alternate attempt ran on, for the attempt report.
    #[serde(default)]
    pub alternate_crew: Option<String>,
}

enum Preparation {
    Skip,
    NeedsModel,
    Settled(Box<PassPayload>),
    Window(Box<(Basis, Value)>),
}

/// A session this prepare may work on.
#[derive(Clone, Copy)]
struct Admitted {
    /// Whose turn its window is prepared in; `None` for a pass by hand.
    gate: Option<SummaryGate>,
    /// Selected automatically with no hook's due flag.
    catch_up: bool,
}

/// What must stand as it did at prepare for a failure to be recorded.
struct Current<'a> {
    switch: &'a SessionControl,
    updated: Option<OffsetDateTime>,
    /// Whether `updated` is compared; not when the record cannot be read.
    check_record: bool,
    summaries: Option<SummaryGate>,
}

/// The answers one apply checks, routed: the first model's answer, else
/// the alternate model's, never both.
struct Routed {
    basis: Option<Basis>,
    cursor: Cursor,
    first: Option<SessionAnswer>,
    header: Option<SessionHeader>,
    retry_answer: Option<SessionAnswer>,
    repair: bool,
    previous_status: Option<ApplyStatus>,
    correction: Option<String>,
}

/// Retry the same window once with the alternate crew when, and only when,
/// the first attempt timed out and an alternate crew was drawn. Any other
/// failure backs the session off as before.
#[must_use]
pub fn failover(input: FailoverInput) -> FailoverOutput {
    let error_code = input
        .errors
        .into_iter()
        .flatten()
        .next()
        .map(|error| model_code(None, Some(&error)));
    let crew = input
        .crew
        .map(|crew| crew.trim().to_owned())
        .filter(|crew| !crew.is_empty())
        .filter(|_| error_code == Some("model_timeout"));
    FailoverOutput {
        retry: crew.is_some(),
        crew: crew.as_deref().map(bounded_name),
        error_code,
    }
}

/// A crew or provider name echoed into a report, bounded.
fn bounded_name(name: &str) -> String {
    name.chars().take(64).collect()
}

/// The stable model code for an activity failure: an allowlisted
/// `error_code`, else the class Orbit's failure message names.
pub(crate) fn model_code(error_code: Option<&str>, message: Option<&str>) -> &'static str {
    match error_code {
        Some("model_timeout") => return "model_timeout",
        Some("model_unavailable") => return "model_unavailable",
        Some("model_malformed") => return "model_malformed",
        Some("model_failed") => return "model_failed",
        _ => {}
    }
    let Some(message) = message.map(str::to_ascii_lowercase) else {
        return "model_failed";
    };
    if [
        "[provider_unavailable]",
        "[provider_capacity",
        "[provider_limit]",
    ]
    .iter()
    .any(|marker| message.contains(marker))
    {
        "model_unavailable"
    } else if wall_clock_expired(&message) {
        "model_timeout"
    } else {
        "model_failed"
    }
}

/// Whether a lowercased failure message reports an expired wall clock, the
/// `cli subprocess exceeded <n>s wall-clock timeout` an activity reports
/// when its clock runs out. Other timeout wording, such as an invalid
/// timeout configuration, names no expiry and never authorizes a retry.
fn wall_clock_expired(message: &str) -> bool {
    message.contains("exceeded")
        && (message.contains("wall-clock") || message.contains("wall clock"))
}

pub(crate) fn fail<E: PortError>(
    ctx: &Ctx<'_, E>,
    host: &Label,
    input: FailInput,
) -> Result<FailReport, PassRunError<E>> {
    let FailInput {
        basis,
        error_code,
        reason,
        errors,
        alternate_errors,
        crew,
        alternate_crew,
    } = input;
    let mut report = FailReport {
        pass: None,
        attempts: Vec::new(),
    };
    let Some(basis) = basis else {
        return Ok(report);
    };
    let basis = basis.checked()?;
    // A failure whose turn has passed is not recorded.
    let gate = basis.gate();
    if !gate.admits(ctx.store.read().sessions().summaries(gate.provider)?) {
        return Ok(report);
    }
    let (config, redactor) = config_and_redactor(ctx, PassRunError::Port)?;
    let first_error = errors.into_iter().flatten().next();
    let alternate_error = alternate_errors.into_iter().flatten().next();
    // The last attempt's failure is the window's: after a first-attempt
    // timeout, the alternate model's.
    let code = model_code(
        error_code.as_deref(),
        alternate_error
            .as_deref()
            .or(first_error.as_deref())
            .or(reason.as_deref()),
    );
    // A first or alternate attempt is reported here, once; a correction or
    // header attempt that returned nothing is reported by the final apply.
    if crew.is_some() {
        report.attempts.push(
            ModelAttempt::new("first", crew.as_deref(), None)
                .ended(model_code(None, first_error.as_deref())),
        );
    }
    if alternate_crew.is_some() {
        report.attempts.push(
            ModelAttempt::new("alternate", alternate_crew.as_deref(), None)
                .ended(model_code(None, alternate_error.as_deref())),
        );
    }
    let reason = match (reason, first_error, alternate_error) {
        (Some(reason), ..) => reason,
        (None, Some(first), Some(alternate)) => format!(
            "{}: {first}; then {}: {alternate}",
            crew.as_deref().unwrap_or("first model"),
            alternate_crew.as_deref().unwrap_or("alternate model"),
        ),
        (None, Some(error), None) | (None, None, Some(error)) => error,
        (None, None, None) => "the model failed".into(),
    };
    let failure = PassError::new(code, reason);
    let Some(retry_after) = record_failure(
        ctx,
        &basis.session_id,
        &basis.current(),
        basis.failure_due(),
        code,
    )?
    else {
        return Ok(report);
    };
    let job = new_job(
        ctx,
        host,
        &basis.session_id,
        &basis.switch,
        &config,
        &redactor,
        &Tally::default(),
    );
    let mut payload = job.failure_payload(failure);
    payload.retry_after = Some(retry_after);
    report.pass = Some(payload);
    Ok(report)
}

/// The named sessions, resolved when asked.
fn named<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: &SessionPassInput,
) -> Result<Vec<SessionId>, PassRunError<E>> {
    let mut named = input.sessions.clone();
    if input.resolve {
        for id in &mut named {
            match ctx.store.read().sessions().resolve(id) {
                Ok(resolved) => *id = resolved,
                Err(crate::Error::SessionNotFound { .. }) => {}
                Err(err) => return Err(err.into()),
            }
        }
    }
    Ok(named)
}

/// How many sessions one run may admit.
fn admit_max(input: &SessionPassInput, named: &[SessionId]) -> usize {
    if named.is_empty() {
        input
            .max_sessions
            .unwrap_or(pass::MAX_PER_RUN)
            .min(pass::MAX_PER_RUN)
    } else {
        input.max_sessions.unwrap_or(named.len())
    }
}

/// Refuse a catalog selection a catalog run could not use: a reserved
/// author, anything but exactly one named session, or a session whose switch
/// is not a catalog switch. Run when the run is selected and again on every
/// continuation.
fn check_catalog<E: PortError>(
    catalog: &CatalogSelection,
    named: &[SessionId],
    state: &crate::ControlState,
) -> Result<(), PassRunError<E>> {
    check_agent_author(&catalog.author)?;
    let [id] = named else {
        return Err(PassRunError::Input(
            "a catalog run names exactly one session",
        ));
    };
    if state
        .get(id)
        .is_some_and(|switch| switch.cataloged_by.is_none())
    {
        return Err(PassRunError::Input(
            "a catalog run needs the session's catalog switch",
        ));
    }
    Ok(())
}

/// Refuse a continuation the selection could not have produced: more
/// sessions than the run admits, a repeated or unnamed session, a position
/// past its end, or a catalog selection other than the one the run began
/// with. The seal covers the rest.
fn check_progress<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: &SessionPassInput,
    cursor: Cursor,
) -> Result<Cursor, PassRunError<E>> {
    let cursor = cursor.checked()?;
    if input.catalog != cursor.catalog {
        return Err(PassRunError::Input(
            "the catalog selection does not match the pass cursor",
        ));
    }
    let named = named(ctx, input)?;
    let unique: std::collections::BTreeSet<&SessionId> = cursor.sessions.iter().collect();
    if cursor.next > cursor.sessions.len()
        || unique.len() != cursor.sessions.len()
        || cursor.sessions.len() > admit_max(input, &named)
        || (!named.is_empty() && cursor.sessions.iter().any(|id| !named.contains(id)))
    {
        return Err(PassRunError::Input(
            "the pass cursor does not match the session selection",
        ));
    }
    if let Some(catalog) = &cursor.catalog {
        check_catalog(catalog, &named, &ctx.store.read().sessions().control()?)?;
    }
    Ok(cursor)
}

fn select<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: &SessionPassInput,
    probes: ProbeMode,
) -> Result<Cursor, PassRunError<E>> {
    let named = named(ctx, input)?;
    for id in &named {
        refuse_forgotten(ctx.store, id)?;
    }
    let max = admit_max(input, &named);
    let mut cursor = Cursor {
        catalog: input.catalog.clone(),
        ..Cursor::default()
    };
    if named.is_empty() && input.catalog.is_none() {
        // A provider whose chats are not this caller's to summarise is left
        // out whole: neither selected nor counted as waiting.
        let ours = our_providers(ctx, input.worker)?;
        selection::automatic(
            ctx,
            max,
            probes,
            selection::Providers {
                ours: &ours,
                bound: input.bound_providers.as_deref(),
            },
            &mut cursor,
        )?;
    } else {
        let state = ctx.store.read().sessions().control()?;
        if let Some(catalog) = &input.catalog {
            check_catalog(catalog, &named, &state)?;
        }
        let chosen = control::chosen(&state, &named).map_err(PassRunError::SessionNotOn)?;
        cursor.remaining = chosen.len().saturating_sub(max);
        cursor.sessions = chosen.into_iter().take(max).map(|(id, _)| id).collect();
    }
    Ok(cursor)
}

/// The providers whose chats are this caller's to summarise now.
fn our_providers<E: PortError>(
    ctx: &Ctx<'_, E>,
    worker: Option<Provider>,
) -> crate::Result<Vec<Provider>> {
    let mut ours = Vec::new();
    for provider in Provider::ALL {
        if turn(ctx, worker, provider)?.is_some() {
            ours.push(provider);
        }
    }
    Ok(ours)
}

/// Whose turn `provider`'s chats are for this caller, as the write gate of a
/// window prepared now; `None` when they are not this caller's to summarise.
/// Orbit's plugin has the turn while the switch was never set, and Scribe's
/// own worker while it is on for the worker's provider
/// (docs/design/worker/2_design.md §9).
fn turn<E: PortError>(
    ctx: &Ctx<'_, E>,
    worker: Option<Provider>,
    provider: Provider,
) -> crate::Result<Option<SummaryGate>> {
    let switch = ctx.store.read().sessions().summaries(provider)?;
    let changes = match (worker, switch.position) {
        (None, Summaries::NeverSet) => None,
        (Some(own), Summaries::On) if own == provider => Some(switch.changes),
        (None, Summaries::On | Summaries::Off)
        | (Some(_), Summaries::NeverSet | Summaries::On | Summaries::Off) => return Ok(None),
    };
    Ok(Some(SummaryGate { provider, changes }))
}

pub(crate) fn prepare<E: PortError>(
    ctx: &Ctx<'_, E>,
    host: &Label,
    input: PrepareInput,
) -> Result<Prepared, PassRunError<E>> {
    let cursor = match input.progress.into_iter().next() {
        Some(progress) => check_progress(ctx, &input.selection, progress.cursor)?,
        None => {
            let mut cursor = select(ctx, &input.selection, ProbeMode::Advance)?;
            // The job's run starts here: later sessions and windows start
            // only before the cutoff. A catalog has no deadline, and
            // Scribe's own worker keeps its own limits.
            if input.selection.catalog.is_none() && input.selection.worker.is_none() {
                cursor.start_by = Some(
                    ctx.clock
                        .now()
                        .unix_timestamp()
                        .saturating_add(PASS_START_BY_SECONDS),
                );
            }
            cursor
        }
    };
    prepare_one(ctx, host, &input.selection, cursor, None)
}

pub(crate) fn settle_only<E: PortError>(
    ctx: &Ctx<'_, E>,
    host: &Label,
    selection: SessionPassInput,
    provider: Provider,
) -> Result<PassReport, PassRunError<E>> {
    // Read before anything is settled: it only words the notices, and a
    // read error after the loop would hide what the loop wrote.
    let writer = Writer::of(ctx, provider)?;
    let writers = [Provider::ClaudeCode, Provider::Codex, Provider::Antigravity]
        .map(|provider| Ok((provider, Writer::of(ctx, provider)?)))
        .into_iter()
        .collect::<crate::Result<Vec<_>>>()?;
    let mut cursor = select(ctx, &selection, ProbeMode::Preview)?;
    let mut passes = Vec::new();
    let loaded = ctx.store.read().sessions().loaded()?;
    let mut ready: Vec<(Provider, Vec<SessionId>)> = Vec::new();
    let mut pending = 0;
    loop {
        let prepared = prepare_one(ctx, host, &selection, cursor, Some(provider))?;
        cursor = prepared.cursor;
        passes.extend(prepared.settled);
        if prepared.done {
            break;
        }
        if prepared.needs_model {
            pending += 1;
            if let Some(id) = cursor.sessions.get(cursor.next) {
                let provider = loaded
                    .control
                    .get(id)
                    .map_or(provider, |control| control.provider);
                if let Some((_, ids)) = ready.iter_mut().find(|(item, _)| *item == provider) {
                    if !selection.sessions.is_empty() {
                        ids.push(id.clone());
                    }
                } else {
                    let ids = if selection.sessions.is_empty() {
                        Vec::new()
                    } else {
                        vec![id.clone()]
                    };
                    ready.push((provider, ids));
                }
            }
            cursor.advance();
        }
    }
    let remaining = cursor.pending() + pending;
    let (deferred, unread) = if selection.sessions.is_empty() {
        let ours = our_providers(ctx, selection.worker)?;
        let read = ctx.store.read();
        let loaded = read.sessions().loaded()?;
        let failures = read.sessions().pass_failures()?;
        let now = ctx.clock.now();
        (
            deferred(&loaded, &failures, &ours, now),
            unread(&loaded, &ours, now),
        )
    } else {
        (String::new(), 0)
    };
    let all_unset = writers.iter().all(|(_, writer)| *writer == Writer::Orbit);
    let mut notices = if pending > 0 {
        let writers = ready
            .iter()
            .map(|(item, ids)| {
                (
                    *item,
                    writers
                        .iter()
                        .find(|(provider, _)| provider == item)
                        .map_or(Writer::Orbit, |(_, writer)| *writer),
                    ids,
                )
            })
            .collect::<Vec<_>>();
        if all_unset {
            let forced = ready
                .iter()
                .flat_map(|(_, ids)| ids.iter().cloned())
                .collect::<Vec<_>>();
            vec![writer.pass_ready(provider, &forced)]
        } else {
            writers
                .into_iter()
                .map(|(item, writer, ids)| format!("{item}: {}", writer.pass_ready(item, ids)))
                .collect()
        }
    } else if passes.is_empty() {
        vec![if remaining == 0 {
            writer.none_due(provider)
        } else if unread >= remaining {
            format!("{remaining} due session pass(es) waiting for a transcript with a message")
        } else if unread > 0 {
            let backoff = if deferred.is_empty() {
                String::new()
            } else {
                format!("; retry backoff: {deferred}")
            };
            format!(
                "{remaining} due session pass(es) waiting, {unread} of them for a transcript \
                 with a message{backoff}"
            )
        } else if deferred.is_empty() {
            format!("{remaining} due session pass(es) waiting for retry backoff")
        } else {
            format!("{remaining} due session pass(es) waiting for retry backoff: {deferred}")
        }]
    } else {
        Vec::new()
    };
    if !deferred.is_empty() && (pending > 0 || !passes.is_empty()) {
        notices.push(format!("deferred by retry backoff: {deferred}"));
    }
    Ok(PassReport {
        passes,
        remaining,
        notices,
        catalog: false,
        switch_written: false,
        persisted_targets: Vec::new(),
        memory_targets: Vec::new(),
        writer,
    })
}

/// The switched-on sessions whose failures defer their next automatic pass,
/// soonest retry first: each with its last error, failure count and retry
/// time. Empty when none is deferred.
fn deferred(
    loaded: &scribe_store::LoadedSessions,
    failures: &std::collections::BTreeMap<SessionId, crate::session::PassFailure>,
    ours: &[Provider],
    now: OffsetDateTime,
) -> String {
    let mut waiting: Vec<(OffsetDateTime, &SessionId, &SessionControl)> = loaded
        .control
        .sessions
        .iter()
        // A session that waits for something to read has not failed.
        .filter(|(id, switch)| {
            switch.on
                && switch.consecutive_failures > 0
                && !loaded.forgotten.contains_key(*id)
                && ours.contains(&switch.provider)
        })
        .filter_map(|(id, switch)| {
            switch
                .retry_after
                .filter(|at| now < *at)
                .map(|at| (at, id, switch))
        })
        .collect();
    waiting.sort_by(|left, right| (left.0, left.1).cmp(&(right.0, right.1)));
    let mut named: Vec<String> = waiting
        .iter()
        .take(MAX_DEFERRED_NAMED)
        .map(|(at, id, switch)| {
            let code = failures
                .get(*id)
                .map_or("failed", |failure| failure.code.as_str());
            let at = at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default();
            format!(
                "{id} {code} after {} failure(s), retry at {at}",
                switch.consecutive_failures
            )
        })
        .collect();
    if waiting.len() > MAX_DEFERRED_NAMED {
        named.push(format!("and {} more", waiting.len() - MAX_DEFERRED_NAMED));
    }
    named.join("; ")
}

/// How many switched-on sessions wait for something to read: no failure,
/// only no transcript, or none with a message, when a pass last looked.
fn unread(loaded: &scribe_store::LoadedSessions, ours: &[Provider], now: OffsetDateTime) -> usize {
    loaded
        .control
        .sessions
        .iter()
        .filter(|(id, switch)| {
            !loaded.forgotten.contains_key(*id)
                && ours.contains(&switch.provider)
                && control::waits(switch, now)
        })
        .count()
}

fn prepare_one<E: PortError>(
    ctx: &Ctx<'_, E>,
    host: &Label,
    selection: &SessionPassInput,
    cursor: Cursor,
    cli_provider: Option<Provider>,
) -> Result<Prepared, PassRunError<E>> {
    let mut result = Prepared {
        done: false,
        needs_model: false,
        settled: Vec::new(),
        cursor,
        basis: None,
        window_request: None,
    };
    let Some(id) = next_session(ctx, selection, &result.cursor) else {
        result.done = true;
        return Ok(result);
    };
    let found = ctx.store.read().sessions().loaded()?;
    let Some(switch) = found.control.get(&id).filter(|switch| switch.on) else {
        result.cursor.advance();
        return Ok(result);
    };
    let previous = found.records.iter().find(|record| record.id == id);
    let Some(admitted) = admit(ctx, selection, cli_provider, switch, previous)? else {
        result.cursor.advance();
        return Ok(result);
    };
    let config = ctx.store.read().tags().config()?;
    // A transcript-only CLI pass can determine whether it needs model work
    // before resolving any credential variables for settlement or preparation.
    let transcript_only = cli_provider == Some(Provider::Antigravity)
        && Writer::of(ctx, Provider::Antigravity)? == Writer::Orbit;
    let redactor = if transcript_only {
        Redactor::default()
    } else {
        ctx.redaction
            .redactor(&config)
            .map_err(PassRunError::Port)?
    };
    let corrupt = found
        .skipped
        .iter()
        .find(|(sid, _)| sid.as_ref() == Some(&id))
        .map(|(_, skipped)| skipped.error.to_string());
    let check_record = corrupt.is_none();
    let tally = &result.cursor.tally;
    let mut job = new_job(ctx, host, &id, switch, &config, &redactor, tally).for_window(
        previous,
        selection.catalog.as_ref(),
        selection.bound_providers.is_some(),
        admitted.gate,
    );
    let data = read_from_mark(&mut job, corrupt, previous);
    let settlement_redactor;
    if transcript_only {
        if matches!(&data, Ok(Some((data, offset))) if *offset < data.conversation.len()) {
            return Err(PassRunError::Input(ANTIGRAVITY_ORBIT_JOBS));
        }
        settlement_redactor = ctx
            .redaction
            .redactor(&config)
            .map_err(PassRunError::Port)?;
        job.redactor = &settlement_redactor;
    }
    let selected = data.and_then(|data| {
        choose(
            &mut job,
            selection,
            &result.cursor,
            admitted,
            &found.records,
            previous,
            data,
        )
    });
    match selected {
        Ok(Preparation::Skip) => result.cursor.advance(),
        Ok(Preparation::NeedsModel) => result.needs_model = true,
        Ok(Preparation::Window(window)) => {
            let (basis, request) = *window;
            result.needs_model = true;
            result.basis = Some(basis);
            result.window_request = Some(request);
        }
        Ok(Preparation::Settled(mut payload)) => {
            payload.windows = 0;
            // A waiting unread session stays due and returns to the queue,
            // so count it as remaining just like the backoff branch below.
            if payload.result == "waiting" {
                result.cursor.remaining += 1;
            }
            result.settled.push(*payload);
            result.cursor.advance();
        }
        // The switch changed while this prepare ran: the chat is no longer
        // this caller's, and nothing is recorded for it.
        Err(err) if err.code == "summaries_changed" => result.cursor.advance(),
        Err(err) => {
            let current = Current {
                switch,
                updated: previous.map(|record| record.updated),
                check_record,
                summaries: admitted.gate,
            };
            let due = FailureDue::of(admitted.catch_up);
            let mut payload = back_off(&job, &current, due, err)?;
            payload.windows = 0;
            result.cursor.remaining += 1;
            result.settled.push(payload);
            result.cursor.advance();
        }
    }
    Ok(result)
}

/// The session the cursor stands on, or `None` when the run has no more to
/// prepare: the sessions, the run's cutoff or the caller's deadline are spent.
fn next_session<E>(
    ctx: &Ctx<'_, E>,
    selection: &SessionPassInput,
    cursor: &Cursor,
) -> Option<SessionId> {
    // The earlier of the run's cutoff and the caller's deadline. The run's
    // first window always starts; once a session or window has been
    // handled, nothing new starts after the cutoff.
    let cutoff = match (cursor.start_by, selection.deadline_epoch_s) {
        (Some(other_left), Some(byte)) => Some(other_left.min(byte)),
        (left, right) => left.or(right),
    };
    let started = cursor.next > 0 || cursor.tally.windows > 0;
    let expired = started && cutoff.is_some_and(|at| ctx.clock.now().unix_timestamp() >= at);
    cursor
        .sessions
        .get(cursor.next)
        .cloned()
        .filter(|_| !expired)
}

/// How this prepare may work on a switched-on session, or `None` when it
/// leaves the session alone: not this caller's turn, backed off, or already
/// final with no hook asking for another pass.
fn admit<E: PortError>(
    ctx: &Ctx<'_, E>,
    selection: &SessionPassInput,
    cli_provider: Option<Provider>,
    switch: &SessionControl,
    previous: Option<&SessionRecord>,
) -> crate::Result<Option<Admitted>> {
    // A pass by hand calls no model and is nobody's turn to refuse. Any
    // other prepare leaves a chat alone whose provider is not its caller's
    // to summarise: it settles nothing for it and prepares no window.
    let gate = if cli_provider.is_some() {
        None
    } else {
        let Some(gate) = turn(ctx, selection.worker, switch.provider)? else {
            return Ok(None);
        };
        Some(gate)
    };
    let automatic = selection.sessions.is_empty();
    let catch_up = automatic && !switch.due;
    if (automatic && switch.retry_after.is_some_and(|at| ctx.clock.now() < at))
        || (catch_up && (switch.final_pass || selection::is_final(previous)))
    {
        return Ok(None);
    }
    Ok(Some(Admitted { gate, catch_up }))
}

/// The transcript and where its next window starts, or `None` when there is
/// no transcript or message to read. `corrupt` is why the stored record could
/// not be read.
fn read_from_mark<E: PortError>(
    job: &mut Job<'_, E>,
    corrupt: Option<String>,
    previous: Option<&SessionRecord>,
) -> Result<Option<(Conversation, usize)>, PassError> {
    if let Some(error) = corrupt {
        return Err(PassError::new("store_corrupt", error));
    }
    let Some(data) = job.read_transcript()? else {
        return Ok(None);
    };
    let offset = data.start_after(previous.and_then(|record| record.scribed_through.as_deref()))?;
    Ok(Some((data, offset)))
}

/// What the transcript leaves this prepare to do: skip the session, settle it
/// without a model, leave it for a job to distill, or hand a model its next
/// window.
fn choose<E: PortError>(
    job: &mut Job<'_, E>,
    selection: &SessionPassInput,
    cursor: &Cursor,
    admitted: Admitted,
    records: &[SessionRecord],
    previous: Option<&SessionRecord>,
    data: Option<(Conversation, usize)>,
) -> Result<Preparation, PassError> {
    let settled = |payload| Preparation::Settled(Box::new(payload));
    let Some((data, offset)) = data else {
        if admitted.catch_up {
            selection::report_probe_skip(job.id, "transcript_unavailable");
            return Ok(Preparation::Skip);
        }
        let queued = selection.sessions.is_empty();
        return job
            .nothing_new(previous, Nothing::Unread { queued })
            .map(settled);
    };
    if offset >= data.conversation.len() {
        if admitted.catch_up {
            return Ok(Preparation::Skip);
        }
        return job.nothing_new(previous, Nothing::Unchanged).map(settled);
    }
    // Only a pass by hand has no turn.
    if admitted.gate.is_none() {
        return Ok(Preparation::NeedsModel);
    }
    let known = Known::new(records);
    let Some(window) = job.next_window(previous, &known, &data, None)? else {
        return job.nothing_new(previous, Nothing::Unchanged).map(settled);
    };
    let basis = Basis {
        session_id: job.id.clone(),
        expected_updated: previous.map(|record| record.updated),
        expected_through: previous.and_then(|record| record.scribed_through.clone()),
        switch: job.switch.clone(),
        window_end_uuid: window.through.clone(),
        last_window: window.last,
        digest: window_digest(
            &data.messages,
            &window.request.messages,
            &data.cwd,
            &window.through,
        ),
        memory_stems: window
            .request
            .memory_now
            .iter()
            .map(|item| item.stem.clone())
            .collect(),
        catalog: selection.catalog.clone(),
        catch_up: admitted.catch_up,
        provider_bound: job.provider_bound,
        summaries: admitted.gate.and_then(|gate| gate.changes),
        cursor_seal: cursor.seal_of(),
        seal: String::new(),
    }
    .sealed();
    Ok(Preparation::Window(Box::new((
        basis,
        masked_input(&window.request, job.redactor),
    ))))
}

/// The failed payload of a session this prepare could not work on. A store or
/// transcript error backs the session off like any failed pass, so the next
/// run moves on to the sessions after it.
fn back_off<E: PortError>(
    job: &Job<'_, E>,
    current: &Current<'_>,
    due: FailureDue,
    err: PassError,
) -> crate::Result<PassPayload> {
    let retry_after = if err.code == "record_changed" {
        None
    } else {
        record_failure(job.ctx, job.id, current, due, err.code)?
    };
    let mut payload = job.failure_payload(err);
    payload.retry_after = retry_after;
    Ok(payload)
}

pub(crate) fn apply<E: PortError>(
    ctx: &Ctx<'_, E>,
    host: &Label,
    input: ApplyInput,
) -> Result<ApplyOutput, PassRunError<E>> {
    let ApplyInput {
        basis,
        cursor,
        answer,
        alternate_answer,
        crew,
        alternate_crew,
        header,
        header_crew,
        retry_answer,
        repair,
        previous_status,
        correction,
    } = input;
    // The first model's answer wins; the alternate's is read only when the
    // first returned none, so the window commits at most one of them. The
    // basis refuses a second commit of the same window either way.
    let (first, answered_by, first_attempts) =
        match (answer.and_then(ActivityAnswer::answered), alternate_answer) {
            (Some((answer, invocation)), _) => (
                Some(answer),
                crew.clone(),
                vec![ModelAttempt::new(
                    "first",
                    crew.as_deref(),
                    Some(&invocation),
                )],
            ),
            (None, alternate) => match alternate.and_then(ActivityAnswer::answered) {
                Some((answer, invocation)) => (
                    Some(answer),
                    alternate_crew.clone(),
                    vec![
                        ModelAttempt::new("first", crew.as_deref(), None).ended("model_timeout"),
                        ModelAttempt::new(
                            "alternate",
                            alternate_crew.as_deref(),
                            Some(&invocation),
                        ),
                    ],
                ),
                None => (None, None, Vec::new()),
            },
        };
    let header = header.and_then(ActivityAnswer::answered);
    let retry_answer = retry_answer.and_then(ActivityAnswer::answered);
    let mut stage_attempt = match previous_status {
        Some(ApplyStatus::RetryWindow) if repair => Some(ModelAttempt::new(
            "correction",
            answered_by.as_deref(),
            retry_answer.as_ref().map(|(_, invocation)| invocation),
        )),
        Some(ApplyStatus::RetryHeader) if repair => Some(ModelAttempt::new(
            "header",
            header_crew.as_deref(),
            header.as_ref().map(|(_, invocation)| invocation),
        )),
        _ => None,
    };
    let retried = retry_answer.is_some();
    let compressed = header.is_some();
    let mut output = apply_routed(
        ctx,
        host,
        Routed {
            basis,
            cursor,
            first,
            header: header.map(|(header, _)| header),
            retry_answer: retry_answer.map(|(answer, _)| answer),
            repair,
            previous_status,
            correction,
        },
    )?;
    let outcome = output.status.as_str();
    output.attempts = if repair {
        // The final apply reports only its own stage's attempt.
        stage_attempt
            .take()
            .map(|attempt| {
                let answered = match attempt.stage {
                    "correction" => retried,
                    _ => compressed,
                };
                if answered {
                    attempt.ended(outcome)
                } else {
                    attempt
                }
            })
            .into_iter()
            .collect()
    } else if output.status == ApplyStatus::Idle {
        Vec::new()
    } else {
        let mut attempts = first_attempts;
        if let Some(last) = attempts.last_mut() {
            last.outcome = outcome;
        }
        attempts
    };
    output.answered_by = answered_by;
    Ok(output)
}

fn apply_routed<E: PortError>(
    ctx: &Ctx<'_, E>,
    host: &Label,
    input: Routed,
) -> Result<ApplyOutput, PassRunError<E>> {
    let Routed {
        basis,
        cursor,
        first,
        header,
        retry_answer,
        repair,
        previous_status,
        correction,
    } = input;
    let (mut cursor, basis) = check_apply(cursor, basis, repair, previous_status)?;
    let Some(basis) = basis else {
        return Ok(ApplyOutput::new(ApplyStatus::Idle, cursor));
    };
    let id = &basis.session_id;
    // An answer whose turn has passed is refused before anything is read
    // for it: the provider's summary switch was set, or set again, since
    // the window was prepared. The write below checks again under the lock.
    let gate = basis.gate();
    if !gate.admits(ctx.store.read().sessions().summaries(gate.provider)?) {
        return Ok(turned(cursor));
    }
    let answer = if previous_status == Some(ApplyStatus::RetryWindow) {
        retry_answer
    } else {
        first.clone()
    };
    // A header retry needs both the first answer and the compressed header.
    let answer =
        answer.filter(|_| previous_status != Some(ApplyStatus::RetryHeader) || header.is_some());

    let found = ctx.store.read().sessions().loaded()?;
    let previous = found.records.iter().find(|record| &record.id == id);
    let known = Known::new(&found.records);
    let (config, redactor) = config_and_redactor(ctx, PassRunError::Port)?;
    let tally = &cursor.tally;
    let mut job = new_job(ctx, host, id, &basis.switch, &config, &redactor, tally).for_window(
        previous,
        basis.catalog.as_ref(),
        basis.provider_bound,
        Some(gate),
    );

    // The activity failed: its fallback recorded backoff (this records it
    // when nothing did), and the run moves on to the next session.
    let Some(mut answer) = answer else {
        let recorded = record_failure(
            ctx,
            id,
            &basis.current(),
            basis.failure_due(),
            "model_failed",
        )?;
        let report = recorded.map(|retry_after| {
            let failure = PassError::new(
                "model_failed",
                "the session distillation activity returned no answer",
            );
            (failure, Some(retry_after))
        });
        return Ok(failed_reply(cursor, &mut job, report));
    };
    if found.control.get(id) != Some(&basis.switch)
        || !basis.switch.on
        || found.forgotten.contains_key(id)
        || previous.map(|record| record.updated) != basis.expected_updated
    {
        return stale_reply(cursor, &mut job, &basis, previous);
    }
    let (data, window) = match replay_window(&mut job, &basis, previous, &known) {
        Ok(Some(replayed)) => replayed,
        Ok(None) => return stale_reply(cursor, &mut job, &basis, previous),
        Err(err) => return recorded_reply(cursor, &mut job, &basis, previous, err),
    };
    let conversation = &data.conversation[..window.end];
    let voice = || config.voice(ModelUse::SessionHeader);
    if let Some(status) = previous_status {
        check_status(
            status,
            first.as_ref(),
            conversation,
            &window.request,
            voice(),
        )?;
        if status == ApplyStatus::RetryHeader
            && let Some(header) = header
        {
            answer.replace_header(header);
        }
    }
    let checked = match pass::check(answer.clone(), conversation, &window.request) {
        Ok(distilled) => Ok(distilled),
        Err(_) if repair => pass::repair(answer, conversation, &window.request),
        Err(err) => {
            let refusal = super::short_reason(&redactor, &err.to_string());
            return Ok(refused_reply(
                cursor,
                &answer,
                conversation,
                &window.request,
                voice(),
                refusal,
                &redactor,
            ));
        }
    };
    let distilled = match checked {
        Ok(distilled) => distilled,
        Err(err) => {
            let reason = correction
                .map_or_else(|| err.to_string(), |first| format!("{first}; retry: {err}"));
            let failure = PassError::new("session_answer_invalid", reason);
            return recorded_reply(cursor, &mut job, &basis, previous, failure);
        }
    };
    let checkpoint = if basis.catch_up {
        PassWrite::CatchUpCheckpoint
    } else {
        PassWrite::Checkpoint
    };
    let record = match job.commit(previous, &data, &window, distilled, checkpoint) {
        Ok(record) => record,
        Err(err) if err.code == "record_changed" => {
            return stale_reply(cursor, &mut job, &basis, previous);
        }
        Err(err) if err.code == "summaries_changed" => return Ok(turned(cursor)),
        Err(err) => return recorded_reply(cursor, &mut job, &basis, previous, err),
    };
    let payload = job.payload("written", record.as_ref());
    if window.last {
        cursor.advance();
    } else {
        cursor.tally = Tally::after(&job);
    }
    Ok(ApplyOutput::new(ApplyStatus::Written, cursor).reported(payload, &mut job))
}

/// The checked cursor, and the basis of the window this apply has to check:
/// `None` when it has none, which is an idle step.
fn check_apply<E>(
    cursor: Cursor,
    basis: Option<Basis>,
    repair: bool,
    previous_status: Option<ApplyStatus>,
) -> Result<(Cursor, Option<Basis>), PassRunError<E>> {
    let cursor = cursor.checked()?;
    if repair {
        match previous_status {
            Some(ApplyStatus::RetryWindow | ApplyStatus::RetryHeader) => {}
            Some(ApplyStatus::Idle | ApplyStatus::Written | ApplyStatus::Failed) => {
                return Ok((cursor, None));
            }
            None => {
                return Err(PassRunError::Input(
                    "repair requires the first apply status",
                ));
            }
        }
    } else if previous_status.is_some() {
        return Err(PassRunError::Input(
            "previous_status requires a final retry",
        ));
    }
    let Some(basis) = basis else {
        return Ok((cursor, None));
    };
    let basis = basis.checked()?;
    if basis.cursor_seal != cursor.seal_of() {
        return Err(PassRunError::Input(
            "the pass cursor is not the one the basis was prepared with",
        ));
    }
    if cursor.sessions.get(cursor.next) != Some(&basis.session_id) {
        return Err(PassRunError::Input(
            "the pass cursor does not name the prepared session",
        ));
    }
    Ok((cursor, Some(basis)))
}

/// The window prepare read, rebuilt from the transcript; `None` when the
/// transcript no longer gives that window.
fn replay_window<E: PortError>(
    job: &mut Job<'_, E>,
    basis: &Basis,
    previous: Option<&SessionRecord>,
    known: &Known<'_>,
) -> Result<Option<(Conversation, Window)>, PassError> {
    let Some(data) = job.read_transcript()? else {
        return Ok(None);
    };
    let end = (basis.window_end_uuid.as_str(), basis.last_window);
    let mut window = match job.next_window(previous, known, &data, Some(end)) {
        Ok(Some(window))
            if window_digest(
                &data.messages,
                &window.request.messages,
                &data.cwd,
                &window.through,
            ) == basis.digest =>
        {
            window
        }
        Ok(_)
        | Err(PassError {
            code: "record_changed",
            ..
        }) => return Ok(None),
        Err(err) => return Err(err),
    };
    // The reconstruction read the live `now` items. A close may name only an
    // item the prepared request listed (2_design.md §15.5), so an item
    // another session added since prepare is dropped; the store still checks
    // each listed item under its write lock.
    window
        .request
        .memory_now
        .retain(|item| basis.memory_stems.contains(&item.stem));
    Ok(Some((data, window)))
}

/// The final attempt recomputes the first apply's status from the first
/// answer, so a forwarded status cannot skip the check or the retry.
fn check_status<E>(
    status: ApplyStatus,
    first: Option<&SessionAnswer>,
    conversation: &[PassMessage],
    request: &SessionWindowInput,
    voice: Voice,
) -> Result<(), PassRunError<E>> {
    let Some(first) = first else {
        return Err(PassRunError::Input(
            "a final retry requires the first session answer",
        ));
    };
    let recomputed = match retry_decision(first, conversation, request, voice) {
        RetryDecision::Written => ApplyStatus::Written,
        RetryDecision::Header => ApplyStatus::RetryHeader,
        RetryDecision::Window => ApplyStatus::RetryWindow,
    };
    if recomputed != status {
        return Err(PassRunError::Input(
            "previous_status is not the status of the first answer",
        ));
    }
    Ok(())
}

/// The reply to a refused first answer: the retry it gets, with why.
fn refused_reply(
    cursor: Cursor,
    answer: &SessionAnswer,
    conversation: &[PassMessage],
    request: &SessionWindowInput,
    voice: Voice,
    refusal: String,
    redactor: &Redactor,
) -> ApplyOutput {
    let retry = retry_request(answer, conversation, request, voice, &refusal, redactor);
    let (status, header_request, window_request) = match retry {
        RetryRequest::Header(request) => (ApplyStatus::RetryHeader, Some(request), None),
        RetryRequest::Window(request) => (ApplyStatus::RetryWindow, None, Some(request)),
    };
    let mut reply = ApplyOutput::new(status, cursor);
    reply.correction = Some(refusal);
    reply.header_request = header_request;
    reply.window_request = window_request;
    reply
}

/// Fail the window with `err`'s code and back the session off, so the next run
/// moves on to the sessions after it. A basis that is no longer current
/// records nothing and replies as [`stale_reply`].
fn recorded_reply<E: PortError>(
    cursor: Cursor,
    job: &mut Job<'_, E>,
    basis: &Basis,
    previous: Option<&SessionRecord>,
    err: PassError,
) -> Result<ApplyOutput, PassRunError<E>> {
    let Some(retry_after) = record_failure(
        job.ctx,
        &basis.session_id,
        &basis.current(),
        basis.failure_due(),
        err.code,
    )?
    else {
        return stale_reply(cursor, job, basis, previous);
    };
    Ok(failed_reply(cursor, job, Some((err, Some(retry_after)))))
}

/// The reply when the record or transcript no longer matches the basis.
fn stale_reply<E: PortError>(
    cursor: Cursor,
    job: &mut Job<'_, E>,
    basis: &Basis,
    previous: Option<&SessionRecord>,
) -> Result<ApplyOutput, PassRunError<E>> {
    // An explicit selection may start while not due. Keep that obligation if
    // the record changed in place. A different cursor can mean another writer
    // already finished the prepared window.
    let retry_after = if !basis.switch.due
        && previous.and_then(|record| record.scribed_through.as_ref())
            == basis.expected_through.as_ref()
    {
        record_failure(
            job.ctx,
            &basis.session_id,
            &Current {
                updated: previous.map(|record| record.updated),
                ..basis.current()
            },
            basis.failure_due(),
            "record_changed",
        )?
    } else {
        None
    };
    let failure = PassError::new(
        "record_changed",
        "the session record or transcript changed since it was loaded",
    );
    Ok(failed_reply(cursor, job, Some((failure, retry_after))))
}

/// The ending of a failed window: the session counts as remaining, the run
/// moves on, and `report` (the failure and its retry time) is reported when
/// there is one.
fn failed_reply(
    mut cursor: Cursor,
    job: &mut Job<'_, impl PortError>,
    report: Option<(PassError, Option<OffsetDateTime>)>,
) -> ApplyOutput {
    cursor.remaining += 1;
    cursor.advance();
    let reply = ApplyOutput::new(ApplyStatus::Failed, cursor);
    let Some((failure, retry_after)) = report else {
        return reply;
    };
    let mut payload = job.failure_payload(failure);
    payload.retry_after = retry_after;
    reply.reported(payload, job)
}

/// The reply to an answer whose turn has passed: nothing is written, not
/// even a failure, and the run moves on.
fn turned(mut cursor: Cursor) -> ApplyOutput {
    cursor.advance();
    let mut reply = ApplyOutput::new(ApplyStatus::Failed, cursor);
    reply.error_code = Some("summaries_changed");
    reply
}

/// Back the session off and keep `code` as its last error, in one write.
/// Returns when the next automatic attempt may start, or `None` when the
/// basis is no longer current: a fallback retried after a commit or another
/// failure cannot penalize it.
fn record_failure<E: PortError>(
    ctx: &Ctx<'_, E>,
    id: &SessionId,
    current: &Current<'_>,
    due: FailureDue,
    code: &str,
) -> crate::Result<Option<OffsetDateTime>> {
    ctx.store.write(|tx| {
        // A window whose turn has passed records nothing, a failure included.
        if let Some(gate) = current.summaries
            && !gate.admits(tx.sessions().summaries_now(gate.provider)?)
        {
            return Ok(None);
        }
        let mut loaded = tx.sessions().loaded()?;
        if loaded.control.get(id) != Some(current.switch)
            || !current.switch.on
            || loaded.forgotten.contains_key(id)
            || (current.check_record
                && loaded
                    .take(id)
                    .transpose()?
                    .as_ref()
                    .map(|record| record.updated)
                    != current.updated)
        {
            return Ok(None);
        }
        let now = ctx.clock.now();
        let mut retry_after = None;
        tx.sessions().change_control(|state| {
            match due {
                FailureDue::MarkDue => control::fail(state, id, now),
                FailureDue::ProbeAgain => {
                    if let Some(switch) = state.sessions.get_mut(id) {
                        control::back_off(switch, now);
                    }
                }
            }
            retry_after = state.sessions.get(id).and_then(|switch| switch.retry_after);
        })?;
        tx.sessions().record_pass_failure(id, code, now)?;
        // A transcript that is there and cannot be read is not an unread
        // one: an ended session's time starts again.
        tx.sessions().set_unread(id, None)?;
        Ok(Some(retry_after.unwrap_or(now)))
    })
}

/// A SHA-256 seal over `value`, labeled by what it seals.
pub(crate) fn seal(label: &str, value: &Value) -> String {
    scribe_store::digest::bytes_sha256(json!([label, value]).to_string().as_bytes())
}

pub(crate) fn retry_decision(
    answer: &SessionAnswer,
    conversation: &[PassMessage],
    request: &SessionWindowInput,
    voice: Voice,
) -> RetryDecision {
    if pass::check(answer.clone(), conversation, request).is_ok() {
        RetryDecision::Written
    } else if pass::compression_request(answer, conversation, request, voice).is_some() {
        RetryDecision::Header
    } else {
        RetryDecision::Window
    }
}

/// The retry for an answer that [`pass::check`] refused: the header alone when
/// [`pass::compression_request`] allows it, otherwise the whole window with the
/// refusal as its correction. Callers reach this only after `check` refused
/// the answer, so there is no accepted case to handle here.
pub(crate) fn retry_request(
    answer: &SessionAnswer,
    conversation: &[PassMessage],
    request: &SessionWindowInput,
    voice: Voice,
    refusal: &str,
    redactor: &Redactor,
) -> RetryRequest {
    if let Some(mut header) = pass::compression_request(answer, conversation, request, voice) {
        header.voice.instructions = header
            .voice
            .instructions
            .take()
            .map(|text| header.voice.fill(&text));
        return RetryRequest::Header(mask_value(json!(header), redactor));
    }
    let mut request = request.clone();
    request.correction = Some(refusal.to_owned());
    RetryRequest::Window(masked_input(&request, redactor))
}

pub(crate) fn masked_input(request: &SessionWindowInput, redactor: &Redactor) -> Value {
    let mut request = request.clone();
    request.voice.instructions = request
        .voice
        .instructions
        .take()
        .map(|text| request.voice.fill(&text));
    mask_value(json!(request), redactor)
}

pub(crate) fn mask_value(value: Value, redactor: &Redactor) -> Value {
    match value {
        Value::String(text) => Value::String(redactor.mask(&text)),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| (key, mask_value(value, redactor)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|value| mask_value(value, redactor))
                .collect(),
        ),
        other @ (Value::Null | Value::Bool(_) | Value::Number(_)) => other,
    }
}

fn new_job<'a, E>(
    ctx: &'a Ctx<'a, E>,
    host: &'a Label,
    id: &'a SessionId,
    switch: &'a SessionControl,
    config: &'a Config,
    redactor: &'a Redactor,
    tally: &Tally,
) -> Job<'a, E> {
    let legacy_writes_used =
        pass::MAX_COLLECTED.saturating_sub(tally.writes.min(pass::MAX_COLLECTED));
    Job {
        ctx,
        provider: switch.provider,
        host,
        config,
        redactor,
        id,
        switch,
        candidate_slots: tally.candidates.min(pass::MAX_CANDIDATES),
        written_by_tag: tally
            .written_by_tag
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(tag, count)| (tag.clone(), (*count).min(pass::MAX_COLLECTED)))
            .collect(),
        legacy_writes_used,
        memory: MemoryTally {
            slots: tally.memory.min(memory::MAX_PER_PASS),
            ..MemoryTally::default()
        },
        windows: tally.windows.min(25),
        segments_sealed: 0,
        segments: None,
        dropped_terms: 0,
        warnings: Vec::new(),
        catalog: None,
        catalog_project: None,
        provider_bound: false,
        summaries: None,
        persisted_targets: Vec::new(),
        guard: tally.guard.clone(),
    }
}

#[cfg(test)]
mod guard_tests {
    use std::cell::Cell;
    use std::path::Path;
    use time::macros::datetime;
    use time::{OffsetDateTime, UtcOffset};

    use super::*;
    use crate::composition::Context;
    use crate::runtime::Locale;
    use crate::runtime::error::CommandError;

    struct ChangingLocale(Cell<bool>);

    impl Locale for ChangingLocale {
        fn user_names(&self, _: &Config, _: Option<&Path>) -> Vec<String> {
            vec![if self.0.get() { "Yvonne" } else { "Zelda" }.into()]
        }

        fn local_offset(&self, _: OffsetDateTime) -> UtcOffset {
            UtcOffset::from_hms(if self.0.get() { -8 } else { 8 }, 0, 0).unwrap()
        }
    }

    #[test]
    fn continuation_preserves_guard_and_advance_refreshes_it() {
        let root = tempfile::tempdir().unwrap();
        let host_context = Context::at(root.path().into(), None);
        let locale = ChangingLocale(Cell::new(false));
        let ctx = Ctx {
            locale: &locale,
            ..host_context.core()
        };
        let host = Label::sanitized("host", "host");
        let id = SessionId::try_from("one".to_owned()).unwrap();
        let switch = SessionControl {
            provider: crate::Provider::ClaudeCode,
            on: true,
            since: None,
            due: true,
            final_pass: false,
            consecutive_failures: 0,
            retry_after: None,
            pending_links: Vec::new(),
            cataloged_by: None,
            catalog_project: None,
        };
        let config = Config::default();
        let redactor = Redactor::default();
        let mut cursor = Cursor::default();
        let mut first = new_job(&ctx, &host, &id, &switch, &config, &redactor, &cursor.tally);
        let original = first.guard("");
        first.written_by_tag.insert(String::from("orbit"), 3);
        cursor.tally = Tally::after(&first);
        let serialized = serde_json::to_string(&cursor).unwrap();
        let mut tampered: Value = serde_json::from_str(&serialized).unwrap();
        tampered["tally"]["written_by_tag"]["orbit"] = json!(0);
        let tampered_cursor: Cursor = serde_json::from_value(tampered).unwrap();
        assert!(tampered_cursor.checked::<CommandError>().is_err());
        let mut cursor: Cursor = serde_json::from_str(&serialized).unwrap();
        cursor = cursor.checked::<CommandError>().unwrap();
        locale.0.set(true);
        let mut second = new_job(&ctx, &host, &id, &switch, &config, &redactor, &cursor.tally);
        assert_eq!(second.written_by_tag.get("orbit"), Some(&3));
        assert_eq!(second.written_by_tag.get("todo"), None);
        let reused = second.guard("");
        assert_eq!(reused, original);
        assert!(memory::named("Zelda appointment", "the user", &reused));
        let instant = datetime!(2026-12-01 23:30 UTC);
        assert_eq!(
            reused.local_date(instant),
            datetime!(2026-12-02 00:00 UTC).date()
        );
        cursor.advance();
        let mut fresh = new_job(&ctx, &host, &id, &switch, &config, &redactor, &cursor.tally);
        assert!(fresh.written_by_tag.is_empty());
        assert_eq!(fresh.legacy_writes_used, 0);
        let fresh = fresh.guard("");
        assert!(!memory::named("Zelda appointment", "the user", &fresh));
        assert_eq!(
            fresh.local_date(instant),
            datetime!(2026-12-01 00:00 UTC).date()
        );
    }

    fn old_wire_cursor(session: &str, writes: usize) -> Value {
        let fields = json!({
            "sessions": [session],
            "next": 0,
            "tally": {
                "candidates": pass::MAX_CANDIDATES,
                "writes": writes,
                "memory": memory::MAX_PER_PASS,
                "windows": 1,
            },
            "remaining": 0,
            "start_by": null,
        });
        let seal = seal("cursor", &fields);
        let mut object = fields.as_object().unwrap().clone();
        object.insert(String::from("seal"), Value::String(seal));
        Value::Object(object)
    }

    #[test]
    fn old_wire_cursor_preserves_conservative_write_cap_and_refuses_tampering() {
        let root = tempfile::tempdir().unwrap();
        let host_context = Context::at(root.path().into(), None);
        let ctx = host_context.core();
        let host = Label::sanitized("host", "host");
        let id = SessionId::try_from("one".to_owned()).unwrap();
        let switch = SessionControl {
            provider: crate::Provider::ClaudeCode,
            on: true,
            since: None,
            due: true,
            final_pass: false,
            consecutive_failures: 0,
            retry_after: None,
            pending_links: Vec::new(),
            cataloged_by: None,
            catalog_project: None,
        };
        let config = Config::default();
        let redactor = Redactor::default();

        // 1. Pre-upgrade spent cursor (`writes: 0`, `written_by_tag` omitted).
        let spent_wire = old_wire_cursor("one", 0);
        let spent = serde_json::from_value::<Cursor>(spent_wire.clone())
            .unwrap()
            .checked::<CommandError>()
            .unwrap();
        assert_eq!(spent.tally.writes, 0);
        assert!(spent.tally.written_by_tag.is_empty());

        let mut tampered_spent = spent_wire;
        tampered_spent["tally"]["writes"] = json!(pass::MAX_COLLECTED);
        let tampered_spent: Cursor = serde_json::from_value(tampered_spent).unwrap();
        assert!(tampered_spent.checked::<CommandError>().is_err());

        let spent_job = new_job(&ctx, &host, &id, &switch, &config, &redactor, &spent.tally);
        assert_eq!(spent_job.legacy_writes_used, pass::MAX_COLLECTED);
        let mut next_spent = spent;
        next_spent.tally = Tally::after(&spent_job);
        let serialized_spent = serde_json::to_value(&next_spent).unwrap();
        assert_eq!(serialized_spent["tally"]["writes"], json!(0));
        assert!(serialized_spent["tally"].get("written_by_tag").is_none());
        let resumed_spent = serde_json::from_value::<Cursor>(serialized_spent)
            .unwrap()
            .checked::<CommandError>()
            .unwrap();
        let resumed_spent_job = new_job(
            &ctx,
            &host,
            &id,
            &switch,
            &config,
            &redactor,
            &resumed_spent.tally,
        );
        assert_eq!(resumed_spent_job.legacy_writes_used, pass::MAX_COLLECTED);

        // 2. Pre-upgrade partial cursor (`writes: 1`, `written_by_tag` omitted).
        let partial_wire = old_wire_cursor("one", 1);
        let partial = serde_json::from_value::<Cursor>(partial_wire.clone())
            .unwrap()
            .checked::<CommandError>()
            .unwrap();
        assert_eq!(partial.tally.writes, 1);

        let mut tampered_partial = partial_wire;
        tampered_partial["tally"]["writes"] = json!(2);
        let tampered_partial: Cursor = serde_json::from_value(tampered_partial).unwrap();
        assert!(tampered_partial.checked::<CommandError>().is_err());

        let mut partial_job = new_job(
            &ctx,
            &host,
            &id,
            &switch,
            &config,
            &redactor,
            &partial.tally,
        );
        assert_eq!(partial_job.legacy_writes_used, pass::MAX_COLLECTED - 1);
        partial_job.written_by_tag.insert(String::from("orbit"), 1);
        let mut next_partial = partial;
        next_partial.tally = Tally::after(&partial_job);
        let serialized_partial = serde_json::to_value(&next_partial).unwrap();
        assert_eq!(serialized_partial["tally"]["writes"], json!(1));
        assert_eq!(
            serialized_partial["tally"]["written_by_tag"]["orbit"],
            json!(1)
        );

        let mut tampered_writes = serialized_partial.clone();
        tampered_writes["tally"]["writes"] = json!(pass::MAX_COLLECTED);
        let tampered_writes: Cursor = serde_json::from_value(tampered_writes).unwrap();
        assert!(tampered_writes.checked::<CommandError>().is_err());

        let mut resumed_partial = serde_json::from_value::<Cursor>(serialized_partial)
            .unwrap()
            .checked::<CommandError>()
            .unwrap();
        let resumed_partial_job = new_job(
            &ctx,
            &host,
            &id,
            &switch,
            &config,
            &redactor,
            &resumed_partial.tally,
        );
        assert_eq!(
            resumed_partial_job.legacy_writes_used,
            pass::MAX_COLLECTED - 1
        );
        assert_eq!(resumed_partial_job.written_by_tag.get("orbit"), Some(&1));

        // Advancing to the next session resets both legacy and per-tag counts.
        resumed_partial.advance();
        let fresh = new_job(
            &ctx,
            &host,
            &id,
            &switch,
            &config,
            &redactor,
            &resumed_partial.tally,
        );
        assert_eq!(fresh.legacy_writes_used, 0);
        assert!(fresh.written_by_tag.is_empty());
        assert_eq!(resumed_partial.tally.writes, pass::MAX_COLLECTED);
    }
}
