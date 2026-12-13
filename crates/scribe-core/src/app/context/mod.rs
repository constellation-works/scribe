//! Layer-one discovery and dry inventory of authorized retained history.

mod inventory;
mod rank;

use serde::Serialize;

use crate::app::message::{self, Filter};
use crate::composition::Context;
use crate::runtime::{Ctx, PortError};
use crate::{CommandError, Project, SessionFilter};

pub use inventory::{Counts, Inventory};
pub use rank::{Discovery, Dossier};

/// A model-free read request.
pub enum Command {
    /// Analyze retained turns without extracting or saving assertions.
    Inventory,
    /// Task words, disambiguating project and restrictive project.
    Discover(String, Option<Project>, Option<Project>),
}

/// Structured evidence or aggregate counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Outcome {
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

/// Execute without audit, model or writes.
///
/// # Errors
/// Store errors and invalid discovery input.
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError> {
    crate::composition::execute(ctx, None, |_| run(&ctx.core(), command))
}

pub(crate) fn run<E: PortError>(ctx: &Ctx<'_, E>, command: Command) -> Result<Outcome, Error> {
    let read = ctx.store.read();
    let stamp = read.messages().catalog_stamp()?;
    let outcome = match command {
        Command::Inventory => {
            let records = message::records(read, &Filter::default(), &[])?;
            Outcome::Inventory(inventory::measure(&records, stamp.is_some()))
        }
        Command::Discover(terms, about, project) => {
            if stamp.is_none() {
                return Ok(Outcome::Discovery(Discovery::unavailable()));
            }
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
            Outcome::Discovery(rank::discover(
                read,
                &terms,
                about.as_ref(),
                project,
                &sessions.listing.items,
                &records,
            )?)
        }
    };
    if stamp != read.messages().catalog_stamp()? {
        return Err(crate::Error::MessageCursor.into());
    }
    Ok(outcome)
}
