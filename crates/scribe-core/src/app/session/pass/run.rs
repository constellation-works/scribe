//! Shared session window reads and writes for Orbit pass steps and the
//! interim catalog flow.

mod workflow;

use scribe_tools::session_distill::PassMessage;
use scribe_tools::session_distill::SessionWindowInput;
use scribe_tools::window;
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::Path;

use crate::app::memory;
use crate::app::session::rule::control::UnreadLook;
use crate::app::session::rule::{control, pass};
use crate::runtime::resolve::refuse_forgotten;
use crate::runtime::{Ctx, PortError, TranscriptState};
use crate::{
    Config, Entry, Label, Project, Provider, Redactor, RelatedKind, SessionControl, SessionId,
    SessionRecord, Speaker, transcript,
};

pub use workflow::{
    ActivityAnswer, ApplyInput, ApplyOutput, ApplyStatus, Basis, CatalogSelection, CrewDraw,
    CrewPool, FailInput, FailReport, FailoverInput, FailoverOutput, Invocation, ModelAttempt,
    PASS_START_BY_SECONDS, PrepareInput, Prepared, SessionPassInput, failover,
};
pub(crate) use workflow::{apply, fail, prepare, settle_only};

/// `session pass`'s audit command name.
pub const PASS_COMMAND: &str = "session pass";

/// `session catalog`'s audit command name.
pub const CATALOG_COMMAND: &str = "session catalog";

const MAX_LISTED: usize = 200;

/// The maximum characters of a reason exposed in a pass report.
const MAX_ERROR_CHARS: usize = 300;

/// Why a session pass did not run.
#[derive(Debug)]
pub enum PassRunError<E> {
    /// A store error.
    Core(crate::Error),
    /// A named session is not switched on.
    SessionNotOn(SessionId),
    /// A port refused (the redaction port's unset `[redact] env`).
    Port(E),
    /// Invalid continuation or answer input.
    Input(&'static str),
    /// A deterministic step failed.
    Step(PassError),
}

impl<E> From<crate::Error> for PassRunError<E> {
    fn from(err: crate::Error) -> Self {
        Self::Core(err)
    }
}

/// `session pass`'s errors, each the variant it was before the flow moved to
/// the session app (ORB-27707 step 3).
impl From<PassRunError<crate::runtime::error::CommandError>>
    for crate::runtime::error::CommandError
{
    fn from(err: PassRunError<crate::runtime::error::CommandError>) -> Self {
        match err {
            PassRunError::Core(cause) => Self::Core(cause),
            PassRunError::SessionNotOn(id) => Self::SessionNotOn(id),
            PassRunError::Port(source) => source,
            PassRunError::Input(message) => Self::Usage(message.to_owned()),
            PassRunError::Step(error) => Self::SessionPassStep {
                code: error.code,
                message: error.message,
            },
        }
    }
}

/// What a session pass did for one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PassPayload {
    /// The session id.
    pub session: String,
    /// `written` (a record was written), `unchanged` (nothing new to
    /// record), `waiting` (no transcript or messages yet; still due) or
    /// `failed` (the previous record is kept).
    pub result: &'static str,
    /// The stable code of a failure; `null` otherwise.
    pub error_code: Option<&'static str>,
    /// The record's pass count after this pass; `null` when there is no
    /// record.
    pub passes: Option<u32>,
    /// Terms the model offered that were not verbatim from the user's turns.
    pub dropped_terms: usize,
    /// Successfully persisted model windows for this session in this run.
    pub windows: usize,
    /// Segments newly sealed in this invocation.
    pub segments_sealed: usize,
    /// Segment count in the latest persisted record/checkpoint.
    pub segments: Option<usize>,
    /// The requesting agent for a rebuild; null for routine passes.
    pub author: Option<crate::Author>,
    /// Always `false`. Kept because the `--json` shape is a contract.
    pub gave_up: bool,
    /// A redacted, bounded explanation for a failure; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When the next automatic attempt may start, for a failure that backed
    /// the session off; absent otherwise.
    #[serde(
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub retry_after: Option<time::OffsetDateTime>,
    /// Deterministic repairs in successfully persisted windows, in order.
    pub warnings: Vec<String>,
    /// `now` and milestone files written in persisted windows (2_design.md
    /// §15.5).
    pub memory_written: usize,
    /// Always 0 since the fixed memory shape (2_design.md §15.5): the pass
    /// promotes nothing, and the weekly refresh writes rule (a)'s
    /// milestones. Kept because `--json` field names are a contract.
    pub memory_promoted: usize,
    /// Always 0: the `preferences` candidates once opened for recurring
    /// `working` items (2_design.md §13.7) are no longer opened, since the
    /// pass writes no `working` item (§15.9 phase 1). Kept because `--json`
    /// field names are a contract.
    pub memory_proposed: usize,
    /// Undated `now` candidates kept pending in persisted windows.
    pub memory_pending: usize,
    /// Memory elements refused, by code (`memory_sensitive`, ...).
    pub memory_refused: std::collections::BTreeMap<&'static str, usize>,
    /// Refused `memory_agent_task` and `memory_continuation` notes appended
    /// to the record's `next` in persisted windows (2_design.md §15.5).
    pub memory_routed: usize,
}

impl PassPayload {
    /// Zero/empty/constant contract defaults for a session flow result.
    ///
    /// Callers override only their flow-specific fields; the `--json`
    /// contract constants (`gave_up: false`, `memory_promoted: 0`,
    /// `memory_proposed: 0`) stay owned here.
    pub fn new(session: impl Into<String>, result: &'static str) -> Self {
        Self {
            session: session.into(),
            result,
            error_code: None,
            passes: None,
            dropped_terms: 0,
            windows: 0,
            segments_sealed: 0,
            segments: None,
            author: None,
            gave_up: false,
            error: None,
            retry_after: None,
            warnings: Vec::new(),
            memory_written: 0,
            memory_promoted: 0,
            memory_proposed: 0,
            memory_pending: 0,
            memory_refused: std::collections::BTreeMap::new(),
            memory_routed: 0,
        }
    }
}

/// Report for CLI settlements and session catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PassReport {
    /// One per session passed, in id order.
    pub passes: Vec<PassPayload>,
    /// Due sessions left for the next run.
    pub remaining: usize,
    /// Lines for stderr, printed in every mode.
    #[serde(skip)]
    pub notices: Vec<String>,
    /// This report is `session catalog`. Not part of the JSON contract.
    #[serde(skip)]
    pub catalog: bool,
    /// The catalog switch was written this run: one extra success audit line.
    #[serde(skip)]
    pub switch_written: bool,
    /// Open candidate proposals closed during this pass because their tag is
    /// retired, and ideas the pass wrote itself: one success audit line each.
    #[serde(skip)]
    pub persisted_targets: Vec<String>,
    /// `memory:<id>` once per item created or occurrence added: one success
    /// audit line each, ids only.
    #[serde(skip)]
    pub memory_targets: Vec<String>,
    /// Who writes the provider's windows, for the hand-off a failure
    /// names.
    #[serde(skip)]
    pub writer: crate::app::session::Writer,
}

/// The store's records: their topics and terms, offered to the model for
/// reuse, and a linked session's context.
struct Known<'a> {
    records: &'a [SessionRecord],
}

impl<'a> Known<'a> {
    fn new(records: &'a [SessionRecord]) -> Self {
        Self { records }
    }

    /// The topics and terms of the records `provider` wrote, or of every
    /// record when it is `None`.
    fn vocabulary(&self, provider: Option<Provider>) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut topics: BTreeSet<String> = BTreeSet::new();
        let mut terms: BTreeSet<String> = BTreeSet::new();
        for record in self.records.iter().filter(|record| {
            provider.is_none_or(|provider| record.provider.as_str() == provider.as_str())
        }) {
            topics.extend(record.topics.as_slice().iter().map(ToString::to_string));
            terms.extend(record.terms.iter().map(|term| term.term.clone()));
        }
        (
            topics.into_iter().take(MAX_LISTED).collect(),
            terms.into_iter().take(MAX_LISTED).collect(),
        )
    }
}

struct Conversation {
    messages: Vec<transcript::Message>,
    conversation: Vec<PassMessage>,
    cwd: String,
    source_revision: String,
    bytes: Vec<u8>,
}

impl Conversation {
    /// Index of the first message after the record's mark. A mark the parser
    /// no longer returns resumes after the transcript record that carries it,
    /// so a parser change never reads finished windows again.
    ///
    /// # Errors
    ///
    /// `mark_missing` when the transcript does not hold the mark at all, and
    /// `mark_ambiguous` when copies of it stand on both sides of a message:
    /// where the finished windows end is then unknown.
    fn start_after(&self, through: Option<&str>) -> Result<usize, PassError> {
        let Some(through) = through else {
            return Ok(0);
        };
        let kept = |message: &PassMessage| message.uuid == through;
        if self.conversation.iter().any(kept) {
            return Ok(window::start_after(&self.conversation, Some(through)));
        }
        // A message without words is still parsed, and places the mark exactly.
        let parsed = self
            .messages
            .iter()
            .position(|message| message.uuid == through)
            .map(|index| (index + 1, index + 1));
        let found = parsed.or_else(|| transcript::messages_through_record(&self.bytes, through));
        let read = match found {
            Some((first, last)) if first == last => first,
            _ => {
                let (code, why) = if found.is_some() {
                    ("mark_ambiguous", "holds several copies of")
                } else {
                    ("mark_missing", "no longer holds")
                };
                return Err(PassError::new(
                    code,
                    format!(
                        "the transcript {why} the last message already summarised, \
                         so the next window has no known start"
                    ),
                ));
            }
        };
        let read: std::collections::HashSet<&str> = self.messages[..read]
            .iter()
            .map(|message| message.uuid.as_str())
            .collect();
        Ok(self
            .conversation
            .iter()
            .take_while(|message| read.contains(message.uuid.as_str()))
            .count())
    }

    /// Every message's place and identity in this reading of the transcript.
    fn snapshot(&self) -> std::collections::BTreeMap<String, crate::store::SnapshotTurn> {
        self.messages
            .iter()
            .zip(0..)
            .map(|(message, position)| {
                let turn = crate::store::SnapshotTurn {
                    position,
                    role: message.role,
                    at: message.at,
                };
                (message.uuid.clone(), turn)
            })
            .collect()
    }
}

struct Window {
    request: SessionWindowInput,
    project: Project,
    offset: usize,
    end: usize,
    last: bool,
    through: String,
}

/// One session's pass.
struct Job<'a, E> {
    ctx: &'a Ctx<'a, E>,
    /// The session's provider, whose transcripts it reads.
    provider: Provider,
    /// This host, as records name it.
    host: &'a Label,
    config: &'a Config,
    redactor: &'a Redactor,
    id: &'a SessionId,
    switch: &'a SessionControl,
    candidate_slots: usize,
    /// Ideas the pass may still write itself for this session in this
    /// invocation (`write` tags, 2_design.md §11.6).
    write_slots: usize,
    /// Memory written and refused across this invocation's windows.
    memory: MemoryTally,
    windows: usize,
    segments_sealed: usize,
    segments: Option<usize>,
    dropped_terms: usize,
    warnings: Vec<String>,
    /// Set for a catalog switch: the project of the first record, and
    /// whether the transcript's last message is at least a day old.
    catalog: Option<CatalogRun>,
    /// The catalog job's `--project`, used in place of the attribution.
    catalog_project: Option<Project>,
    /// Bound to the transcript's provider: the capture exclusions keep only
    /// entries and candidates recorded through this session's provider (and
    /// CLI entries naming only its sessions), and the reused topics, terms
    /// and open `now` items only its sessions', so no other provider's
    /// words reach this window's model. Always set for a window of
    /// Scribe's own worker, which also leaves out a linked session of
    /// another provider.
    provider_bound: bool,
    /// Whose turn this window was prepared in, which every write of this
    /// job requires to stand. `None` for a pass by hand, which calls no
    /// model.
    summaries: Option<super::SummaryGate>,
    /// Open candidate proposals closed because their tag is no longer in the
    /// tag table, and entries the pass wrote itself under `write` tags, for
    /// audit logging.
    persisted_targets: Vec<String>,
    /// The user's known names and the local offset, read from the host on
    /// the first window this pass checks memory in (2_design.md §15.5).
    guard: Option<memory::Guard>,
}

impl<E: PortError> Job<'_, E> {
    fn is_final(&self) -> bool {
        self.catalog
            .as_ref()
            .map_or(self.switch.final_pass, |catalog| catalog.ended)
    }

    fn next_window(
        &self,
        previous: Option<&SessionRecord>,
        known: &Known<'_>,
        data: &Conversation,
        // Replaying a prepared window uses its original endpoint/final flag
        // even when the host transcript has grown in the meantime.
        prepared_end: Option<(&str, bool)>,
    ) -> Result<Option<Window>, PassError> {
        let conversation = &data.conversation;
        let offset =
            data.start_after(previous.and_then(|record| record.scribed_through.as_deref()))?;
        let limit = match prepared_end {
            Some((uuid, _)) => conversation[offset..]
                .iter()
                .position(|message| message.uuid == uuid)
                .map(|count| offset + count + 1)
                .ok_or_else(|| {
                    PassError::new("record_changed", "prepared transcript window disappeared")
                })?,
            None => conversation.len(),
        };
        let window = window::window_with_limits(
            &conversation[offset..limit],
            None,
            self.config.catalog_window,
            self.redactor,
        );
        let Some(through) = window.messages.last().map(|message| message.uuid.clone()) else {
            return Ok(None);
        };
        let end = offset + window.messages.len();
        let last = end == conversation.len();
        let final_pass = self.is_final() && prepared_end.map_or(last, |(_, was_last)| was_last);
        // The linked sessions' latest records, read once: context only.
        let mut links = previous
            .map(|record| record.links.clone())
            .unwrap_or_default();
        for link in &self.switch.pending_links {
            if !links.contains(link) {
                links.push(link.clone());
            }
        }
        // Scribe's own worker sends a chat only to the provider that wrote
        // it, so a linked chat of another provider gives it nothing.
        let linked = pass::linked_context(
            &links,
            known.records,
            self.own_run().then_some(self.provider),
        );
        // Bound, the reused topics and terms come only from this provider's
        // records: terms are the user's own phrases.
        let (mut topics, mut terms) =
            known.vocabulary(self.provider_bound.then_some(self.provider));
        if let Some(record) = previous {
            topics.extend(record.topics.as_slice().iter().map(ToString::to_string));
            terms.extend(record.terms.iter().map(|term| term.term.clone()));
        }
        let mut request = pass::request(pass::RequestInput {
            previous,
            linked,
            window,
            topics: topics.into_iter().take(MAX_LISTED).collect(),
            terms: terms.into_iter().take(MAX_LISTED).collect(),
            final_pass,
            voice: self.config.voice(crate::config::voice::ModelUse::Session),
        });
        // The trigger gate (2_design.md §11.2): no Daniel turn in the
        // window fires a capture tag's trigger, no claim is requested.
        // Check the complete original turn, including paste and text beyond a
        // window cut, before considering its own words for triggers.
        let eligible: Vec<_> = request
            .messages
            .iter()
            .filter(|message| {
                message.role != Speaker::User
                    || data
                        .messages
                        .iter()
                        .find(|original| {
                            original.uuid == message.uuid && original.role == Speaker::User
                        })
                        .and_then(transcript::user_turn)
                        .is_some_and(|turn| !crate::app::proposal::is_marked(&turn.said))
            })
            .cloned()
            .collect();
        let (turns, rules) = pass::capture_request(&self.config.tags, &eligible);
        request.candidate_limit = if turns.is_empty() {
            0
        } else {
            self.candidate_slots
        };
        request.write_limit = if turns.is_empty() {
            0
        } else {
            self.write_slots
        };
        request.candidate_turns = turns;
        request.candidate_rules = rules;
        let mut project = if data.cwd.is_empty() {
            Project::sanitized("")
        } else {
            self.ctx.transcripts.project_of(Path::new(&data.cwd))
        };
        // `--project`, or the transcript-list attribution, only for the
        // first record. A resumed catalog keeps the record's project, as
        // does every later window (the write exclusions need it now).
        if let Some(record) = previous {
            project = record.project.clone();
        } else if let Some(catalog) = &self.catalog {
            project = catalog.project.clone();
        }
        let entries = self
            .ctx
            .store
            .read()
            .entries()
            .list(&Default::default())
            .map_err(|err| PassError::new(err.code(), err.to_string()))?;
        let proposals = self
            .ctx
            .store
            .read()
            .proposals()
            .all()
            .map_err(|err| PassError::new(err.code(), err.to_string()))?;
        // Retired-tag open candidates will be closed under the lock before
        // the cap is counted, so count only open candidates whose tag is
        // still in the tag table here.
        if proposals
            .iter()
            .filter(|proposal| {
                proposal.kind == crate::ProposalKind::Candidate
                    && proposal.state == crate::ProposalState::Open
                    && proposal
                        .candidate
                        .as_ref()
                        .is_some_and(|candidate| self.config.tags.get(&candidate.tag).is_some())
            })
            .count()
            >= pass::MAX_OPEN_CANDIDATES
        {
            request.candidate_limit = 0;
        }
        // Bound, a session is this provider's only when its stored switch
        // names the provider; an unknown session is no provider's.
        let control = if self.provider_bound {
            self.ctx
                .store
                .read()
                .sessions()
                .loaded()
                .map_err(|err| PassError::new(err.code(), err.to_string()))?
                .control
        } else {
            crate::ControlState::default()
        };
        let own_session = |id: &SessionId| {
            control
                .get(id)
                .is_some_and(|switch| switch.provider == self.provider)
        };
        let (entries, proposals) = if self.provider_bound {
            let own = self.provider.as_str();
            // `scribe entry add` stamps `cli`, so a hand-recorded entry
            // belongs to the provider of the sessions it names, and to none
            // when it names no session or any session of another provider.
            let from_own_session = |entry: &Entry| {
                let mut sessions = entry
                    .related
                    .iter()
                    .filter(|related| related.kind() == RelatedKind::Session)
                    .peekable();
                sessions.peek().is_some()
                    && sessions.all(|related| {
                        related
                            .target()
                            .parse::<SessionId>()
                            .ok()
                            .is_some_and(|id| own_session(&id))
                    })
            };
            (
                entries
                    .listing
                    .items
                    .into_iter()
                    .filter(|entry| {
                        entry.provider.as_str() == own
                            || (entry.provider.as_str() == "cli" && from_own_session(entry))
                    })
                    .collect(),
                proposals
                    .into_iter()
                    .filter(|proposal| {
                        proposal
                            .candidate
                            .as_ref()
                            .is_some_and(|candidate| candidate.provider.as_str() == own)
                    })
                    .collect(),
            )
        } else {
            (entries.listing.items, proposals)
        };
        request.candidate_exclusions = pass::candidate_exclusions(&entries, &proposals, &request);
        request.write_exclusions = pass::write_exclusions(&entries, &project, &request);
        // Memory (2_design.md §15.5): only from a session switched on,
        // as every pass's is, within the invocation's slots; the signal
        // (§15.6) is asked of every window. Bound, the open `now` items
        // listed are those whose every source session is this provider's.
        let (memory_now, memory_pending) = self
            .ctx
            .store
            .read()
            .memory()
            .context(self.id, |sources| {
                !self.provider_bound || (!sources.is_empty() && sources.iter().all(own_session))
            })
            .map_err(|err| PassError::new(err.code(), err.to_string()))?;
        request.memory = true;
        request.memory_limit = self.memory.slots;
        request.memory_now = memory_now;
        request.memory_pending = memory_pending;
        Ok(Some(Window {
            request,
            project,
            offset,
            end,
            last,
            through,
        }))
    }

    /// Copy `cataloged_by` from the switch onto the first record. Later
    /// windows keep it through [`pass::record`].
    fn stamp_catalog(&self, mut record: SessionRecord) -> SessionRecord {
        if self.catalog.is_some() && record.cataloged_by.is_none() {
            record.cataloged_by.clone_from(&self.switch.cataloged_by);
        }
        record
    }

    /// Whether this window is Scribe's own worker's, and not the plugin's
    /// or one by hand: only the worker's turn carries the switch's counter.
    fn own_run(&self) -> bool {
        self.summaries.is_some_and(|gate| gate.changes.is_some())
    }

    /// What every write of this job requires to stand as it did at prepare.
    fn held(&self) -> super::Held<'_> {
        super::Held {
            switch: Some(self.switch),
            summaries: self.summaries,
        }
    }

    /// Write `record` (if any) and settle the switch as `write` says, in one
    /// store call. `expected` is the loaded record's `updated` revision,
    /// checked by the store under its lock; a refusal is logged as `failure`
    /// and returned.
    fn settle(
        &self,
        record: Option<SessionRecord>,
        expected: Option<time::OffsetDateTime>,
        write: super::PassWrite,
        failure: &'static str,
    ) -> Result<Option<SessionRecord>, PassError> {
        super::write_pass(
            self.ctx.store,
            self.id,
            record,
            write,
            expected,
            self.redactor,
            self.held(),
        )
        .map_err(|err| {
            tracing::warn!(session = %self.id, %err, "{failure}");
            PassError::write(err)
        })
    }

    /// What this pass does about the end of the session it found unread
    /// ([`control::unread_look`]), or `None` for a session that has not
    /// ended, which waits without an end. The look counts only where the
    /// provider's transcripts can be listed and at least one is there, so
    /// a home that is not mounted or a moved folder ends no wait, and only
    /// where nothing named for this session is there: an entry that is
    /// refused, or one of several with its id, cannot be read and is not
    /// missing.
    fn unread_look(&self, now: time::OffsetDateTime) -> Result<Option<UnreadLook>, PassError> {
        if !self.switch.final_pass {
            return Ok(None);
        }
        let counts = self
            .ctx
            .transcripts
            .listed(self.provider)
            .is_ok_and(|found| {
                !found.files.is_empty()
                    && !found.refused.iter().any(|(id, _)| id == self.id)
                    && !found.ambiguous.contains(self.id)
            });
        let kept = self
            .ctx
            .store
            .read()
            .sessions()
            .unread()
            .map_err(|err| PassError::new(err.code(), err.to_string()))?
            .get(self.id)
            .copied();
        Ok(Some(control::unread_look(self.switch, kept, counts, now)))
    }

    /// Copy this invocation's window/memory tallies onto `payload`.
    fn populate_tallies(&self, payload: &mut PassPayload) {
        payload.dropped_terms = self.dropped_terms;
        payload.windows = self.windows;
        payload.segments_sealed = self.segments_sealed;
        payload.warnings.clone_from(&self.warnings);
        payload.memory_written = self.memory.written;
        payload.memory_pending = self.memory.pending;
        payload.memory_refused.clone_from(&self.memory.refused);
        payload.memory_routed = self.memory.routed;
    }

    fn failure_payload(&self, failure: PassError) -> PassPayload {
        let mut payload = PassPayload::new(self.id.to_string(), "failed");
        payload.error_code = Some(failure.code);
        payload.segments = self.segments;
        payload.error = Some(short_reason(self.redactor, &failure.message));
        self.populate_tallies(&mut payload);
        payload
    }

    fn payload(&self, result: &'static str, record: Option<&SessionRecord>) -> PassPayload {
        let mut payload = PassPayload::new(self.id.to_string(), result);
        payload.passes = record.map(|record| record.passes);
        payload.segments = record.map(|record| record.log.len());
        self.populate_tallies(&mut payload);
        payload
    }

    /// The memory checks' names and offset, read once per pass.
    fn guard(&mut self, cwd: &str) -> memory::Guard {
        let locale = self.ctx.locale;
        let config = self.config;
        let now = self.ctx.clock.now();
        self.guard
            .get_or_insert_with(|| {
                let cwd = (!cwd.is_empty()).then(|| Path::new(cwd));
                memory::Guard::new(locale.user_names(config, cwd), locale.local_offset(now))
            })
            .clone()
    }

    fn read_transcript(&mut self) -> Result<Option<Conversation>, PassError> {
        let Some(path) = self
            .ctx
            .transcripts
            .locate_own(self.provider, self.id)
            .map_err(|item| PassError::new(item.code(), item.to_string()))?
        else {
            return Ok(None);
        };
        match self.ctx.transcripts.check(self.provider, &path, self.id) {
            Ok(TranscriptState::Present) => {}
            Ok(TranscriptState::Missing) => return Ok(None),
            Err(reason) => {
                tracing::warn!(
                    session = %self.id, %reason, "not passing: the transcript check failed"
                );
                return Err(PassError::new("provenance_failed", reason));
            }
        }
        let bytes = self
            .ctx
            .transcripts
            .read(self.provider, &path)
            .map_err(|err| {
                tracing::warn!(
                    session = %self.id, path = %path.display(), %err, "cannot read the transcript"
                );
                PassError::new("io_error", format!("cannot read transcript: {err}"))
            })?;
        // A catalog switch that `session catalog` did not run itself (one
        // `/scribe catalog <id>` wrote, or a failed catalog left due) is
        // passed as a catalog: its windows are `origin: catalog`, it keeps
        // `cataloged_by`, and an ended transcript ends final and off.
        if self.catalog.is_none() && self.switch.cataloged_by.is_some() {
            self.catalog = Some(CatalogRun {
                project: self.catalog_project.clone().unwrap_or_else(|| {
                    attributed_project(&bytes, self.config, |cwd| {
                        self.ctx.transcripts.project_of(cwd)
                    })
                }),
                ended: transcript::survey(&bytes)
                    .ended
                    .is_some_and(|last| transcript::is_day_old(last, self.ctx.clock.now())),
            });
        }
        let messages = transcript::parse(&bytes);
        let conversation = window::conversation(&messages);
        Ok((!conversation.is_empty()).then(|| Conversation {
            messages,
            conversation,
            cwd: transcript::cwd(&bytes).unwrap_or_default(),
            source_revision: scribe_store::digest::bytes_sha256(&bytes),
            bytes,
        }))
    }

    fn commit(
        &mut self,
        previous: Option<&SessionRecord>,
        data: &Conversation,
        window: &Window,
        mut distilled: pass::Distilled,
        checkpoint: super::PassWrite,
    ) -> Result<Option<SessionRecord>, PassError> {
        let Window {
            offset, end, last, ..
        } = *window;
        let messages = data.messages.as_slice();
        let conversation = data.conversation.as_slice();
        let through = window.through.clone();
        let first_message = window
            .request
            .messages
            .first()
            .map(|message| message.uuid.clone());
        let expected = previous.map(|record| record.updated);
        let memory_limit = window.request.memory_limit;
        let now = self.ctx.clock.now();
        let window_meta = window
            .request
            .messages
            .iter()
            .map(|message| {
                (
                    message.uuid.clone(),
                    messages
                        .iter()
                        .find(|sent| sent.uuid == message.uuid)
                        .map_or(now, |sent| sent.at),
                )
            })
            .collect();
        let guard = self.guard(&data.cwd);
        let masks = |text: &str| self.redactor.mask(text) != text;
        let sent = |uuid: &str| {
            messages
                .iter()
                .find(|message| message.uuid == uuid)
                .map(|message| message.at)
        };
        let mut checked = memory::check(
            &distilled.memory,
            &conversation[offset..end],
            memory_limit,
            &masks,
            &sent,
            &guard,
        );
        checked.checked.retain(|element| {
            if element.kind == memory::ElementKind::Close
                && !window.request.memory_now.iter().any(|item| {
                    element
                        .update
                        .as_ref()
                        .is_some_and(|stem| stem.as_str() == item.stem)
                })
            {
                checked.refused.push(scribe_store::Refusal::Unknown);
                false
            } else {
                true
            }
        });
        self.memory.slots = self.memory.slots.saturating_sub(checked.used);
        let drafted = memory::drafts(checked.checked, messages, &guard);
        // A note refused as an agent task or a continuation is an open
        // step: its title joins `next` in this window's record (§15.5).
        let routed_titles: Vec<String> = checked.routed.into_iter().chain(drafted.routed).collect();
        let routed = memory::route_next(
            &mut distilled.next,
            &routed_titles,
            window.request.budgets.next,
            &|text| self.redactor.mask(text),
        );
        distilled.next_open = distilled
            .next_open
            .saturating_add(u32::try_from(routed).unwrap_or(u32::MAX));
        // Candidate slots are spent by what the model returned; write
        // slots only by what the store wrote, below, since a drafted idea
        // may still be dropped (a task outcome, a duplicate) and must not
        // shrink a later window's limit.
        let write_answers = distilled
            .candidates
            .iter()
            .filter(|candidate| {
                candidate
                    .tag
                    .parse()
                    .ok()
                    .and_then(|tag| self.config.tags.get(&tag))
                    .is_some_and(|tag| tag.capture.writes())
            })
            .count();
        self.candidate_slots = self
            .candidate_slots
            .saturating_sub(distilled.candidates.len() - write_answers);
        let candidate_answers = distilled.candidates.clone();
        let signal = distilled.signal;
        let dropped = distilled.dropped_terms;
        let warnings = window_warnings(self.windows + 1, &distilled);
        // The window's first and last messages' times bound the segment.
        let sent = |uuid: Option<&str>| {
            uuid.and_then(|uuid| messages.iter().find(|message| message.uuid == uuid))
                .map_or(now, |message| message.at)
        };
        let from = sent(first_message.as_deref());
        let to = sent(Some(&through));
        let meta = pass::PassMeta {
            id: self.id.clone(),
            project: window.project.clone(),
            provider: Label::sanitized(self.provider.as_str(), self.provider.as_str()),
            host: self.host.clone(),
            cwd: data.cwd.clone(),
            started: messages.first().map_or(now, |message| message.at),
            on_since: self.switch.since.unwrap_or(now),
            through: Some(through),
            first_message,
            from,
            to,
            now,
            final_pass: self.is_final() && last,
            window: window_meta,
            segment_windows: self.config.segment_windows,
            origin: if self.catalog.is_some() {
                crate::SegmentOrigin::Catalog
            } else {
                crate::SegmentOrigin::Pass
            },
        };
        let sealed_before = previous.map_or(0, |record| {
            record
                .log
                .iter()
                .filter(|segment| segment.state == crate::SegmentState::Sealed)
                .count()
        });
        let record = self.stamp_catalog(pass::record(previous, distilled, meta));
        let sealed_after = record
            .log
            .iter()
            .filter(|segment| segment.state == crate::SegmentState::Sealed)
            .count();
        let candidates =
            pass::candidate_drafts(&candidate_answers, messages, &record, &self.config.tags);
        let mode = if !last {
            checkpoint
        } else if self.catalog.as_ref().is_some_and(|catalog| catalog.ended) {
            super::PassWrite::CatalogFinal
        } else if self.catalog.is_some() {
            super::PassWrite::CatalogLive
        } else {
            super::PassWrite::Settle(self.switch.final_pass)
        };
        // A pending candidate keeps only the model's paraphrase; the
        // store screens its original turn when a completion names it.
        let candidate_turns = match self.ctx.store.read().memory().pending(self.id) {
            Ok(pending) => pending
                .into_iter()
                .filter_map(|pending| {
                    let own = messages
                        .iter()
                        .find(|message| message.uuid == pending.message)
                        .and_then(transcript::user_turn)?
                        .own;
                    Some((pending.message, own))
                })
                .collect(),
            Err(err) => return Err(PassError::new(err.code(), err.to_string())),
        };
        let pass_memory = crate::app::memory::WindowMemory {
            drafts: drafted.drafts,
            signal: signal
                .zip(record.scribed_through.clone())
                .map(|(scribed_through, token)| (token, scribed_through)),
            final_pass: record.status == crate::SessionStatus::Final,
            guard,
            candidate_turns,
        };
        // The window's messages commit in the transaction that
        // advances the record's cursor (2_design.md §15.7, phase 6).
        let processed = &conversation[offset..end];
        let kept = crate::app::session::rule::message::window(
            &record.id,
            processed,
            messages,
            &candidates,
        );
        let position = |uuid: &str| {
            messages
                .iter()
                .position(|source| source.uuid == uuid)
                .and_then(|index| i64::try_from(index).ok())
        };
        let first = processed.first().and_then(|turn| position(&turn.uuid));
        let last = processed.last().and_then(|turn| position(&turn.uuid));
        let coverage = first
            .zip(last)
            .map(|(start, last)| crate::store::MessageCoverage {
                session: record.id.clone(),
                start,
                end: last + 1,
                source_revision: data.source_revision.clone(),
                turns: data.snapshot(),
                order_unavailable: false,
                // The pass keeps selected and transformed text. Its window
                // cannot vouch for byte-for-byte provider coverage.
                text_unavailable: true,
            });
        let written = match super::write_window(
            self.ctx.store,
            record,
            expected,
            mode,
            super::PassWindow {
                candidates: &candidates,
                memory: Some(&pass_memory),
                messages: &kept,
                coverage: coverage.as_ref(),
            },
            self.redactor,
            self.held(),
        ) {
            Ok(written) => written,
            // The window's closures and entries commit with it, so a
            // failure leaves none of them to audit.
            Err(err) => return Err(PassError::write(err)),
        };
        self.write_slots = self
            .write_slots
            .saturating_sub(written.written_entries.len());
        let record = written.record;
        self.memory.refuse(checked.refused);
        self.memory.refuse(drafted.refused);
        self.memory.routed += routed;
        self.memory.refuse(written.memory.refused);
        self.memory.written += written.memory.written.len();
        self.memory.pending += written.memory.pending;
        for target in written.memory.written {
            if !self.memory.targets.contains(&target) {
                self.memory.targets.push(target);
            }
        }
        self.persisted_targets.extend(
            written
                .closed_candidates
                .into_iter()
                .map(|proposal| proposal.id.to_string())
                .chain(written.written_entries.iter().map(ToString::to_string)),
        );
        self.segments_sealed += sealed_after.saturating_sub(sealed_before);
        self.segments = record.as_ref().map(|record| record.log.len());
        self.windows = self.windows.saturating_add(1);
        self.dropped_terms = self.dropped_terms.saturating_add(dropped);
        self.warnings.extend(warnings);
        Ok(record)
    }

    /// Nothing to send the model. An unread session (no transcript or
    /// message yet) stays due, ended or not, and waits before its next
    /// automatic look when an automatic selection took it
    /// ([`control::wait_until`]): it is final only once it was read. One
    /// that was read has, at session end, its record (if any) marked final
    /// and the pass settled; with nothing new since the last pass it is
    /// settled unchanged.
    fn nothing_new(
        &mut self,
        previous: Option<&SessionRecord>,
        found: Nothing,
    ) -> Result<PassPayload, PassError> {
        let wait = matches!(found, Nothing::Unread { .. });
        let settle_write = super::PassWrite::Settle(self.switch.final_pass);
        let cannot_settle = "cannot write the session pass";
        let ending = match &self.catalog {
            // An ended transcript with nothing left to send is still final,
            // and the switch turns off with that write.
            Some(catalog) if catalog.ended && !wait => {
                Some((super::PassWrite::CatalogFinal, "cannot finish the catalog"))
            }
            // A live one, or a transcript with no message yet, stays on and
            // due.
            Some(_) => None,
            // An ended chat that could not be read is not final yet.
            None => (self.switch.final_pass && !wait).then_some((settle_write, cannot_settle)),
        };
        if let Some((write, failure)) = ending {
            return self.settle_final(previous, write, failure);
        }
        if wait {
            // Without a wait it would keep its place at the front of every
            // automatic selection, in front of the sessions that can be
            // read. A session named by hand, as a catalog's is, has no
            // queue.
            let mut result = "waiting";
            if matches!(found, Nothing::Unread { queued: true }) {
                let now = self.ctx.clock.now();
                let until = control::wait_until(self.switch, now);
                let write = match self.unread_look(now)? {
                    None => super::PassWrite::Wait(until),
                    Some(UnreadLook::Wait(since)) => super::PassWrite::WaitEnded(until, since),
                    Some(UnreadLook::End(unread)) => {
                        result = "ended_unread";
                        super::PassWrite::EndUnread(unread)
                    }
                };
                let expected = previous.map(|record| record.updated);
                self.settle(None, expected, write, "cannot make the session wait")?;
            }
            return Ok(self.payload(result, previous));
        }
        if self.catalog.is_none() {
            let expected = previous.map(|record| record.updated);
            self.settle(None, expected, settle_write, cannot_settle)?;
        }
        Ok(self.payload("unchanged", previous))
    }

    /// Mark the record (if any) final and settle the pass with that write.
    fn settle_final(
        &mut self,
        previous: Option<&SessionRecord>,
        write: super::PassWrite,
        failure: &'static str,
    ) -> Result<PassPayload, PassError> {
        let record = previous
            .map(|record| self.stamp_catalog(pass::finalized(record, self.ctx.clock.now())));
        let newly_sealed = previous.is_some_and(|record| record.open_segment().is_some());
        let expected = previous.map(|record| record.updated);
        let written = self.settle(record, expected, write, failure)?;
        self.segments_sealed += usize::from(newly_sealed);
        let result = if written.is_some() {
            "written"
        } else {
            "unchanged"
        };
        Ok(self.payload(result, written.as_ref()))
    }

    /// Fill what a window's job takes from its stored record, its selection or
    /// basis, and its turn.
    fn for_window(
        mut self,
        previous: Option<&SessionRecord>,
        catalog: Option<&CatalogSelection>,
        provider_bound: bool,
        summaries: Option<super::SummaryGate>,
    ) -> Self {
        self.segments = previous.map(|record| record.log.len());
        self.catalog_project = catalog.and_then(|catalog| catalog.project.clone());
        self.summaries = summaries;
        // A run of Scribe's own worker is always bound: its request goes
        // to one provider, whatever the selection says.
        self.provider_bound = provider_bound || self.own_run();
        self
    }
}

/// Why a pass has nothing to send the model.
#[derive(Clone, Copy)]
enum Nothing {
    /// Nothing new since the last pass.
    Unchanged,
    /// No transcript, or none with a message yet. `queued` when an
    /// automatic selection took the session.
    Unread { queued: bool },
}

/// One session's memory across its windows (2_design.md §15.5): the slots
/// left (refused elements use theirs), what was written and refused, and
/// the audit targets.
struct MemoryTally {
    slots: usize,
    written: usize,
    pending: usize,
    /// Refused notes appended to the record's `next`.
    routed: usize,
    refused: std::collections::BTreeMap<&'static str, usize>,
    targets: Vec<String>,
}

impl MemoryTally {
    fn refuse(&mut self, refusals: impl IntoIterator<Item = scribe_store::Refusal>) {
        for refusal in refusals {
            *self.refused.entry(refusal.code()).or_default() += 1;
        }
    }
}

impl Default for MemoryTally {
    fn default() -> Self {
        Self {
            slots: memory::MAX_PER_PASS,
            written: 0,
            pending: 0,
            routed: 0,
            refused: std::collections::BTreeMap::new(),
            targets: Vec::new(),
        }
    }
}

/// One cataloged session's extra facts. Absent for an ordinary pass.
struct CatalogRun {
    project: Project,
    ended: bool,
}

/// A session pass failure, with the stable code kept separate from its
/// redacted, bounded diagnostic.
#[derive(Debug)]
pub struct PassError {
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

impl PassError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            code,
            message: if message.trim().is_empty() {
                code.to_owned()
            } else {
                message
            },
        }
    }

    /// A store write's error, with the store's code.
    fn write(err: crate::Error) -> Self {
        Self::new(err.code(), err.to_string())
    }
}

/// Redact, flatten and bound a failure reason before it reaches a report or
/// the aggregate command error.
pub fn short_reason(redactor: &Redactor, message: &str) -> String {
    let flattened = redactor
        .mask(message)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = flattened.chars();
    let mut bounded: String = chars.by_ref().take(MAX_ERROR_CHARS).collect();
    if chars.next().is_some() {
        bounded = bounded.chars().take(MAX_ERROR_CHARS - 1).collect();
        bounded.push('…');
    }
    bounded
}

/// Repairs describe only fixed rule names and numbers; no model text or ids.
pub(crate) fn window_warnings(window: usize, answer: &pass::Distilled) -> Vec<String> {
    answer
        .repairs
        .iter()
        .map(|repair| format!("window {window}: {repair}"))
        .collect()
}

/// The project a transcript is attributed to: the one its configured
/// project names are mentioned most for, else its cwd's.
#[must_use]
pub fn attributed_project(
    bytes: &[u8],
    config: &Config,
    project_of: impl Fn(&Path) -> Project,
) -> Project {
    let cwd = transcript::cwd(bytes).unwrap_or_default();
    let cwd_project = if cwd.is_empty() {
        Project::sanitized("")
    } else {
        project_of(Path::new(&cwd))
    };
    transcript::attribute(
        &transcript::mention_counts(bytes, &config.projects),
        &cwd_project,
    )
}
