use clap::Args;
use scribe_core::app::tag::{Command, exec};
use scribe_core::composition::Context;

use super::outcome::output;
use crate::error::CliError;
use crate::output::Output;

pub(super) const LIST_EXAMPLES: &str = "\
Examples:
  scribe entry tag list
  scribe entry tag list --json";

/// Arguments to `tag list` (none yet).
#[derive(Debug, Args)]
pub(crate) struct ListArgs {}

pub(super) fn run(ListArgs {}: ListArgs, ctx: &Context) -> Result<Output, CliError> {
    Ok(output(exec(ctx, Command::List)?))
}
