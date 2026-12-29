use clap::Args;
use scribe_core::app::entry::{Command, exec};
use scribe_core::composition::Context;

use super::output;
use crate::command::instruction::InstructionArgs;
use crate::error::CliError;
use crate::output::Output;

pub(super) const RETIRE_EXAMPLES: &str = "\
The user's entry retires only on their instruction: --session and --instruction.
Before the first try, name each id in your reply and wait for the user. Their own
words must then ask you to retire it; a bare yes is not enough. The check wants the
id in their turn or in the reply it answers, and refuses if either holds a negation
or exception (not, only, but and the like).

Examples:
  scribe entry retire <id> --author opus --reason 'No longer applies'
  scribe entry retire <id> --author opus --reason 'The user asked' --session <id> \
    --instruction '<their words>'";

#[derive(Debug, Args)]
pub(crate) struct RetireArgs {
    /// Entry id or unique prefix
    id: String,
    /// Agent name
    #[arg(long)]
    author: scribe_core::AuthorName,
    /// Why the note no longer applies
    #[arg(long)]
    reason: String,
    #[command(flatten)]
    instruction: InstructionArgs,
}

pub(super) fn run(args: RetireArgs, ctx: &Context) -> Result<Output, CliError> {
    let RetireArgs {
        id,
        author,
        reason,
        instruction,
    } = args;
    let command = Command::Retire {
        id,
        reason,
        author,
        instruction: instruction.case(ctx),
    };
    Ok(output::output(exec(ctx, command)?, false, None, ctx))
}
