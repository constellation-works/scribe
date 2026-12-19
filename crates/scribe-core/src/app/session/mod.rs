//! The `session` app: session records and the passes that write them
//! (`scribe session`; 2_design.md §6, §11, §15).
//!
//! `list` and `show` read only. `pass` settles or
//! prepares and applies Orbit windows. `catalog` and `rebuild` write records; `activate` and
//! `deactivate` write one record. The links, the activity switch, a
//! continuation's handoff and its predecessor are here too, for the hooks
//! and the consistency scan. Transcript inspection, which can precede any
//! session record, is the `transcript` app.

mod activity;
mod catalog;
mod continuation;
mod list;
mod pass;
mod rebuild;
pub(crate) mod rule;
mod show;
#[cfg(test)]
mod tests;
mod verb;
mod view;

use std::num::NonZeroU32;
use time::OffsetDateTime;

use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line};
use crate::runtime::error::CommandError;
use crate::runtime::error::{ReadError, WriteError};
use crate::runtime::{Ctx, PortError};
use crate::{Author, AuthorName, Provider, Redactor, SessionId, SessionLink, Store};
use rule::activity::ActiveOutcome;
use rule::control;

pub use activity::{
    ActivateInput, ActivityWritten, DeactivateInput, SessionRef, parse_session_ref,
};
pub(crate) use catalog::read_resolved;
pub use catalog::{
    Begun, CatalogBeginInput, CatalogBegun, CatalogError, CatalogInput, resolve_transcript,
};
pub(crate) use continuation::{ClearedPredecessor, cleared_predecessor, try_cleared_predecessor};
pub use list::{ListInput, Listed};
pub use pass::{
    ActivityAnswer, ApplyInput, ApplyOutput, ApplyStatus, Basis, CATALOG_COMMAND, CatalogSelection,
    CrewDraw, CrewPool, FailInput, FailReport, FailoverInput, FailoverOutput, Invocation,
    ModelAttempt, PASS_COMMAND, PASS_START_BY_SECONDS, PassPayload, PassReport, PassRunError,
    PrepareInput, Prepared, SessionPassInput, failover,
};
pub use rebuild::{
    REBUILD_COMMAND, RebuildApplied, RebuildApplyInput, RebuildBasis, RebuildCursor, RebuildError,
    RebuildFinishInput, RebuildFinished, RebuildInput, RebuildPrepareInput, RebuildPrepared,
    RebuildStatus,
};
pub(crate) use rule::activity::{SetActive, age_change, past_age};
pub(crate) use rule::control::{
    Change, Since, mark_due, mark_final, needs_cadence, switch_for_provider,
};
pub(crate) use rule::shell_word;
pub use show::Shown;
pub use verb::HandoffSelection;
pub use view::{SessionList, SessionView, list_sessions, session_view};

#[cfg(any(test, feature = "test-support"))]
pub use pass::{ClaimsWritten, PassVerbs, PassWindow, PassWrite, PassWritten, short_reason};
#[cfg(any(test, feature = "test-support"))]
pub use rebuild::{Finished, Mark, RebuildVerbs};
#[cfg(any(test, feature = "test-support"))]
pub use verb::SessionVerbs;

/// `session deactivate`'s command path in the audit log.
pub const DEACTIVATE_COMMAND: &str = "session deactivate";

/// `session activate`'s command path in the audit log.
pub const ACTIVATE_COMMAND: &str = "session activate";

/// A `session` command.
pub enum Command<'i> {
    /// `session list`.
    List(Box<ListInput>),
    /// `session show`: the record, or segment `segment` of its log.
    Show {
        /// The session: an id or unique prefix.
        id: SessionId,
        /// The segment, from 1.
        segment: Option<NonZeroU32>,
    },
    /// `session pass`.
    Pass(SessionPassInput, crate::Label),
    /// Select a pass window or settle a session deterministically.
    PassPrepare(PrepareInput, crate::Label),
    /// Verify a supplied answer and apply it to a prepared pass window.
    PassApply(Box<ApplyInput>, crate::Label),
    /// Record retry backoff for a failed Orbit step.
    PassFail(Box<FailInput>, crate::Label),
    /// `session catalog`: the switch only.
    Catalog(CatalogInput<'i>),
    /// The catalog job's `begin`: the switch, for the provider given or
    /// this default.
    CatalogBegin(CatalogBeginInput, Provider),
    /// `session rebuild`: its refusals, then the job's name.
    Rebuild(RebuildInput<'i>),
    /// Prepare the next rebuild window.
    RebuildPrepare(RebuildPrepareInput),
    /// Check and checkpoint one rebuild window.
    RebuildApply(Box<RebuildApplyInput>),
    /// Promote or rebase a complete rebuild checkpoint.
    RebuildFinish(Box<RebuildFinishInput>),
    /// `session deactivate`.
    Deactivate(DeactivateInput<'i>),
    /// `session activate`.
    Activate(ActivateInput<'i>),
}

impl Command<'_> {
    /// What the audit log records for this command, or `None` when it is
    /// not audited: a read writes nothing, not even an audit line (STD-01
    /// R31). Exhaustive, so a new command cannot compile without deciding
    /// (STD-02 R27).
    #[must_use]
    pub fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::List(_) | Self::Show { .. } => None,
            Self::Rebuild(_) | Self::RebuildPrepare(_) => Some(AuditMeta {
                command: REBUILD_COMMAND,
                mode: crate::runtime::audit::Mode::SessionStep,
            }),
            Self::RebuildApply(_) | Self::RebuildFinish(_) => Some(AuditMeta {
                command: REBUILD_COMMAND,
                mode: crate::runtime::audit::Mode::Items,
            }),
            // The catalog job's windows are audited as the catalog.
            Self::PassPrepare(input, _) if input.selection.catalog.is_some() => Some(AuditMeta {
                command: CATALOG_COMMAND,
                mode: crate::runtime::audit::Mode::Items,
            }),
            Self::PassApply(input, _)
                if input
                    .basis
                    .as_ref()
                    .is_some_and(|basis| basis.catalog().is_some()) =>
            {
                Some(AuditMeta {
                    command: CATALOG_COMMAND,
                    mode: crate::runtime::audit::Mode::Items,
                })
            }
            Self::PassFail(input, _)
                if input
                    .basis
                    .as_ref()
                    .is_some_and(|basis| basis.catalog().is_some()) =>
            {
                Some(AuditMeta {
                    command: CATALOG_COMMAND,
                    mode: crate::runtime::audit::Mode::Items,
                })
            }
            Self::Pass(..) | Self::PassPrepare(..) | Self::PassApply(..) | Self::PassFail(..) => {
                Some(AuditMeta {
                    command: PASS_COMMAND,
                    mode: crate::runtime::audit::Mode::Items,
                })
            }
            Self::Deactivate(_) => Some(AuditMeta {
                command: DEACTIVATE_COMMAND,
                mode: crate::runtime::audit::Mode::Items,
            }),
            Self::Activate(_) => Some(AuditMeta {
                command: ACTIVATE_COMMAND,
                mode: crate::runtime::audit::Mode::Items,
            }),
            Self::Catalog(_) | Self::CatalogBegin(..) => Some(AuditMeta {
                command: CATALOG_COMMAND,
                mode: crate::runtime::audit::Mode::SessionStep,
            }),
        }
    }

    /// The record and agent this command names, resolved before it runs so
    /// a refusal is attributable too. Exhaustive like [`Command::audit`].
    #[must_use]
    pub fn subject(&self, ctx: &Context) -> AuditSubject {
        match self {
            Self::PassPrepare(input, _) if input.selection.catalog.is_some() => catalog_subject(
                input
                    .selection
                    .sessions
                    .first()
                    .and_then(|id| resolved_id(ctx, id))
                    .as_ref(),
                input.selection.catalog.as_ref(),
            ),
            // Apply and fail name the author only: a subject's target would
            // replace every line's, and their lines name their own (the
            // session, and each closure and entry the window persisted).
            Self::PassApply(input, _) => input
                .basis
                .as_ref()
                .map(|basis| catalog_subject(None, basis.catalog()))
                .unwrap_or_default(),
            Self::PassFail(input, _) => input
                .basis
                .as_ref()
                .map(|basis| catalog_subject(None, basis.catalog()))
                .unwrap_or_default(),
            Self::List(_) | Self::Show { .. } | Self::Pass(..) | Self::PassPrepare(..) => {
                AuditSubject::default()
            }
            Self::CatalogBegin(input, provider) => AuditSubject {
                target: resolve_transcript(
                    &ctx.core(),
                    input.provider.unwrap_or(*provider),
                    &input.session,
                )
                .ok()
                .map(|id| format!("session:{id}")),
                author: Some(input.author.as_str().to_owned()),
            },
            Self::RebuildPrepare(input) => AuditSubject {
                target: resolved_id(ctx, &input.session).map(|id| format!("session:{id}")),
                author: Some(input.author.as_str().to_owned()),
            },
            Self::RebuildApply(input) => rebuild_subject(&input.basis),
            Self::RebuildFinish(input) => rebuild_subject(&input.basis),
            // A prefix is resolved before the line is written; an id that
            // resolves to no record leaves the target null, never the typed id.
            Self::Rebuild(input) => AuditSubject {
                target: resolved_id(ctx, input.id).map(|id| format!("session:{id}")),
                author: Some(input.author.as_str().to_owned()),
            },
            Self::Catalog(input) => AuditSubject {
                target: resolve_transcript(&ctx.core(), input.provider, input.id)
                    .ok()
                    .map(|id| format!("session:{id}")),
                author: Some(input.author.as_str().to_owned()),
            },
            Self::Deactivate(input) => activity_subject(ctx, &input.target, &input.author),
            Self::Activate(input) => activity_subject(ctx, &input.target, &input.author),
        }
    }
}

/// What a `session` or `transcript` command returns.
pub enum Outcome {
    /// What `list` found.
    Listed(Box<Listed>),
    /// What `show` read.
    Shown(Box<Shown>),
    /// What a `pass`, `catalog` or `rebuild` did.
    Passed(Box<PassReport>),
    /// A prepared pass window or model-free settlement.
    PassPrepared(Box<Prepared>),
    /// A pass apply or retry outcome.
    PassApplied(Box<ApplyOutput>),
    /// The catalog job's switch.
    CatalogBegun(Box<CatalogBegun>),
    /// The next rebuild window, or a ready checkpoint.
    RebuildPrepared(Box<RebuildPrepared>),
    /// A rebuild window's check.
    RebuildApplied(Box<RebuildApplied>),
    /// A rebuild's finish.
    RebuildFinished(Box<RebuildFinished>),
    /// Backoff for the active session, if its basis is still current.
    PassFailed(Box<FailReport>),
    /// The record an `activate` or `deactivate` left.
    Activity(Box<ActivityWritten>),
}

/// A pass, catalog or rebuild writes one line per session passed (see
/// [`PassReport`]'s lines); an activity write names its session when it
/// changed it.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        match self {
            Self::Passed(report) => pass_lines(report),
            Self::PassPrepared(prepared) => prepared
                .settled
                .iter()
                .flat_map(pass_payload_lines)
                .collect(),
            Self::PassApplied(applied) => applied
                .pass
                .iter()
                .flat_map(pass_payload_lines)
                .chain(
                    applied
                        .persisted_targets
                        .iter()
                        .chain(&applied.memory_targets)
                        .map(|id| Line::success(Some(id.clone()))),
                )
                .collect(),
            Self::PassFailed(failure) => failure
                .pass
                .as_ref()
                .map(pass_payload_lines)
                .unwrap_or_default(),
            // A switch written is one line; a resumed one writes nothing.
            Self::CatalogBegun(begun) => {
                if begun.wrote_switch {
                    vec![Line::success(Some(format!("session:{}", begun.session)))]
                } else {
                    Vec::new()
                }
            }
            // The checkpoint is private: only the finish that replaces the
            // record is a line, as the whole rebuild was one.
            Self::RebuildPrepared(_) | Self::RebuildApplied(_) => Vec::new(),
            Self::RebuildFinished(finished) => {
                finished.pass.iter().flat_map(pass_payload_lines).collect()
            }
            Self::Activity(written) => Line::written(
                Some(format!("session:{}", written.view.record.id)),
                written.changed,
            ),
            // Reads: never audited (STD-01 R31).
            Self::Listed(_) | Self::Shown(_) => vec![Line::success(None)],
        }
    }
}

/// Why a `session` or `transcript` command did not run.
#[derive(Debug)]
pub enum Error<E> {
    /// A read's error (`list`, `show`).
    Read(ReadError<E>),
    /// A record write's error (`activate`, `deactivate`).
    Write(WriteError<E>),
    /// A `pass`'s error.
    Pass(PassRunError<E>),
    /// A `catalog`'s error.
    Catalog(CatalogError<E>),
    /// A `rebuild`'s error.
    Rebuild(RebuildError<E>),
}

impl<E> From<ReadError<E>> for Error<E> {
    fn from(err: ReadError<E>) -> Self {
        Self::Read(err)
    }
}

impl<E> From<WriteError<E>> for Error<E> {
    fn from(err: WriteError<E>) -> Self {
        Self::Write(err)
    }
}

impl<E> From<PassRunError<E>> for Error<E> {
    fn from(err: PassRunError<E>) -> Self {
        Self::Pass(err)
    }
}

impl<E> From<CatalogError<E>> for Error<E> {
    fn from(err: CatalogError<E>) -> Self {
        Self::Catalog(err)
    }
}

impl<E> From<RebuildError<E>> for Error<E> {
    fn from(err: RebuildError<E>) -> Self {
        Self::Rebuild(err)
    }
}

/// `scribe session` and `scribe transcript`'s errors, each the variant it was
/// before the app moved.
impl From<Error<crate::runtime::error::CommandError>> for crate::runtime::error::CommandError {
    fn from(err: Error<crate::runtime::error::CommandError>) -> Self {
        match err {
            Error::Read(inner_error) => inner_error.into(),
            Error::Write(other_error) => other_error.into(),
            Error::Pass(cause) => cause.into(),
            Error::Catalog(source) => source.into(),
            Error::Rebuild(error) => error.into(),
        }
    }
}

/// A catalog job step's subject: its session and author. An ordinary
/// pass step names none.
fn catalog_subject(
    session: Option<&SessionId>,
    catalog: Option<&CatalogSelection>,
) -> AuditSubject {
    let Some(catalog) = catalog else {
        return AuditSubject::default();
    };
    AuditSubject {
        target: session.map(|id| format!("session:{id}")),
        author: Some(catalog.author.as_str().to_owned()),
    }
}

/// A rebuild step's subject, from its sealed basis.
fn rebuild_subject(basis: &RebuildBasis) -> AuditSubject {
    AuditSubject {
        target: Some(format!("session:{}", basis.session())),
        author: Some(basis.author().as_str().to_owned()),
    }
}

/// An activity verb's subject: the session a whole-session reference
/// resolves to, and the author. A segment reference names no target.
fn activity_subject(ctx: &Context, id: &SessionRef, author: &AuthorName) -> AuditSubject {
    let target = id
        .segment
        .is_none()
        .then(|| id.id.clone())
        .and_then(|id| resolved_id(ctx, &id))
        .map(|id| format!("session:{id}"));
    AuditSubject {
        target,
        author: Some(author.as_str().to_owned()),
    }
}

/// Dispatch the command through the kit with its declared audit policy.
///
/// # Errors
///
/// [`Error`]: the flow's own error, as it was before the app moved.
pub fn exec(ctx: &Context, command: Command<'_>) -> Result<Outcome, CommandError> {
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    execute(ctx, audit, |_handle| {
        Ok(run(&ctx.core(), ctx.provider(), command)?)
    })
}

/// Run `command` against `ctx` with no audit line, as the binary's catalog
/// and pass tests drive it.
///
/// # Errors
///
/// As [`exec`].
#[cfg(any(test, feature = "test-support"))]
pub fn exec_unaudited(ctx: &Context, command: Command<'_>) -> Result<Outcome, CommandError> {
    execute(ctx, None, |_handle| {
        Ok(run(&ctx.core(), ctx.provider(), command)?)
    })
}

/// Run `command` against `ctx`: dispatch only.
pub(crate) fn run<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    command: Command<'_>,
) -> Result<Outcome, Error<E>> {
    Ok(match command {
        Command::List(input) => Outcome::Listed(Box::new(list::list(ctx, *input)?)),
        Command::Show { id, segment } => Outcome::Shown(Box::new(show::show(ctx, &id, segment)?)),
        Command::Pass(input, host) => {
            Outcome::Passed(Box::new(pass::settle_only(ctx, &host, input, provider)?))
        }
        Command::PassPrepare(input, host) => {
            Outcome::PassPrepared(Box::new(pass::prepare(ctx, &host, input)?))
        }
        Command::PassApply(input, host) => {
            Outcome::PassApplied(Box::new(pass::apply(ctx, &host, *input)?))
        }
        Command::PassFail(input, host) => {
            Outcome::PassFailed(Box::new(pass::fail(ctx, &host, *input)?))
        }
        Command::Catalog(input) => Outcome::Passed(Box::new(catalog::run(ctx, input)?)),
        Command::CatalogBegin(input, provider) => {
            Outcome::CatalogBegun(Box::new(catalog::begin_job(ctx, input, provider)?))
        }
        Command::Rebuild(_) if provider == Provider::Antigravity => {
            return Err(WriteError::Usage(
                crate::runtime::error::ANTIGRAVITY_ORBIT_JOBS.to_owned(),
            )
            .into());
        }
        Command::Rebuild(input) => Outcome::Passed(Box::new(rebuild::check(ctx, &input)?)),
        Command::RebuildPrepare(input) => {
            Outcome::RebuildPrepared(Box::new(rebuild::prepare(ctx, input)?))
        }
        Command::RebuildApply(input) => {
            Outcome::RebuildApplied(Box::new(rebuild::apply(ctx, *input)?))
        }
        Command::RebuildFinish(input) => {
            Outcome::RebuildFinished(Box::new(rebuild::finish(ctx, *input)?))
        }
        Command::Deactivate(input) => {
            Outcome::Activity(Box::new(activity::deactivate(ctx, input)?))
        }
        Command::Activate(input) => Outcome::Activity(Box::new(activity::activate(ctx, input)?)),
    })
}

/// The session `id` (an id or unique prefix) resolves to, or `None` when it
/// does not: the audit subject's target, which [`Command::subject`] names
/// before the command runs.
#[must_use]
pub fn resolved_id(ctx: &Context, id: &SessionId) -> Option<SessionId> {
    ctx.store().read().sessions().resolve(id).ok()
}

/// Begin a catalog of `input` by `by`: its switch, whether this run wrote
/// it, and the bytes. `/scribe catalog <id>` runs this.
///
/// # Errors
///
/// [`CatalogError`]: a refusal, the transcript, or the store.
pub(crate) fn begin<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    input: &SessionId,
    by: Author,
) -> Result<Begun, CatalogError<E>> {
    catalog::begin(ctx, provider, input, by)
}

/// [`begin`] for the binary's tests.
///
/// # Errors
///
/// As [`begin`].
#[cfg(any(test, feature = "test-support"))]
pub fn begin_catalog(
    ctx: &Context,
    provider: Provider,
    input: &SessionId,
    by: Author,
) -> Result<Begun, CommandError> {
    Ok(catalog::begin(&ctx.core(), provider, input, by)?)
}

/// Link `session` to another, under the store lock, stamping `provider`.
///
/// # Errors
///
/// A refused link, or a store error.
pub(crate) fn link_session_for_provider(
    store: &Store,
    session: &SessionId,
    link: &SessionLink,
    on: bool,
    now: OffsetDateTime,
    provider: Provider,
) -> crate::Result<control::Linked> {
    verb::SessionVerbs::link_session_for_provider(store, session, link, on, now, provider)
}

/// Change many sessions' `active` or `keep_active` in one write, for the
/// consistency scan.
///
/// # Errors
///
/// A store error.
pub(crate) fn set_active_many(
    store: &Store,
    requests: &[(SessionId, SetActive)],
    now: OffsetDateTime,
    redactor: &Redactor,
) -> crate::Result<Vec<crate::Result<ActiveOutcome>>> {
    verb::SessionVerbs::set_active_many(store, requests, now, redactor)
}

/// Continue the handoff `selection` names into `child`: its body and
/// whether this changed anything, for the hooks.
///
/// # Errors
///
/// A refusal, or a store error.
pub(crate) fn continue_handoff(
    store: &Store,
    child: &SessionId,
    selection: HandoffSelection<'_>,
    now: OffsetDateTime,
    provider: Provider,
) -> crate::Result<Option<(String, bool)>> {
    verb::SessionVerbs::continue_handoff(store, child, selection, now, provider)
}

/// Set one metadata field of a session's record, for `/scribe session`.
///
/// # Errors
///
/// A refused field or value, or a store error.
pub(crate) fn update_session_metadata(
    store: &Store,
    id: &SessionId,
    field: &str,
    value: &str,
    redactor: &Redactor,
) -> crate::Result<()> {
    verb::SessionVerbs::update_session_metadata(store, id, field, value, redactor)
}

fn pass_line(pass: &PassPayload) -> Option<Line> {
    if pass.result == "waiting" {
        return None;
    }
    let target = Some(format!("session:{}", pass.session));
    Some(match pass.error_code {
        Some(code) => Line::failure(target, code),
        None => Line::success(target),
    })
}

/// A pass's line, then one `session:<id>/next` success line per refused
/// memory note it appended to the record's `next` (2_design.md §15.5): the
/// audit's `routed` count, ids only.
fn pass_payload_lines(pass: &PassPayload) -> Vec<Line> {
    let mut lines: Vec<Line> = pass_line(pass).into_iter().collect();
    if !lines.is_empty() {
        let target = format!("session:{}/next", pass.session);
        lines.extend((0..pass.memory_routed).map(|_| Line::success(Some(target.clone()))));
    }
    lines
}

/// One line per settled or failed pass and per persisted target.
fn pass_lines(report: &PassReport) -> Vec<Line> {
    let mut lines: Vec<Line> = report.passes.iter().flat_map(pass_payload_lines).collect();
    let failed = lines.iter().any(|line| line.error_code.is_some());
    if report.switch_written && !failed {
        let target = report
            .passes
            .first()
            .map(|pass| format!("session:{}", pass.session));
        lines.insert(0, Line::success(target));
    }
    for id in report
        .persisted_targets
        .iter()
        .chain(&report.memory_targets)
    {
        lines.push(Line::success(Some(id.clone())));
    }
    lines
}
