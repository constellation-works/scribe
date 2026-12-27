use clap::Args;
use scribe_core::app::proposal::{self, Command, exec};
use scribe_core::composition::Context;

use super::outcome::output;
use crate::command::instruction::InstructionArgs;
use crate::error::CliError;
use crate::output::Output;

pub(super) const SETTLE_EXAMPLES: &str = "\
A claim settles only on the user's instruction: --session and --instruction.
Before the first try, name each id in your reply, with approve or reject on its line,
and wait for the user. Their own words must then ask for that act. A bare yes backs
only an approval, and only when that reply has approve or accept on the id's line.
The check wants the id in their turn or in the reply it answers, and refuses if
either holds a negation or exception (not, only, but and the like).

Examples:
  scribe proposal settle <id> --approve --author opus
  scribe proposal settle <id> --reject --author opus --session <id> \
    --instruction '<their words>'";

/// Arguments to `proposal settle`.
#[derive(Debug, Args)]
pub(crate) struct SettleArgs {
    /// Proposal id or unique prefix
    id: String,
    /// Agent name
    #[arg(long)]
    author: scribe_core::AuthorName,
    /// Apply the proposal
    #[arg(long, required_unless_present = "reject", conflicts_with = "reject")]
    approve: bool,
    /// Close without applying
    #[arg(long, required_unless_present = "approve")]
    reject: bool,
    /// Replacement explanation for the settlement
    #[arg(long)]
    reason: Option<String>,
    #[command(flatten)]
    instruction: InstructionArgs,
}

pub(super) fn run(args: SettleArgs, ctx: &Context) -> Result<Output, CliError> {
    let input = proposal::ProposalSettleInput {
        id: &args.id,
        approve: args.approve,
        reason: args.reason.as_deref(),
        author: args.author,
        instruction: args.instruction.case(ctx),
    };
    Ok(output(exec(ctx, Command::Settle(input))?, None, ctx))
}
