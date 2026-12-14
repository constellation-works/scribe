//! Bounded task input and dry catalog inventory.

use clap::{Args, Subcommand};
use scribe_core::Project;
use scribe_core::app::context::{self, Command};
use scribe_core::composition::Context;

use super::{StdinError, read_stdin_bounded};
use crate::error::CliError;
use crate::output::Output;

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub(crate) struct ContextArgs {
    #[command(subcommand)]
    action: Option<Action>,
    /// Prefer this project for ambiguous matches without restricting results
    #[arg(long)]
    about: Option<Project>,
    /// Restrict results to this project
    #[arg(long)]
    project: Option<Project>,
    /// Open one hop from a returned subject ID
    #[arg(long, conflicts_with_all=["stdin","terms","about"])]
    expand: Option<String>,
    /// Restrict expansion to one exact slot
    #[arg(long, requires = "expand")]
    slot: Option<String>,
    /// Continue the same directory and scope
    #[arg(long, requires = "expand")]
    cursor: Option<String>,
    /// Read the task from standard input (up to 64 KiB)
    #[arg(long, conflicts_with = "terms")]
    stdin: bool,
    /// Task words when not reading standard input
    terms: Option<String>,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Estimate self-contained turns by kind without writing records
    #[command(after_help = "Examples:\n  scribe context inventory --json")]
    Inventory,
    /// Rebuild derived anchors from eligible retained records
    #[command(after_help = "Examples:\n  scribe context rebuild --layer anchors --json")]
    Rebuild {
        /// Catalog layer to replace
        #[arg(long,value_parser=["anchors"])]
        layer: String,
        /// Read only this declared JSON manifest, overriding catalog.manifest
        #[arg(long)]
        manifest: Option<std::path::PathBuf>,
    },
}

pub(super) fn run(args: ContextArgs, ctx: &Context) -> Result<Output, CliError> {
    let command = if let Some(action) = args.action {
        match action {
            Action::Inventory => Command::Inventory,
            Action::Rebuild { manifest, .. } => Command::Rebuild(manifest),
        }
    } else if let Some(id) = args.expand {
        Command::Expand(context::Expansion {
            id,
            slot: args.slot,
            cursor: args.cursor,
            project: args.project,
        })
    } else {
        let terms = if args.stdin {
            let raw = read_stdin_bounded(65536).map_err(|error| match error {
                StdinError::Overrun => CliError::Usage("context input exceeds 64 KiB".into()),
                StdinError::Read(source) => CliError::Read {
                    what: "stdin".into(),
                    source,
                },
            })?;
            String::from_utf8(raw)
                .map_err(|_| CliError::Usage("context input must be UTF-8".into()))?
        } else {
            args.terms
                .ok_or_else(|| CliError::Usage("give task words or use --stdin".into()))?
        };
        Command::Discover(terms, args.about, args.project)
    };
    Ok(Output::Context(Box::new(context::exec(ctx, command)?)))
}
