//! The `update` app: `scribe update`, which installs a published release of
//! scribe over the running executable and then converges the projects
//! `scribe init` recorded in the scribe root, through the new binary's own
//! `init` (docs/guide/update.md; docs/design/0-scribe/4_decisions.md,
//! "`scribe update` runs supervised children"). It writes host files, not
//! the store; it only reads the store's record of initialized projects.
//!
//! It calls no other app: the convergence runs the new binary as a child,
//! because only the new binary embeds the new skill (`child.rs`).

mod child;
mod flow;
mod release;

use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::Provider;
use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line};
use crate::runtime::error::CommandError;

pub use release::Version;

/// An `update` command.
pub enum Command<'u> {
    /// `update`: install `version`, or the newest published release, then
    /// converge the scaffolded projects in `target`. With `check`, only
    /// report what would happen.
    Update {
        /// The exact release to install, or `None` for the newest.
        version: Option<Version>,
        /// Report without downloading, installing or converging anything.
        check: bool,
        /// The project directory whose `scribe init` receipts are converged,
        /// or `None` for the working directory.
        target: Option<&'u Path>,
    },
}

impl Command<'_> {
    /// What the audit log records for this command, or `None` for the
    /// read-only `--check` (STD-01 R31). Exhaustive, so a new command cannot
    /// compile without deciding (STD-02 R27).
    #[must_use]
    pub fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Update { check: true, .. } => None,
            Self::Update { check: false, .. } => Some(AuditMeta {
                command: "update",
                mode: crate::runtime::audit::Mode::Stepwise,
            }),
        }
    }

    /// The record and agent this command names: none.
    #[must_use]
    pub fn subject(&self, _ctx: &Context) -> AuditSubject {
        AuditSubject::default()
    }
}

/// Who installed the running executable, from recorded provenance, and so
/// what `update` may do with it (STD-03 R29).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channel {
    /// `install.sh` (or an earlier `update`): the receipt beside the binary
    /// holds its digest, so `update` replaces it in place.
    Installer,
    /// The npm package `@orbit-tools/scribe`, whose manifest is above the
    /// binary: `update` upgrades it through `npm install -g`.
    Npm,
    /// Neither (`make install`, a copy, or a binary changed since): `update`
    /// reports how to install the release by hand and never replaces it.
    Unowned,
}

/// What `update` did, or would do, with the executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BinaryStatus {
    /// The running executable is already the release.
    Current,
    /// `--check`: the release differs from the running executable.
    Available,
    /// `--check` without `--version`: the newest published release is older
    /// than the running executable, which `update` keeps.
    Newer,
    /// The verified release replaced the executable.
    Replaced,
    /// `npm install -g` upgraded the package.
    Upgraded,
}

/// What `update` did, or would do, with one scaffolded project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectStatus {
    /// `--check`: a receipt is there, so `update` would converge it.
    Found,
    /// The new binary's `init` left every file as it was.
    Unchanged,
    /// The new binary's `init` changed a scaffolded file.
    Updated,
}

/// One project `scribe init` scaffolded for one provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Project {
    /// The provider whose receipt was found.
    pub provider: Provider,
    /// The project directory.
    pub target: PathBuf,
    /// What happened to it.
    pub status: ProjectStatus,
}

/// A `scribe init` receipt in the target directory for a project this
/// scribe root has no record of `scribe init` setting up: `update` reports
/// it and leaves the project as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unrecorded {
    /// The provider whose receipt was found.
    pub provider: Provider,
    /// The project directory.
    pub target: PathBuf,
}

/// What `update` found and did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateReport {
    /// The version of the executable that ran `update`.
    pub running: String,
    /// The release resolved: `--version`, or the newest published.
    pub release: String,
    /// Who owns the executable.
    pub channel: Channel,
    /// The executable, resolved.
    pub executable: PathBuf,
    /// What happened to the executable.
    pub binary: BinaryStatus,
    /// The scaffolded projects found in the target directory that
    /// `scribe init` recorded in this scribe root: the ones converged.
    pub projects: Vec<Project>,
    /// The receipts found in the target directory for projects this scribe
    /// root has no record of: reported, never converged.
    pub unrecorded: Vec<Unrecorded>,
    /// Whether anything changed: the executable or a project's files.
    pub changed: bool,
    /// The steps left to the user.
    pub next: Vec<String>,
}

/// What an `update` command returns.
pub enum Outcome {
    /// What `update` found and did.
    Updated(Box<UpdateReport>),
}

/// `update` writes its line only when it changed something.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        match self {
            Self::Updated(report) => Line::written(Some(report.release.clone()), report.changed),
        }
    }
}

/// Why an `update` command did not run.
pub type Error = crate::Error;

/// Dispatch the command through the kit with its declared audit policy.
/// `update` calls no app and no app calls it, so it has no `run` of its own.
///
/// # Errors
///
/// A release that cannot be resolved, downloaded or verified, an executable
/// that is not this install's to replace or cannot be, npm missing where it
/// owns the executable, or a project whose `init` fails.
pub fn exec(ctx: &Context, command: Command<'_>) -> Result<Outcome, CommandError> {
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    execute(ctx, audit, |handle| {
        Ok(match command {
            Command::Update {
                version,
                check,
                target,
            } => Outcome::Updated(Box::new(flow::update(
                ctx,
                &child::Supervised::new(ctx),
                &flow::Executable::current()?,
                flow::Request {
                    version,
                    check,
                    target,
                },
                || ctx.release_signing_pub(),
                |release| {
                    handle.admit([cw_app::Item::wrote(Some(release.to_string()))])?;
                    Ok(())
                },
            )?)),
        })
    })
}

#[cfg(test)]
mod tests;
