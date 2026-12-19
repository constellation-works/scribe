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
    execute(ctx, audit, |handle| {
        Ok(match command {
            Command::Init {
                target,
                provider,
                skill,
                skill_files,
            } => {
                ctx.require_runtime(provider)?;
                let binary = crate::composition::current_exe()?;
                let report = install::install(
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
                // Recorded after the files, so a project is never recorded
                // without its receipt; a failure here leaves the receipt
                // unrecorded, and rerunning init records it.
                if report.recorded {
                    ctx.store()
                        .write(|tx| tx.init_targets().record(provider, &report.target))?;
                }
                Outcome::Initialized(Box::new(report))
            }
        })
    })
}
