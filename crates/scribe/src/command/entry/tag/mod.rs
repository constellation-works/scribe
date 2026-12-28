//! Configured and store tags: listing and audited direct writes.

mod add;
mod list;
mod outcome;
mod show;
mod update;

use clap::Subcommand;
use scribe_core::composition::Context;

use crate::error::CliError;
use crate::output::Output;
use add::AddArgs;
use list::ListArgs;
use show::ShowArgs;
use update::UpdateArgs;

pub(in crate::command) const TAG_EXAMPLES: &str = "\
Examples:
  scribe entry tag list
  scribe entry tag list --json | jq -r '.tags[].name'
  scribe entry tag show preferences";

/// Verbs on `entry tag`.
#[derive(Debug, Subcommand)]
pub(crate) enum TagCommand {
    /// Create an agent-owned tag in the store
    #[command(display_order = 3, after_help = add::ADD_EXAMPLES)]
    Add(AddArgs),
    /// Update an agent-owned store tag
    ///
    /// Updates a store tag; configured tags remain in config.toml.
    #[command(display_order = 4, after_help = update::UPDATE_EXAMPLES)]
    Update(UpdateArgs),
    /// List config and store tags, their aliases, sources and entry counts
    #[command(display_order = 1, after_help = list::LIST_EXAMPLES)]
    List(ListArgs),
    /// Show one tag's settings and capture rules, with each field's origin
    #[command(display_order = 2, after_help = show::SHOW_EXAMPLES)]
    Show(ShowArgs),
}

/// Run one `entry tag` verb.
pub(in crate::command) fn run(command: TagCommand, ctx: &Context) -> Result<Output, CliError> {
    match command {
        TagCommand::Add(args) => add::run(args, ctx),
        TagCommand::Update(args) => update::run(args, ctx),
        TagCommand::List(args) => list::run(args, ctx),
        TagCommand::Show(args) => show::run(args, ctx),
    }
}
