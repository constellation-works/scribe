//! The `consistency` app: the weekly scan that opens review proposals,
//! finishes approvals cut short and deactivates stale sessions
//! (`scribe consistency scan`, and its routine; 2_design.md §16).

pub(crate) mod rule;
mod scan;
#[cfg(test)]
mod tests;

use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line};
use crate::runtime::error::CommandError;
use crate::runtime::{Ctx, PortError};

pub use scan::{COMMAND, Deactivated, DeactivationFailed, ScanError, ScanOutcome};

/// A `consistency` command.
pub enum Command {
    /// `consistency scan`.
    Scan,
}

impl Command {
    /// What the audit log records for this command, or `None` when it is
    /// not audited: a read writes nothing, not even an audit line (STD-01
    /// R31). Exhaustive, so a new command cannot compile without deciding
    /// (STD-02 R27).
    #[must_use]
    pub fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Scan => Some(AuditMeta {
                command: COMMAND,
                mode: crate::runtime::audit::Mode::Items,
            }),
        }
    }

    /// The record and agent this command names: none.
    #[must_use]
    pub fn subject(&self, _ctx: &Context) -> AuditSubject {
        match self {
            Self::Scan => AuditSubject::default(),
        }
    }
}

/// What a `consistency` command returns.
pub enum Outcome {
    /// What the scan did.
    Scanned(Box<ScanOutcome>),
}

/// A scan writes one line per entry re-applied, per proposal opened, closed
/// or covered, per session deactivated, and one failure line per
/// deactivation that failed; none when it changed nothing.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        let Self::Scanned(outcome) = self;
        outcome
            .reapplied
            .applied
            .iter()
            .map(|reapplied| Line::success(Some(reapplied.entry.to_string())))
            .chain(
                outcome
                    .opened
                    .iter()
                    .map(|proposal| Line::success(Some(proposal.id.to_string()))),
            )
            .chain(
                outcome
                    .closed
                    .iter()
                    .map(|proposal| Line::success(Some(proposal.id.to_string()))),
            )
            .chain(
                outcome
                    .reapplied
                    .covered
                    .iter()
                    .map(|item| Line::success(Some(item.proposal.to_string()))),
            )
            .chain(
                outcome.deactivated.iter().map(|deactivated| {
                    Line::success(Some(format!("session:{}", deactivated.session)))
                }),
            )
            .chain(outcome.failed_deactivations.iter().map(|failed| {
                Line::failure(
                    Some(format!("session:{}", failed.session)),
                    failed.error_code,
                )
            }))
            .collect()
    }
}

/// Why a `consistency` command did not run.
pub type Error<E> = ScanError<E>;

/// Dispatch the command through the kit with its declared audit policy.
///
/// # Errors
///
/// [`ScanError`]: the config, the redactor, or a store error.
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError> {
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    execute(ctx, audit, |_handle| Ok(run(&ctx.core(), command)?))
}

/// Run `command` against `ctx`: dispatch only.
pub(crate) fn run<E: PortError>(ctx: &Ctx<'_, E>, command: Command) -> Result<Outcome, Error<E>> {
    match command {
        Command::Scan => Ok(Outcome::Scanned(Box::new(scan::run(ctx)?))),
    }
}
