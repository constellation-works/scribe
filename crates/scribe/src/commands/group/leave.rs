use clap::Args;
use scribe_core::apps::group::{Command, exec};
use scribe_core::composition::Context;

use super::outcome::output;
use crate::error::CliError;
use crate::output::Output;

pub(super) const LEAVE_EXAMPLES: &str = "Example: scribe group leave";

/// Arguments to `group leave`: none.
#[derive(Debug, Args)]
pub(crate) struct LeaveArgs {}

pub(super) fn run(LeaveArgs {}: LeaveArgs, ctx: &Context) -> Result<Output, CliError> {
    let (provider, session) = ctx.caller_identity();
    let command = Command::Leave { session, provider };
    Ok(output(exec(ctx, command)?))
}
