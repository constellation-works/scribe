//! `scribe summary run`: one worker (docs/design/worker/2_design.md §2, §3). It
//! summarises the Claude Code chats that are due, with Scribe's own sign-in
//! and without Orbit, and ends.
//!
//! `scribe summary refresh` is here too: the hidden step `scribe update` runs
//! with the binary it has just installed, for the timer's job.

use clap::Args;
use scribe_core::app::work;
use scribe_core::composition::Context;

use crate::error::CliError;
use crate::output::{Output, Record, TimerRefresh, warn};

pub(super) const EXAMPLES: &str = "\
Does nothing unless summaries are on (`scribe summary on`). Each summary
sends one window of a recorded chat to Anthropic with Scribe's own sign-in
(<root>/sign-in/claude-code), from a sandbox that hides the home folder, the
store and the transcripts. One worker starts at most 10 windows, none after
12 minutes, and stops at 30; at most 200 calls are made in a day, or as many
as `[summaries] daily_limit` in config.toml says. Only one worker runs at a
time: a second one ends at once. It prints what it did and exits 0; when it
ended before the work ran out, `code` says why. Only Claude Code chats are
summarised yet.

Examples:
  scribe summary run
  scribe summary run --json | jq '.code'";

pub(super) const REFRESH_EXAMPLES: &str = "\
Examples:
  scribe summary refresh
  scribe summary refresh --json | jq '.timer'";

/// Arguments to `work`.
#[derive(Debug, Args)]
pub(crate) struct WorkArgs {}

/// Run one worker and report what it did. What ends a worker early is in
/// the report; a worker stopped at its deadline, or because summaries were
/// turned off during a call, says why on stderr and ends by the stop signal.
pub(super) fn run(_args: &WorkArgs, ctx: &Context) -> Result<Output, CliError> {
    let report = work::run(ctx, &warn)?;
    Ok(Output::Show {
        record: Record::Worked(Box::new(report)),
    })
}

/// Write the timer's job again where it differs, and report what became of
/// it. Like `init`, it does not fail for what it finds about the timer: the
/// report says it with a code, which `scribe update` passes on.
pub(super) fn refresh(ctx: &Context) -> Result<Output, CliError> {
    let timer = match work::exec(ctx, work::Command::Refresh)? {
        work::Outcome::Refreshed(timer) => timer,
        work::Outcome::Checked(_)
        | work::Outcome::Switched(_)
        | work::Outcome::Chosen(_)
        | work::Outcome::Asked => None,
    };
    Ok(Output::TimerRefresh(Box::new(TimerRefresh::new(timer))))
}
