//! Install the binary-embedded generic skill and selected provider hooks.

use clap::Args;
use scribe_core::app::init::{Command, InitReport, Outcome, exec};
use scribe_core::composition::Context;
use std::path::PathBuf;

use crate::error::CliError;

macro_rules! skill_files {
    ($($path:literal),+ $(,)?) => {
        &[$(($path, include_str!(concat!("../../../../skills/scribe/", $path)))),+]
    };
}

pub(super) const EXAMPLES: &str = "\
Summaries send the text of recorded chats to the provider and count toward
your plan, so init says what is sent and asks once, at a terminal. With --json
or without a terminal it asks nothing, and only --summaries turns them on.

Examples:
  scribe init --provider claude-code --target .
  scribe init --provider claude-code --target . --summaries";

const SKILL: &str = include_str!("../../../../skills/scribe/SKILL.md");

const SKILL_FILES: &[(&str, &str)] = skill_files![
    "evals/cases.md",
    "references/action-tags.md",
    "references/capture-controls.md",
    "references/catchers.md",
    "references/decisions.md",
    "references/handoffs.md",
    "references/lookups.md",
    "references/memory.md",
    "references/project-init.md",
    "references/session-groups.md",
    "references/session-refresh.md",
    "references/settlement.md",
    "references/store-maintenance.md",
];

#[derive(Debug, Args)]
pub(crate) struct InitArgs {
    /// Existing project directory to initialize; unrelated configuration is preserved
    #[arg(long, value_name = "DIR")]
    pub(super) target: PathBuf,
    /// Turn summaries on without being asked: the user has read what is sent and agreed
    #[arg(long)]
    pub(super) summaries: bool,
}

/// Init's own work: install the skill and the provider's hooks in the
/// target and record the project. What init does about summaries follows
/// it, in `summaries::after_init`.
pub(super) fn run(args: &InitArgs, ctx: &Context) -> Result<InitReport, CliError> {
    let command = Command::Init {
        target: &args.target,
        provider: ctx.provider(),
        skill: SKILL,
        skill_files: SKILL_FILES,
    };
    let Outcome::Initialized(report) = exec(ctx, command)?;
    Ok(*report)
}
