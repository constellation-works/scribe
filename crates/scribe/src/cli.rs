//! The root of the command tree: the program, its global flags and the
//! parse entry point. Each noun's subcommands, flags and help live beside its
//! handlers in `command/` (STD-01 R25: declared once). `--help` is rendered
//! from these doc comments, so they are user-facing text: placeholders like
//! `<id>`, never real ids or tracker numbers (STD-01 R23). The root page
//! lists those nouns under headings (`help`).

use clap::error::ErrorKind;
use clap::{ArgMatches, Args, CommandFactory, FromArgMatches, Parser};
use cw_cli::Format;
use std::path::PathBuf;

use crate::command::Command;

/// Help heading for the flags every command accepts.
const GLOBAL: &str = "Global options";

const ROOT_EXAMPLES: &str = "\
Examples:
  scribe entry list --tag preferences --status active
  scribe entry show <id> --json
  scribe session list --project scribe
  scribe proposal list
  scribe consistency scan --json
  scribe tag list
  scribe search \"merge policy\" --kind session --since 2026-11-01
  scribe entry list | cut -f1,6

Orbit jobs run the activities for session distillation, profile refresh and group summaries.

Exit status: 0 on success, 1 when a command fails, 2 on a usage error.";

/// Read the user's recorded preferences, and the records of the sessions they cataloged.
#[derive(Debug, Parser)]
#[command(
    name = "scribe",
    version,
    arg_required_else_help = true,
    propagate_version = true,
    after_help = ROOT_EXAMPLES
)]
pub(crate) struct Cli {
    #[command(flatten)]
    pub(crate) global: GlobalArgs,

    #[command(subcommand)]
    pub(crate) command: Command,
}

impl Cli {
    /// Parse a command line, including the checks clap cannot express.
    ///
    /// `help_width` is the width the root help wraps to, decided by the output
    /// layer from the captured environment (`output::help_width`).
    ///
    /// `conflicts_with` does not see a global flag given at a different
    /// subcommand level (`--json entry list --format table`), so the
    /// `--json`/`--format` conflict is checked here and reported as the same
    /// usage error (exit 2) clap would have produced.
    #[cfg(test)]
    pub(crate) fn parse_args(
        args: &[std::ffi::OsString],
        help_width: Option<usize>,
    ) -> Result<Parsed, clap::Error> {
        let cmd = Self::root_command(help_width);
        let matches = cmd.try_get_matches_from(args)?;
        Self::from_matches(&matches)
    }

    /// Convert parsed matches, including the checks clap cannot express.
    /// `main` parses once with [`Cli::root_command`] so it can handle
    /// `completions` before resolving any context; this shares that
    /// conversion with `parse_args`.
    pub(crate) fn from_matches(matches: &ArgMatches) -> Result<Parsed, clap::Error> {
        if matches.subcommand_name() == Some("completions") {
            let global = GlobalArgs::from_arg_matches(matches)?;
            global.validate()?;
            return Ok(Parsed::Completions(global));
        }
        let cli = Self::from_arg_matches(matches)?;
        cli.global.validate()?;
        if let Command::Group(group) = &cli.command
            && group.lacks_close_summary()
        {
            let message = if group.has_close_quote() {
                "group close requires --summary or --no-summary; draft with \
                 `scribe group evidence <id> --quote '<span>' --json` and --summary, or run \
                 `orbit run job scribe-group-close --input group=<id> \
                 --input session=<session-id> --input provider=<claude-code|codex> \
                 --input quote='<span>'`"
            } else {
                "group close requires --summary or --no-summary; draft with \
                 `scribe group evidence <id> --json` and --summary, or run \
                 `orbit run job scribe-group-close --input group=<id> \
                 --input session=<session-id> --input provider=<claude-code|codex>` \
                 (add `--input quote='<span>'` when closing from a session with no seat)"
            };
            return Err(Self::command().error(ErrorKind::MissingRequiredArgument, message));
        }
        if matches!(cli.command, Command::Init(_)) && cli.global.provider.is_none() {
            return Err(Self::command().error(
                ErrorKind::MissingRequiredArgument,
                "scribe init requires --provider codex or --provider claude-code",
            ));
        }
        Ok(Parsed::Command(Box::new(cli)))
    }

    /// The root command scribe parses with: its own command tree with the
    /// grouped root help, plus the shared `completions <shell>` command from
    /// `cw-cli`. The same command is passed to
    /// `cw_cli::completion::handle` after parsing.
    ///
    /// The shared command is mounted before installing the grouped help so
    /// the Setup group lists its summary; the shipped command still carries
    /// both the grouped template and the mounted subcommand.
    pub(crate) fn root_command(help_width: Option<usize>) -> clap::Command {
        let completions = cw_cli::completion::command().mut_arg("shell", |arg| {
            arg.help("The shell to generate completions for")
        });
        let cmd = Self::command().subcommand(completions);
        crate::help::install_root_help(cmd, help_width)
    }
}

/// What a parsed command line resolved to: either a command in [`Command`]
/// or the mounted `completions` subcommand.
#[derive(Debug)]
pub(crate) enum Parsed {
    /// A normal command with its parsed global and subcommand arguments.
    Command(Box<Cli>),
    /// The `completions <shell>` subcommand with its parsed global flags.
    Completions(GlobalArgs),
}

/// Flags accepted before or after any subcommand (STD-01 R4).
#[derive(Debug, Args)]
pub(crate) struct GlobalArgs {
    /// Transcript provider for hooks, discovery and catalog; antigravity is transcript-only
    /// [default: claude-code; allowed: claude-code, codex, antigravity]
    #[arg(long, global = true, value_name = "PROVIDER", help_heading = GLOBAL)]
    pub(crate) provider: Option<scribe_core::Provider>,
    /// Data directory [default: $SCRIBE_ROOT, else ~/.scribe]
    #[arg(long, global = true, value_name = "DIR", help_heading = GLOBAL)]
    pub(crate) root: Option<PathBuf>,

    /// Output format; auto is a table on a terminal, tab-separated lines otherwise, and json is one
    /// JSON document [default: $SCRIBE_FORMAT, else auto]
    #[arg(long, global = true, value_enum, value_name = "FORMAT", help_heading = GLOBAL)]
    pub(crate) format: Option<Format>,

    /// Shorthand for --format json
    #[arg(long, global = true, help_heading = GLOBAL)]
    pub(crate) json: bool,
}

impl GlobalArgs {
    /// Enforce global-flag invariants clap cannot express across subcommand
    /// boundaries (`--json entry list --format table`).
    pub(crate) fn validate(&self) -> Result<(), clap::Error> {
        if self.json && self.format.is_some_and(|format| format != Format::Json) {
            return Err(Cli::command().error(
                ErrorKind::ArgumentConflict,
                "--json cannot be used with a --format other than json",
            ));
        }
        Ok(())
    }

    /// The output format the flags ask for, or `None` to defer to the
    /// environment and then `auto`.
    pub(crate) fn requested_format(&self) -> Option<Format> {
        if self.json {
            Some(Format::Json)
        } else {
            self.format
        }
    }
}
