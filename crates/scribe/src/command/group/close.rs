use clap::Args;
use scribe_core::app::group::{CloseRecord, Command, GroupCloseInput, exec};
use scribe_core::composition::Context;
use scribe_core::group::FormationHandoff;

use super::outcome::output;
use crate::command::{StdinError, read_stdin_bounded};
use crate::error::CliError;
use crate::output::Output;

pub(super) const CLOSE_EXAMPLES: &str = "\
Draft with `scribe group evidence <id> --json`, then use --summary and --if-evidence.

Examples:
  scribe group close <id> --summary 'Review complete'
  scribe group close g-12 --formation-handoff g-12@7";

/// Arguments to `group close`.
#[derive(Debug, Args)]
pub(crate) struct CloseArgs {
    /// Group id, unique prefix, or project group slug
    id: String,
    /// User words naming the whole group id (for non-member close)
    #[arg(long)]
    quote: Option<String>,
    /// Summary text, or - to read stdin
    #[arg(long, conflicts_with = "no_summary")]
    summary: Option<String>,
    /// Close without a summary
    #[arg(long)]
    no_summary: bool,
    /// Refuse if the evidence has changed
    #[arg(long)]
    if_evidence: Option<String>,
    /// Linked Formation group's handoff (<group>@<revision>), not a summary
    #[arg(
        long,
        value_name = "REF",
        conflicts_with_all = ["summary", "no_summary", "if_evidence"]
    )]
    formation_handoff: Option<FormationHandoff>,
}

impl CloseArgs {
    /// Whether none of `--summary`, `--no-summary` and `--formation-handoff`
    /// was given.
    pub(super) fn lacks_summary(&self) -> bool {
        self.summary.is_none() && !self.no_summary && self.formation_handoff.is_none()
    }

    /// Whether `--quote` was supplied.
    pub(super) fn has_quote(&self) -> bool {
        self.quote.is_some()
    }
}

pub(super) fn run(args: CloseArgs, ctx: &Context) -> Result<Output, CliError> {
    let (provider, session) = ctx.caller_identity();
    let record = match args.formation_handoff {
        Some(handoff) => CloseRecord::Handoff(handoff),
        None => CloseRecord::Summary {
            text: args.summary.map(summary_text).transpose()?,
            if_evidence: args.if_evidence,
        },
    };
    let command = Command::Close(GroupCloseInput {
        session,
        id: args.id,
        quote: args.quote,
        provider,
        record,
    });
    Ok(output(exec(ctx, command)?))
}

/// The summary as given, or read from stdin for `-`.
fn summary_text(given: String) -> Result<String, CliError> {
    if given != "-" {
        return Ok(given);
    }
    let raw = read_stdin_bounded(65536).map_err(|error| match error {
        StdinError::Overrun => CliError::Usage("group close summary exceeds 64 KiB".into()),
        StdinError::Read(source) => CliError::Read {
            what: "stdin".into(),
            source,
        },
    })?;
    String::from_utf8(raw).map_err(|_| CliError::Usage("group close summary must be UTF-8".into()))
}
