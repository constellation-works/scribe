//! Install a published release over the running executable and converge the
//! projects `scribe init` scaffolded.

use clap::Args;
use scribe_core::app::update::{Command, Outcome, Version, exec};
use scribe_core::composition::Context;
use std::path::PathBuf;

use crate::error::CliError;
use crate::output::Output;

pub(super) const EXAMPLES: &str = "\
Examples:
  scribe update --check
  scribe update
  scribe update --version 0.3.0 --target /absolute/path/to/project";

#[derive(Debug, Args)]
pub(crate) struct UpdateArgs {
    /// Install this exact release (for example 0.3.0) instead of the newest published one
    #[arg(long, value_name = "VERSION", value_parser = version_parser)]
    version: Option<Version>,

    /// Report the available release and the projects found without downloading, installing or
    /// converging anything
    #[arg(long)]
    check: bool,

    /// Project directory whose recorded scribe init receipts are converged [default: the working
    /// directory]
    #[arg(long, value_name = "DIR")]
    target: Option<PathBuf>,
}

pub(super) fn run(args: UpdateArgs, ctx: &Context) -> Result<Output, CliError> {
    let command = Command::Update {
        version: args.version,
        check: args.check,
        target: args.target.as_deref(),
    };
    Ok(output(exec(ctx, command)?))
}

/// `update`'s outcome as its output.
fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Updated(report) => Output::Update(*report),
    }
}

/// `MAJOR.MINOR.PATCH`, with or without a leading `v`.
fn version_parser(text: &str) -> Result<Version, String> {
    text.parse()
}
