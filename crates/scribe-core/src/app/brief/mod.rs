//! The `brief` app: the session-start brief (`scribe brief`, and the
//! session-start hook; 2_design.md §18).
//!
//! It reads only.

mod page;
pub(crate) mod rule;
mod subject;
#[cfg(test)]
mod tests;

use crate::composition::Context;
use crate::runtime::error::CommandError;
use crate::runtime::{Ctx, PortError};

pub use page::{BriefInput, BriefPage};
pub(crate) use page::{at_start, shorts_with_resolver};
pub(crate) use rule::{open_items, write_derived_block};

/// A `brief` command.
pub enum Command<'i> {
    /// `brief`: the page for the project and session count given.
    Brief(BriefInput<'i>),
}

/// What a `brief` command returns.
pub enum Outcome {
    /// The brief and what it was built from.
    Page(Box<BriefPage>),
}

impl crate::runtime::audit::Audited for Outcome {
    fn lines(&self) -> Vec<crate::runtime::audit::Line> {
        Vec::new()
    }
}

/// Why a `brief` command did not run: a store read error.
pub type Error = crate::Error;

/// Dispatch the command through the kit with its declared audit policy.
///
/// # Errors
///
/// A store read error.
pub fn exec(ctx: &Context, command: Command<'_>) -> Result<Outcome, CommandError> {
    crate::composition::execute(ctx, None, |_| Ok(run(&ctx.core(), command)?))
}

/// Run `command` against `ctx`: dispatch only.
pub(crate) fn run<E: PortError>(ctx: &Ctx<'_, E>, command: Command<'_>) -> Result<Outcome, Error> {
    match command {
        Command::Brief(input) => Ok(Outcome::Page(Box::new(page::run(ctx, &input)?))),
    }
}
