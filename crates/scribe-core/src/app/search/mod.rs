//! The `search` app: one ranked search over the entries, the sessions and
//! the stored messages (`scribe search`; 2_design.md §10).
//!
//! It reads only.

pub mod paraphrase;
mod query;
pub(crate) mod rule;
#[cfg(test)]
mod tests;

use crate::composition::Context;
use crate::runtime::error::CommandError;
use crate::runtime::error::ReadError;
use crate::runtime::{Ctx, PortError};

pub use query::Searched;
pub(crate) use rule::{Corpus, SearchQuery, search};

/// A `search` command: the query, scoped to the sessions of `group` when
/// given (an id, prefix or slug).
pub struct Command<'i> {
    /// The query.
    pub query: &'i SearchQuery,
    /// The group to scope it to.
    pub group: Option<&'i str>,
}

/// What a `search` command returns.
pub enum Outcome {
    /// What the search found.
    Searched(Box<Searched>),
}

impl crate::runtime::audit::Audited for Outcome {
    fn lines(&self) -> Vec<crate::runtime::audit::Line> {
        Vec::new()
    }
}

/// Why a `search` command did not run.
pub type Error<E> = ReadError<E>;

/// Dispatch the command through the kit with its declared audit policy.
///
/// # Errors
///
/// [`ReadError::Usage`] for a query with no terms or an unknown group, or a
/// store error.
pub fn exec(ctx: &Context, command: Command<'_>) -> Result<Outcome, CommandError> {
    crate::composition::execute(ctx, None, |_| Ok(run(&ctx.core(), command)?))
}

/// Run `command` against `ctx`: dispatch only.
pub(crate) fn run<E: PortError>(
    ctx: &Ctx<'_, E>,
    command: Command<'_>,
) -> Result<Outcome, Error<E>> {
    let Command { query, group } = command;
    Ok(Outcome::Searched(Box::new(query::run(ctx, query, group)?)))
}
