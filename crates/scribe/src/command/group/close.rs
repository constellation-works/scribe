use clap::Args;
use scribe_core::app::group::{Command, GroupCloseInput, exec};
use scribe_core::composition::Context;

use super::outcome::output;
use crate::error::CliError;
use crate::output::Output;

pub(super) const CLOSE_EXAMPLES: &str = "\
Draft with `scribe group evidence <id> --json`, then use --summary and --if-evidence, or run \
`orbit run job scribe-group-close` (`provider` is `claude-code` or `codex`; add \
`--input quote='<span>'` when closing from a session with no seat).

Examples:
  scribe group close <id> --summary 'Review complete'
  orbit run job scribe-group-close --input group=<id> --input session=<session-id> \
--input provider=<claude-code|codex>
  orbit run job scribe-group-close --input group=<id> --input session=<session-id> \
--input provider=<claude-code|codex> --input quote='<span>'";

/// Arguments to `group close`.
#[derive(Debug, Args)]
pub(crate) struct CloseArgs {
    /// Group id, unique prefix, or project group slug
    id: String,
    /// Words the user typed in this session that contain the whole group id (g-1
    /// does not match g-12); closes the group for a session that holds no seat in it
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
}

impl CloseArgs {
    /// Whether neither `--summary` nor `--no-summary` was given.
    pub(super) fn lacks_summary(&self) -> bool {
        self.summary.is_none() && !self.no_summary
    }

    /// Whether `--quote` was supplied.
    pub(super) fn has_quote(&self) -> bool {
        self.quote.is_some()
    }
}

pub(super) fn run(args: CloseArgs, ctx: &Context) -> Result<Output, CliError> {
    let (provider, session) = ctx.caller_identity();
    let command = Command::Close(GroupCloseInput {
        session,
        id: args.id,
        quote: args.quote,
        provider,
        summary: match args.summary {
            Some(other_text) if other_text == "-" => {
                use std::io::Read;
                let mut text = String::new();
                std::io::stdin()
                    .read_to_string(&mut text)
                    .map_err(|source| CliError::Read {
                        what: "stdin".into(),
                        source,
                    })?;
                Some(text)
            }
            other => other,
        },
        if_evidence: args.if_evidence,
    });
    Ok(output(exec(ctx, command)?))
}
