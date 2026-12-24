//! The `init` app: `scribe init`, which scaffolds the embedded skill and the
//! selected provider's hooks in one existing project directory
//! (2_design.md §15). Project setup is its own subject: it writes the
//! project's files and does not share the `store` app's resource (STD-02@8
//! §R45; ORB-28770). Its one store write records the project in the root's
//! `init_targets`, the only projects `scribe update` converges.
//!
//! The command is one call to the project installer (`install.rs`). It calls
//! no other app.

mod install;

use std::path::Path;

use crate::Provider;
use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line};
use crate::runtime::error::CommandError;

pub use install::{InitFile, InitReport, integration_hooks};

/// An `init` command.
pub enum Command<'i> {
    /// `init`: install the skill, its files and the provider's hooks in
    /// `target`, pointing the hooks at the running executable.
    Init {
        /// The project directory.
        target: &'i Path,
        /// The provider whose hooks are installed.
        provider: Provider,
        /// The skill's `SKILL.md`.
        skill: &'i str,
        /// The skill's other files: a skill-relative path and its text.
        skill_files: &'i [(&'i str, &'i str)],
    },
}

impl Command<'_> {
    /// What the audit log records for this command, or `None` when it is
    /// not audited: a read writes nothing, not even an audit line (STD-01
    /// R31). Exhaustive, so a new command cannot compile without deciding
    /// (STD-02 R27).
    #[must_use]
    pub fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Init { .. } => Some(AuditMeta {
                command: "init",
                mode: crate::runtime::audit::Mode::Stepwise,
            }),
        }
    }

    /// The record and agent this command names: none, since `init` names
    /// its own in its audit line.
    #[must_use]
    pub fn subject(&self, _ctx: &Context) -> AuditSubject {
        AuditSubject::default()
    }
}

/// What an `init` command returns.
pub enum Outcome {
    /// What `init` installed.
    Initialized(Box<InitReport>),
}

/// `init` writes its line only when it changed a file or recorded the
/// project, naming the provider.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        match self {
            Self::Initialized(report) => Line::written(
                Some(report.provider.to_string()),
                report.changed || report.recorded,
            ),
        }
    }
}

/// Why an `init` command did not run.
pub type Error = crate::Error;

/// Dispatch the command through the kit with its declared audit policy.
/// the running executable, which its hooks point at. Init is the top of the
/// app order, so no app calls it and it has no `run` of its own.
///
/// # Errors
///
/// A refused or failed install, a runtime missing from `PATH`, or an
/// executable path that cannot be read or is not UTF-8.
pub fn exec(ctx: &Context, command: Command<'_>) -> Result<Outcome, CommandError> {
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    let Outcome::Initialized(mut report) = execute(ctx, audit, |handle| {
        Ok(match command {
            Command::Init {
                target,
                provider,
                skill,
                skill_files,
            } => {
                ctx.require_runtime(provider)?;
                let binary = crate::composition::current_exe()?;
                let mut report = install::install(
                    target,
                    provider,
                    &binary,
                    skill,
                    skill_files,
                    |project| {
                        ctx.store()
                            .read()
                            .init_targets()
                            .contains(provider, project)
                    },
                    || {
                        handle.admit([cw_app::Item::wrote(Some(provider.to_string()))])?;
                        Ok(())
                    },
                )?;
                // The project lock ends when `install` returns. Insert after
                // that, and report `recorded` from whether this insert added
                // the row: a second init can pass the earlier check and then
                // lose the insert. A failure here leaves the receipt
                // unrecorded, and rerunning init records it.
                if report.recorded {
                    #[cfg(any(test, feature = "test-support"))]
                    pause_at_record_boundary();
                    let changed = report.changed;
                    let target = report.target.clone();
                    let inserted = ctx.store().write(|tx| -> Result<bool, CommandError> {
                        let inserted = tx.init_targets().record(provider, &target)?;
                        if inserted && !changed {
                            handle.admit([cw_app::Item::wrote(Some(provider.to_string()))])?;
                        }
                        Ok(inserted)
                    })?;
                    report.recorded = inserted;
                }
                Outcome::Initialized(Box::new(report))
            }
        })
    })?;
    // `scribe update` runs this command of the new binary in each project.
    // It is the first run of that binary, and so where the timer's job is
    // brought up to it. After init's own work, which it can never undo.
    report.timer = crate::app::session::refresh_timer(ctx);
    Ok(Outcome::Initialized(report))
}

/// Test seam at the init-target insert. `wait` runs after the project lock
/// is released and before `INSERT OR IGNORE`, so two inits can both observe
/// a missing row and then race the insert. `None` clears it. Production
/// builds omit the seam.
#[cfg(any(test, feature = "test-support"))]
pub fn set_record_boundary(wait: Option<std::sync::Arc<dyn Fn() + Send + Sync>>) {
    *record_boundary()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = wait;
}

#[cfg(any(test, feature = "test-support"))]
fn record_boundary() -> &'static std::sync::Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>> {
    static GATE: std::sync::Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>> =
        std::sync::Mutex::new(None);
    &GATE
}

#[cfg(any(test, feature = "test-support"))]
fn pause_at_record_boundary() {
    let wait = record_boundary()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(wait) = wait {
        wait();
    }
}
