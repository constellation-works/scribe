//! `scribe`: the user's recorded preferences, and the records of
//! the sessions they cataloged.
//!
//! `main` is wiring only: composition reads selected host, configuration and
//! log values individually and captures the full process environment once;
//! parsing probes help width from that snapshot; after parsing, the console
//! probe, requested format and same snapshot determine the output mode. It resolves the context,
//! runs
//! the command through its app, renders, and settles the audit outcome. See ARCHITECTURE.md
//! for the layers and docs/design/0-scribe/ for the design.

// Nothing in this crate uses `print!`: the output module writes to locked
// handles so a closed pipe is an error value, not a panic (STD-01 R13).
#![deny(clippy::print_stderr, clippy::print_stdout)]
// Unit tests use unwrap/expect for fixture setup; production call sites remain linted.
#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used))]

mod cli;
mod command;
mod error;
mod help;
mod output;

use std::process::ExitCode;

fn main() -> ExitCode {
    scribe_core::after_output(run)
}

fn run() -> ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    // Selected values are read individually; composition also captures one full
    // environment snapshot for help width and the post-parse console decision.
    let env = scribe_core::composition::Env::from_process();
    // Clap needs the captured terminal width before it can parse --help.
    // Parse once with `Cli::root_command` and `Cli::from_matches` so
    // `completions` shares global-flag validation yet runs before any context
    // or store resolution: it needs no scribe root, store, provider or
    // network, writes nothing, and is not audited.
    let help_width = output::help_width(&env.terminal);
    let root = cli::Cli::root_command(help_width);
    let root_for_handle = root.clone();
    let matches = match root.try_get_matches_from(&args) {
        Ok(matches) => matches,
        Err(err) => return output::finish_parse_error(&err, &args, &env.terminal),
    };
    let cli = match cli::Cli::from_matches(&matches) {
        Ok(cli::Parsed::Completions(global)) => {
            return output::try_handle_completions(
                &matches,
                &root_for_handle,
                &env.terminal,
                global.requested_format(),
            )
            .unwrap_or(ExitCode::FAILURE);
        }
        Ok(cli::Parsed::Command(cli)) => *cli,
        Err(err) => return output::finish_parse_error(&err, &args, &env.terminal),
    };
    // The normal console decision combines the console probe, parsed request
    // and the same snapshot.
    let console = output::Console::detect(&env.terminal, cli.global.requested_format());
    output::init_logging(env.log.as_deref());
    let explicit_provider = cli.global.provider;
    let outcome = scribe_core::composition::Context::resolve(cli.global.root.as_deref(), &env)
        .map_err(error::CliError::from)
        .and_then(|ctx| {
            let ctx = ctx
                .with_provider(explicit_provider.unwrap_or_default())
                .with_caller_provider(explicit_provider);
            let output = command::run(cli.command, &ctx)?;
            let shorts = if console.shortens_ids() {
                command::short_ids(&output, &ctx)
            } else {
                scribe_core::ShortIds::default()
            };
            Ok((output, shorts, time::OffsetDateTime::now_utc()))
        });
    output::finish(&console, outcome)
}

#[cfg(test)]
mod tests;
