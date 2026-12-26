use clap::Args;
use scribe_core::app::memory::{ApplyRefreshRequest, Caller, Command, exec, masked_parse_error};
use scribe_core::composition::Context;

use super::outcome::output;
use crate::command::{StdinError, read_stdin_bounded};
use crate::error::CliError;
use crate::output::Output;

/// The most bytes `memory apply` reads from stdin.
const MAX_APPLY_INPUT: u64 = 1024 * 1024;

pub(super) const APPLY_EXAMPLES: &str = "\
Reads one JSON apply request on stdin ({basis, cursor_to, session_ids,
backlog, passed_stems, answer[, allow_retry]}), verifies the optimistic
basis and profile shape, preserves the Pinned body apart from trailing
newlines, carriage returns, spaces and tabs, checks links, redaction,
finance and sensitive words in generated sections, checks milestone bounds,
and commits atomically via the memory journal.

Examples:
  scribe memory apply --json < apply.json";

/// Arguments to `memory apply`: none (JSON request is read on stdin).
#[derive(Debug, Args)]
pub(crate) struct ApplyArgs {}

pub(super) fn run(ApplyArgs {}: ApplyArgs, ctx: &Context) -> Result<Output, CliError> {
    let raw = read_stdin_bounded(MAX_APPLY_INPUT).map_err(|err| match err {
        StdinError::Overrun => CliError::Usage(format!(
            "memory apply input exceeds {} MiB",
            MAX_APPLY_INPUT / 1024 / 1024
        )),
        StdinError::Read(source) => CliError::Read {
            what: String::from("stdin"),
            source,
        },
    })?;
    let request: ApplyRefreshRequest = serde_json::from_slice(&raw).map_err(|err| {
        CliError::Usage(format!(
            "memory apply expects JSON on stdin ({{basis, cursor_to, session_ids, backlog, passed_stems, answer}}): {}",
            masked_parse_error(ctx, &err)
        ))
    })?;
    let command = Command::Apply {
        request: Box::new(request),
        by: Caller::Hand,
    };
    Ok(output(exec(ctx, command)?, ctx))
}
