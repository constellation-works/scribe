//! The output layer: the only code that writes to stdout or stderr.
//!
//! Each top-level command owns its payloads and renderers in its own module
//! directly under `output/` (STD-02 R48); shared console, sink, envelope,
//! table, detail, color, printable and usage helpers live under `output/common/`.
//! This file wires those modules and re-exports the output surface.
//!
//! The process environment is captured by composition and passed in; this
//! module reads none of it (STD-02 R3, R7).

mod brief;
mod catch_up;
pub(crate) mod common;
mod entry;
mod export;
mod group;
mod hook;
mod init;
mod mark;
mod memory;
pub(crate) mod message;
mod plugin;
mod proposal;
mod search;
mod session;
mod status;
mod store;
mod tag;
mod transcript;
mod update;

use scribe_core::ShortIds;
use std::io::Write;
use time::OffsetDateTime;

use crate::error::CliError;
use common::console::{RenderOutput, SinkStyle, emit_list_diagnostics, notice};
use session::ActiveColumn;

pub(crate) use brief::BriefPayload;
pub(crate) use catch_up::CatchUpPayload;
pub(crate) use common::console::{
    Console, Hidden, Sink, ask, ask_hidden, finish, finish_parse_error, help_width, init_logging,
    try_handle_completions, warn,
};
pub(crate) use common::record::WarningPayload;
pub(crate) use entry::EntryPayload;
pub(crate) use export::ExportPayload;
pub(crate) use hook::HookReply;
pub(crate) use init::InitSummaries;
pub(crate) use memory::{
    MemoryBlockPayload, MemoryPayload, MemoryRulesPayload, RefreshPayload, RefreshRetryPayload,
    RevisionPayload,
};
pub(crate) use plugin::{PluginError, PluginReply};
pub(crate) use proposal::ProposalPayload;
pub(crate) use search::HitPayload;
#[cfg(test)]
pub(crate) use session::PassPayload;
pub(crate) use session::pass_failure;
pub(crate) use session::{Kin, PassReport, SessionHandoffsPayload, SessionPayload, TreeRow};
pub(crate) use status::{StatusPayload, TimerRefresh};
pub(crate) use store::MigratePayload;
pub(crate) use tag::{TagPayload, TagShowPayload};
pub(crate) use transcript::TranscriptPayload;

/// The records a list returned, by kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Records {
    Groups(Vec<scribe_core::group::Group>),
    Entries(Vec<EntryPayload>),
    /// `session list`; `active_column` with `--include-inactive`, which adds
    /// an `active` column to the human forms.
    Sessions {
        items: Vec<SessionPayload>,
        active_column: bool,
    },
    /// `session list --tree`: sessions in tree order, each with its depth.
    SessionTree {
        rows: Vec<TreeRow>,
        active_column: bool,
    },
    Proposals(Vec<ProposalPayload>),
    Tags(Vec<TagPayload>),
    /// `scribe search`, best first.
    Hits {
        /// The hits.
        items: Vec<HitPayload>,
        /// `scribe` as the caller must run it to read the same store.
        program: String,
        /// Message ids that name one turn only beside their session.
        holders: scribe_core::app::message::Holders,
    },
    /// `transcript list`.
    Transcripts(Vec<TranscriptPayload>),
    /// `entry mark`: `#scribe` markers as `marks.json` stores them.
    Marks(Vec<scribe_core::annotation::MarkRecord>),
}

impl Records {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Groups(groups) => groups.len(),
            Self::Entries(entry_payload_list) => entry_payload_list.len(),
            Self::Sessions { items, .. } => items.len(),
            Self::SessionTree { rows, .. } => rows.len(),
            Self::Proposals(proposal_payload_list) => proposal_payload_list.len(),
            Self::Tags(tag_payload_list) => tag_payload_list.len(),
            Self::Hits { items, .. } => items.len(),
            Self::Transcripts(payloads) => payloads.len(),
            Self::Marks(records) => records.len(),
        }
    }
}

/// One record a `show` returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Record {
    Group(Box<scribe_core::group::Group>),
    Tag(Box<scribe_core::StoreTag>),
    TagRules(Box<TagShowPayload>),
    Proposal(Box<ProposalPayload>),
    Entry(Box<EntryPayload>),
    Session(Box<SessionPayload>),
    /// `session show <id>` for a session with handoff(s) and no session record.
    SessionHandoffs(Box<SessionHandoffsPayload>),
    Transcript(Box<TranscriptPayload>),
    /// One memory file.
    Memory(Box<MemoryPayload>),
    /// `memory show` with no id: the memory block.
    MemoryBlock(Box<MemoryBlockPayload>),
    /// `memory show --revision`.
    MemoryRevision(Box<RevisionPayload>),
    /// `memory refresh` or `memory apply` (written).
    MemoryRefresh(Box<RefreshPayload>),
    /// `memory prepare`.
    MemoryPrepare(Box<scribe_core::app::memory::PreparedRefresh>),
    /// `memory apply` returning a conditional retry refusal.
    MemoryRefreshRetry(Box<RefreshRetryPayload>),
    /// `store migrate`: the archives imported into `scribe.db`.
    StoreMigrate(Box<MigratePayload>),
    /// `export`: what was written where.
    Export(Box<ExportPayload>),
    /// `memory rules`.
    MemoryRules(Box<MemoryRulesPayload>),
    /// `brief`.
    Brief(Box<BriefPayload>),
    /// `status`.
    Status(Box<StatusPayload>),
    /// `status --check`.
    StatusCheck(Box<scribe_core::app::work::Check>),
    /// `summary on` or `summary off`.
    Summaries(Box<scribe_core::app::work::Switched>),
    /// `summary profile`.
    ProfileWriter(Box<scribe_core::app::work::Chosen>),
    /// `work`.
    Worked(Box<scribe_core::app::work::Report>),
}

/// What a command produced, before rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Output {
    Messages {
        /// The turns read.
        page: Box<scribe_core::app::message::Outcome>,
        /// The commands a listing names; `None` for `message show`.
        listing: Option<message::Listing>,
        /// Lines for stderr.
        notices: Vec<String>,
    },
    /// Provider integration scaffold result.
    Init {
        /// Init's own report.
        report: scribe_core::app::init::InitReport,
        /// What init did about summaries, in `--json`, where there is one
        /// report at the end; `None` where [`Self::InitSummaries`] follows.
        summaries: Option<Box<InitSummaries>>,
    },
    /// What init did about summaries, after its report.
    InitSummaries(Box<InitSummaries>),
    /// What `update` found and did.
    Update(scribe_core::app::update::UpdateReport),
    /// What `summary refresh` did about the timer's job.
    TimerRefresh(Box<TimerRefresh>),
    /// A list result.
    List {
        /// The records returned, in order.
        records: Records,
        /// How many matched before the limit; more than the records when the
        /// list was cut.
        total: usize,
        /// Files left out because they did not parse; each is also a stderr
        /// line.
        warnings: Vec<WarningPayload>,
        /// Lines for stderr, printed in every mode (STD-01 R12): what was
        /// searched when nothing matched (R16), or that the list was cut
        /// (R34).
        notices: Vec<String>,
        /// The stored messages a default `search` found when no entry or
        /// session matched (`message_matches` in `--json`); `None` otherwise,
        /// and then the key is absent.
        message_matches: Option<usize>,
    },
    /// A single record (`show`).
    Show {
        /// The record.
        record: Record,
    },
    /// The record a direct write verb wrote, in the `show` shape (`entry`,
    /// `tag` and `proposal` writes; `session activate`, `session deactivate`).
    Written {
        /// The record as it now stands.
        record: Record,
        /// Whether the write changed it; an unchanged write is not audited.
        changed: bool,
        /// Lines for stderr, printed in every mode: `nothing changed`, or
        /// that a deactivation unpinned the session.
        notices: Vec<String>,
    },
    /// Bounded evidence for a group close.
    GroupEvidence(serde_json::Value),
    /// A hook's reply.
    Hook(HookReply),
    /// An Antigravity hook's reply, in Antigravity's hook protocol.
    AntigravityHook(HookReply),
    /// A session pass's report.
    Pass(PassReport),
    /// What `session catch-up` saved.
    CaughtUp(CatchUpPayload),
    /// A session pass prepare or apply result.
    PassStep(serde_json::Value),
    /// A plugin tool call's envelope.
    Plugin(PluginReply),
}

impl Output {
    /// A direct write's outcome. An unchanged write says `nothing changed`
    /// on stderr and is not audited.
    pub(crate) fn written(record: Record, changed: bool) -> Self {
        let notices = if changed {
            Vec::new()
        } else {
            vec![String::from("nothing changed")]
        };
        Self::Written {
            record,
            changed,
            notices,
        }
    }
}

impl RenderOutput for Output {
    fn sink_style(&self) -> SinkStyle {
        match self {
            Self::Hook(_) | Self::AntigravityHook(_) | Self::Plugin(_) => {
                SinkStyle::MachineCompactJson
            }
            Self::GroupEvidence(_) | Self::PassStep(_) => SinkStyle::MachinePrettyJson,
            Self::Messages { .. }
            | Self::Init { .. }
            | Self::InitSummaries(_)
            | Self::Update(_)
            | Self::TimerRefresh(_)
            | Self::List { .. }
            | Self::Show { .. }
            | Self::Written { .. }
            | Self::CaughtUp(_)
            | Self::Pass(_) => SinkStyle::Pretty,
        }
    }

    fn emit<O: Write, E: Write>(
        &self,
        sink: &mut Sink<O, E>,
        shorts: &ShortIds,
        now: OffsetDateTime,
    ) -> cw_cli::Result<()> {
        match self {
            Self::Messages {
                page,
                listing,
                notices,
            } => {
                for text in notices {
                    notice(sink, text);
                }
                message::emit(sink, shorts, now, page, listing.as_ref())
            }
            Self::Init { report, summaries } => init::emit(sink, report, summaries.as_deref()),
            // Where init set the switch, it shows as `summary on` shows it.
            Self::InitSummaries(summaries) => {
                init::say_summaries(sink, summaries);
                match &summaries.switch {
                    Some(switched) => status::show_summaries(sink, now, switched),
                    None => Ok(()),
                }
            }
            Self::Update(report) => update::emit(sink, report),
            Self::TimerRefresh(refresh) => status::emit_timer_refresh(sink, refresh),
            Self::List {
                records,
                total,
                warnings,
                notices,
                message_matches,
            } => {
                emit_list_diagnostics(sink, warnings, notices);
                list(
                    sink,
                    shorts,
                    now,
                    records,
                    *total,
                    warnings,
                    *message_matches,
                )
            }
            Self::Show { record } => show(sink, shorts, now, record),
            Self::Written {
                record, notices, ..
            } => {
                for text in notices {
                    notice(sink, text);
                }
                show(sink, shorts, now, record)
            }
            Self::GroupEvidence(value) => group::emit_evidence(sink, value),
            Self::Hook(reply) => hook::emit(sink, reply),
            Self::AntigravityHook(reply) => hook::emit_antigravity(sink, reply),
            Self::Pass(report) => session::emit_pass(sink, shorts, report),
            Self::CaughtUp(done) => catch_up::emit(sink, now, done),
            Self::PassStep(value) => session::emit_pass_step(sink, value),
            Self::Plugin(reply) => plugin::emit(sink, reply),
        }
    }

    fn after_emit(&self) -> Result<(), CliError> {
        match self {
            Self::Pass(report) => pass_failure(report).map_or(Ok(()), Err),
            Self::CaughtUp(done) => done.failure().map_or(Ok(()), Err),
            Self::Written {
                record: Record::Summaries(switched),
                ..
            } => status::timer_failure(switched)
                .or_else(|| status::sign_in_left(switched))
                .map_or(Ok(()), Err),
            // A switch that init set ends as `summary on` does: the
            // report first, then the failure of the timer's load.
            Self::Init {
                summaries: Some(summaries),
                ..
            }
            | Self::InitSummaries(summaries) => summaries
                .switch
                .as_deref()
                .and_then(status::timer_failure)
                .map_or(Ok(()), Err),
            Self::Messages { .. }
            | Self::Init {
                summaries: None, ..
            }
            | Self::Update(_)
            | Self::TimerRefresh(_)
            | Self::List { .. }
            | Self::Show { .. }
            | Self::Written { .. }
            | Self::PassStep(_)
            | Self::GroupEvidence(_)
            | Self::Hook(_)
            | Self::AntigravityHook(_)
            | Self::Plugin(_) => Ok(()),
        }
    }
}

fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    records: &Records,
    total: usize,
    warnings: &[WarningPayload],
    message_matches: Option<usize>,
) -> cw_cli::Result<()> {
    match records {
        Records::Groups(items) => group::list(sink, shorts, now, items, total, warnings),
        Records::Entries(items) => entry::list(sink, now, items, total, warnings),
        Records::Sessions {
            items,
            active_column,
        } => session::list(
            sink,
            shorts,
            now,
            items,
            ActiveColumn::from_flag(*active_column),
            total,
            warnings,
        ),
        Records::SessionTree {
            rows,
            active_column,
        } => session::list_tree(
            sink,
            shorts,
            now,
            rows,
            ActiveColumn::from_flag(*active_column),
            total,
            warnings,
        ),
        Records::Proposals(items) => proposal::list(sink, shorts, now, items, total, warnings),
        Records::Tags(items) => tag::list(sink, items, total, warnings),
        Records::Hits {
            items,
            program,
            holders,
        } => {
            let page = search::Page {
                items,
                total,
                warnings,
                message_matches,
                program,
                holders,
            };
            search::list(sink, shorts, now, &page)
        }
        Records::Transcripts(items) => transcript::list(sink, shorts, now, items, total, warnings),
        Records::Marks(items) => mark::list(sink, shorts, now, items, total, warnings),
    }
}

fn show<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    record: &Record,
) -> cw_cli::Result<()> {
    match record {
        Record::Group(group) => group::show(sink, shorts, now, group),
        Record::Tag(tag) => tag::show(sink, now, tag),
        Record::TagRules(tag) => tag::show_rules(sink, now, tag),
        Record::Proposal(proposal) => proposal::show(sink, shorts, now, proposal),
        Record::Entry(entry) => entry::show(sink, shorts, now, entry),
        Record::Session(session) => session::show(sink, shorts, now, session),
        Record::SessionHandoffs(handoffs) => session::show_handoffs(sink, shorts, now, handoffs),
        Record::Transcript(transcript) => transcript::show(sink, shorts, now, transcript),
        Record::Memory(item) => memory::show(sink, now, item),
        Record::MemoryBlock(block) => memory::show_block(sink, now, block),
        Record::MemoryRevision(revision) => memory::show_revision(sink, now, revision),
        Record::MemoryRefresh(refresh) => memory::show_refresh(sink, now, refresh),
        Record::MemoryPrepare(prepared) => memory::show_prepare(sink, now, prepared),
        Record::MemoryRefreshRetry(retry) => memory::show_refresh_retry(sink, now, retry),
        Record::StoreMigrate(report) => store::show(sink, now, report),
        Record::Export(report) => export::show(sink, now, report),
        Record::MemoryRules(rules) => memory::show_rules(sink, rules),
        Record::Status(status) => status::show(sink, now, status),
        Record::StatusCheck(check) => status::show_check(sink, now, check),
        Record::Summaries(switched) => status::show_summaries(sink, now, switched),
        Record::ProfileWriter(chosen) => status::show_profile_writer(sink, now, chosen),
        Record::Worked(report) => status::show_worked(sink, now, report),
        Record::Brief(brief) => brief::show(sink, now, brief),
    }
}

#[cfg(test)]
mod tests;
