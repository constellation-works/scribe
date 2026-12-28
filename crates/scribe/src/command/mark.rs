//! `scribe entry mark`: the `#scribe` markers scribe wrote no entry for
//! (docs/design/0-scribe/2_design.md §14.5). `list` shows each one handed to
//! the agent to record (`agent_handoff`), and each left from before
//! ORB-27911: pending (its session's next `Stop` hands it over) or given up
//! after every model call failed (`model_failed`). It reads only.

use clap::{Args, Subcommand};
use scribe_core::SessionId;
use scribe_core::app::mark::{Command, Outcome, exec};
use scribe_core::composition::Context;

use super::{ListNotice, list_output};
use crate::error::CliError;
use crate::output::{Output, Records};

pub(super) const EXAMPLES: &str = "\
Examples:
  scribe entry mark
  scribe entry mark --session <id> --json";

pub(super) const LIST_EXAMPLES: &str = "\
List markers handed to an agent or left pending or unresolved by an older
version. Each row gives IDs only. Look up the original line in the session
transcript and check scribe entry list for the agent's record.

Examples:
  scribe entry mark
  scribe entry mark --session <id> --json";

/// Verbs on the `mark` noun.
#[derive(Debug, Subcommand)]
pub(crate) enum MarkCommand {
    /// List #scribe markers with no entry from scribe, newest first
    #[command(after_help = LIST_EXAMPLES)]
    List(ListArgs),
}

/// Arguments to `entry mark`.
#[derive(Debug, Args)]
pub(crate) struct ListArgs {
    /// Only this session's markers (id or prefix) [default: every session]
    #[arg(long, value_name = "SESSION")]
    session: Option<SessionId>,
}

pub(super) fn run(command: MarkCommand, ctx: &Context) -> Result<Output, CliError> {
    let command = match command {
        MarkCommand::List(args) => Command::List {
            session: args.session,
            provider: ctx.provider(),
        },
    };
    Ok(match exec(ctx, command)? {
        Outcome::List { session, marks } => list(session, marks),
    })
}

/// Read-only: no lock, no audit, no write.
fn list(session: Option<SessionId>, marks: Vec<scribe_core::annotation::MarkRecord>) -> Output {
    let notice = ListNotice {
        noun: "#scribe markers with no entry from scribe",
        criteria: session.iter().map(|id| format!("--session {id}")).collect(),
        empty: "no #scribe markers without an entry from scribe",
    };
    let total = marks.len();
    list_output(Records::Marks(marks), total, &[], &notice)
}
