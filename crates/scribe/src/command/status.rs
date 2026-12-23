//! `scribe status`: whether session summaries still work. Read-only: no
//! lock, no audit line, no write (STD-01 R31).

use scribe_core::app::session::{Command, Outcome, exec};
use scribe_core::composition::Context;

use crate::error::CliError;
use crate::output::{Output, Record, StatusPayload};

pub(super) const EXAMPLES: &str = "\
Examples:
  scribe status
  scribe status --json | jq '.problem'";

/// Run `status`.
pub(super) fn run(ctx: &Context) -> Result<Output, CliError> {
    let Outcome::Health(health) = exec(ctx, Command::Health)? else {
        unreachable!("the health read returns its own outcome")
    };
    Ok(Output::Show {
        record: Record::Status(Box::new(StatusPayload::new(&health))),
    })
}
