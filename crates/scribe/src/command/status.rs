//! `scribe status`: whether session summaries still work. Read-only: no
//! lock, no audit line, no write (STD-01 R31). With `--check` it also makes
//! one small confined provider run, which writes nothing either
//! (docs/design/worker/2_design.md §7).

use clap::Args;
use scribe_core::app::session::{Command, Outcome, exec};
use scribe_core::app::work;
use scribe_core::composition::Context;

use crate::error::CliError;
use crate::output::{Output, Record, StatusPayload};

pub(super) const EXAMPLES: &str = "\
--check sends one invented sentence to Anthropic with Scribe's own sign-in
(<root>/sign-in/claude-code), from a sandbox that hides the home folder, the
store and the transcripts. It counts toward the plan the sign-in belongs to.

Examples:
  scribe status
  scribe status --json | jq '.problem'
  scribe status --check";

/// Arguments to `status`.
#[derive(Debug, Args)]
pub(crate) struct StatusArgs {
    /// Also make one small confined run with Scribe's own sign-in
    #[arg(long)]
    check: bool,
}

/// Run `status`.
pub(super) fn run(args: &StatusArgs, ctx: &Context) -> Result<Output, CliError> {
    let Outcome::Health(health) = exec(ctx, Command::Health)? else {
        unreachable!("the health read returns its own outcome")
    };
    let check = if args.check {
        let work::Outcome::Checked(check) = work::exec(ctx, work::Command::Check)?;
        Some(*check)
    } else {
        None
    };
    Ok(Output::Show {
        record: Record::Status(Box::new(StatusPayload::new(&health, check))),
    })
}
