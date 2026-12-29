use clap::Args;
use scribe_core::app::group::{Command, GroupJoinInput, exec};
use scribe_core::composition::Context;
use scribe_core::{AuthorName, Label, Role};

use super::outcome::output;
use crate::error::CliError;
use crate::output::Output;

pub(super) const JOIN_EXAMPLES: &str = "Examples:
  scribe --provider codex group join g-12 --author aide
  scribe group join g-12 --author aide";

/// Arguments to `group join`.
#[derive(Debug, Args)]
pub(crate) struct JoinArgs {
    /// Full group id or project group slug
    id: String,
    /// Ignored: a group no longer has named seats
    #[arg(long = "as", value_name = "SEAT", value_parser = seat_name)]
    seat: Option<Label>,
    /// Your agent author name
    #[arg(long)]
    author: AuthorName,
    /// Ignored: a group no longer has roles
    #[arg(long, value_parser = role_name)]
    role: Option<Role>,
    /// Ignored: a join never removes another session
    #[arg(long)]
    replace: bool,
}

fn seat_name(value: &str) -> Result<Label, scribe_core::RecordError> {
    Label::try_from(value.to_owned())
}

fn role_name(value: &str) -> Result<Role, scribe_core::RecordError> {
    Role::try_from(value.to_owned())
}

pub(super) fn run(args: JoinArgs, ctx: &Context) -> Result<Output, CliError> {
    let (provider, session) = ctx.caller_identity();
    let command = Command::Join(GroupJoinInput {
        session,
        id: args.id,
        seat: args.seat,
        author: args.author,
        role: args.role,
        replace: args.replace,
        provider,
    });
    Ok(output(exec(ctx, command)?))
}
