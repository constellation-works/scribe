use clap::Args;
use scribe_core::app::proposal::{Command, exec};
use scribe_core::composition::Context;

use super::output;
use crate::command::instruction::InstructionArgs;
use crate::error::CliError;
use crate::output::Output;
use crate::output::{ProposalPayload, Record};

#[derive(Debug, Args)]
pub(crate) struct SupersedeArgs {
    /// Older entry id or unique prefix
    id: String,
    /// Active replacement entry id or unique prefix
    #[arg(long)]
    by: String,
    /// Agent name
    #[arg(long)]
    author: scribe_core::AuthorName,
    /// Why the entry is superseded
    #[arg(long)]
    reason: String,
    #[command(flatten)]
    instruction: InstructionArgs,
}

pub(super) fn run(args: SupersedeArgs, ctx: &Context) -> Result<Output, CliError> {
    let command = Command::Supersede {
        id: args.id,
        by: args.by,
        reason: args.reason,
        author: args.author,
        instruction: args.instruction.case(ctx),
    };
    match exec(ctx, command)? {
        scribe_core::app::proposal::Outcome::EntryWritten(written) => Ok(output::written(*written)),
        scribe_core::app::proposal::Outcome::Written(proposal, changed) => Ok(Output::written(
            Record::Proposal(Box::new(ProposalPayload::from(&*proposal))),
            changed,
        )),
        scribe_core::app::proposal::Outcome::Listed { .. }
        | scribe_core::app::proposal::Outcome::Shown(_) => {
            unreachable!("supersede returns a write")
        }
    }
}
