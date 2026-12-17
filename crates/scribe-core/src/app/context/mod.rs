//! Model-free discovery, rebuild and inspection of authorized retained history.

mod directory;
mod evidence;
mod index;
mod inventory;
mod rank;
mod rebuild;
#[cfg(test)]
mod tests;

use serde::Serialize;

use crate::app::message::{self, Filter};
use crate::composition::Context;
use crate::runtime::{Ctx, PortError};
use crate::{CommandError, Project, SessionFilter};

pub use evidence::{Directory, Discovery, Dossier, Line, Mentions};
pub use inventory::{Counts, Inventory};

/// A caller-selected hop, with no persisted traversal state.
pub struct Expansion {
    /// Stable anchor identity.
    pub id: String,
    /// Exact slot filter.
    pub slot: Option<String>,
    /// Bound page token.
    pub cursor: Option<String>,
    /// Restrictive scope.
    pub project: Option<Project>,
}

/// A model-free catalog request.
pub enum Command {
    /// Rebuild the anchor layer with an optional explicit manifest.
    Rebuild(Option<std::path::PathBuf>),
    /// Open one directory without discovery.
    Expand(Expansion),
    /// Analyze retained turns without extracting or saving assertions.
    Inventory,
    /// Task words, disambiguating project and restrictive project.
    Discover(String, Option<Project>, Option<Project>),
}

impl Command {
    /// A whole-layer rebuild has no individual record or author.
    #[must_use]
    pub fn subject(&self, _ctx: &Context) -> crate::runtime::audit::AuditSubject {
        crate::runtime::audit::AuditSubject::default()
    }

    /// Only explicit rebuilds mutate the catalog.
    #[must_use]
    pub fn audit(&self) -> Option<crate::runtime::audit::AuditMeta> {
        use crate::runtime::audit::{AuditMeta, Mode};
        match self {
            Self::Rebuild(_) => Some(AuditMeta {
                command: "context rebuild",
                mode: Mode::Independent,
            }),
            Self::Discover(..) | Self::Inventory | Self::Expand(_) => None,
        }
    }
}

/// Structured evidence or aggregate counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Outcome {
    /// Published generation.
    Rebuilt {
        /// Replaced layer.
        layer: &'static str,
        /// Published identifier.
        generation: i64,
        /// Eligible records.
        sources: usize,
        /// Recovered a staged generation.
        resumed: bool,
    },
    /// Dry measurement.
    Inventory(Inventory),
    /// Ranked sources.
    Discovery(Discovery),
}

impl crate::runtime::audit::Audited for Outcome {
    fn lines(&self) -> Vec<crate::runtime::audit::Line> {
        Vec::new()
    }
}

/// Failure while reading or validating the request.
pub type Error = CommandError;

/// Execute without a model.
///
/// # Errors
/// Store errors and invalid discovery input.
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError> {
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    crate::composition::execute(ctx, audit, |_| run(&ctx.core(), command))
}

pub(crate) fn run<E: PortError>(ctx: &Ctx<'_, E>, command: Command) -> Result<Outcome, Error> {
    let read = ctx.store.read();
    let stamp = read.messages().catalog_stamp()?;
    let generation = read.catalog().generation()?;
    let outcome = match command {
        Command::Rebuild(path) => return rebuild::rebuild(ctx.store, path),
        Command::Inventory => {
            let records = message::records(read, &Filter::default(), &[])?;
            Outcome::Inventory(inventory::measure(&records, stamp.is_some()))
        }
        Command::Discover(terms, about, project) => {
            if stamp.is_none() {
                return Ok(Outcome::Discovery(Discovery::unavailable()));
            }
            Outcome::Discovery(with_index(read, generation, project, |index| {
                rank::discover(read, &terms, about.as_ref(), index)
            })?)
        }
        Command::Expand(args) => Outcome::Discovery(with_index(
            read,
            generation,
            args.project.clone(),
            |index| index.expand(&args),
        )?),
    };
    if generation != read.catalog().generation()? || stamp != read.messages().catalog_stamp()? {
        return Err(crate::Error::MessageCursor.into());
    }
    Ok(outcome)
}

fn with_index(
    read: crate::Snapshot<'_>,
    generation: Option<(i64, i64)>,
    project: Option<Project>,
    run: impl FnOnce(&index::Index<'_>) -> Result<Discovery, Error>,
) -> Result<Discovery, Error> {
    let sessions = crate::app::session::list_sessions(
        &read,
        &SessionFilter {
            project: project.clone(),
            ..SessionFilter::default()
        },
        None,
    )?;
    let records = message::records(
        read,
        &Filter {
            project: project.clone(),
            ..Filter::default()
        },
        &sessions.listing.items,
    )?;
    let entries = read.entries().list(&crate::EntryFilter {
        status: Some(crate::EntryStatus::Active),
        project: project.clone(),
        ..Default::default()
    })?;
    let index = index::Index::load(
        read,
        generation,
        project,
        &sessions.listing.items,
        &records,
        &entries.listing.items,
    )?;
    run(&index)
}
