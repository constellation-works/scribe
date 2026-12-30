//! Terminal detection, sink selection, logging setup, parse-error handling,
//! stderr notices/errors and command completion.
//!
//! This is the only module that writes directly to stdout or stderr or probes
//! terminal state (STD-01 R12, R13, R17; STD-02 R15).

use cw_app::Env;
use cw_cli::{Format, Mode, Probe, Terminal};
use scribe_core::ShortIds;
use scribe_core::composition::{APP, LOG};
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::process::ExitCode;
use time::OffsetDateTime;

use super::printable::Printable;
use super::record::WarningPayload;
use super::usage::raw_args_request_json;
use crate::error::{CliError, format_chain};

pub(crate) use cw_cli::Sink;

/// What was read at the prompt that shows nothing. It may be a secret: it
/// has no `Debug` and no `Display`.
pub(crate) enum Hidden {
    /// One line, with its line end where the terminal gave one.
    Line(String),
    /// More than one line: nothing of it is kept.
    MoreThanOneLine,
}

/// How a command's output chooses its sink.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SinkStyle {
    /// Always compact JSON on stdout regardless of `--format` (hook, plugin).
    MachineCompactJson,
    /// Always pretty JSON on stdout regardless of `--format` (group evidence, pass step).
    MachinePrettyJson,
    /// User's requested mode; pretty JSON in JSON mode (standard commands).
    Pretty,
}

/// An output payload that can be rendered through a [`Console`] sink.
pub(crate) trait RenderOutput {
    /// Which sink style this output requires.
    fn sink_style(&self) -> SinkStyle;

    /// Write notices, warnings and the payload to `sink`.
    ///
    /// `now` is the invocation's time: a human view prints a time of its UTC
    /// day as `HH:MM` and any other as `MM-DD HH:MM` (STD-01 R38).
    fn emit<O: Write, E: Write>(
        &self,
        sink: &mut Sink<O, E>,
        shorts: &ShortIds,
        now: OffsetDateTime,
    ) -> cw_cli::Result<()>;

    /// Post-emission check when stdout stayed open (for example, a failed pass).
    fn after_emit(&self) -> Result<(), CliError> {
        Ok(())
    }
}

/// The one terminal decision of an invocation, and the sinks built from it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Console {
    /// How the user asked for the payload.
    terminal: Terminal,
    /// The decision for output a program reads, whatever the user asked:
    /// the same streams, always JSON.
    json: Terminal,
}

impl Console {
    /// Decide once, from the captured environment, the streams and the
    /// `--format` the command line asked for.
    pub(crate) fn detect(env: &Env, requested: Option<Format>) -> Self {
        let probe = Probe::detect();
        Self {
            terminal: Terminal::decide(env, APP, probe, requested),
            json: Terminal::decide(env, APP, probe, Some(Format::Json)),
        }
    }

    /// Whether the user gets one JSON document. It keeps provider ids, so
    /// only the other modes need session display names.
    pub(crate) fn is_json(&self) -> bool {
        self.terminal.mode() == Mode::Json
    }

    /// The sink for `style`. A document the user reads in JSON is indented, as
    /// it always was; a hook reply and a plugin reply stay
    /// compact, and the machine replies are JSON in every mode.
    fn sink(&self, style: SinkStyle) -> Sink {
        match style {
            SinkStyle::MachineCompactJson => Sink::stdio(self.json),
            SinkStyle::MachinePrettyJson => Sink::stdio(self.json).pretty_json(),
            SinkStyle::Pretty => Sink::stdio(self.terminal).pretty_json(),
        }
    }
}

#[derive(Serialize)]
struct ErrorPayload<'a> {
    error: &'a str,
    code: &'a str,
}

/// Columns the root help may wrap command rows into, decided from the
/// captured process environment `terminal`.
///
/// `None` when stdout is not a terminal or no width is known, so each
/// command stays on one line. Piped `--help`, which is how the golden is
/// captured, therefore does not depend on the machine (STD-01 R17, R24).
pub(crate) fn help_width(terminal: &Env) -> Option<usize> {
    Terminal::detect(terminal, APP, None).width()
}

/// Send `tracing` output to stderr as plain text, filtered by `log`: the
/// value of `SCRIBE_LOG` that composition captured (`None` when unset).
///
/// Fail open (STD-02 R31): logging is a side channel, so a filter that does
/// not parse never fails the command. It is reported once and replaced by
/// the default, not silently ignored.
pub(crate) fn init_logging(log: Option<&OsStr>) {
    use tracing_subscriber::EnvFilter;
    let log_name = LOG.name_for(APP);
    let default = || EnvFilter::new("warn");
    let filter = match log.map(OsStr::to_str) {
        Some(Some(spec)) => EnvFilter::try_new(spec).unwrap_or_else(|error| {
            let _ = writeln!(
                stderr_lock(),
                "warning: ignoring {log_name}={spec:?} ({error}); logging at warn"
            );
            default()
        }),
        None => default(),
        Some(None) => {
            let _ = writeln!(
                stderr_lock(),
                "warning: ignoring {log_name}: not valid UTF-8; logging at warn"
            );
            default()
        }
    };
    // Ignore the error: it only means a subscriber is already installed.
    let _ = tracing_subscriber::fmt()
        .with_writer(stderr_handle)
        .with_env_filter(filter)
        .with_target(false)
        .without_time()
        .try_init();
}

/// Render a command's outcome, or report its error and return the exit
/// code. On writable stdout a session pass report with a failed pass is
/// printed, then reported as an error naming each failed session, its code
/// and its redacted reason (exit 1, STD-01 R20); on a closed stdout the
/// report ends silently with exit 0 and no aggregate pass error (STD-01 R13).
pub(crate) fn finish<T: RenderOutput>(
    console: &Console,
    outcome: Result<(T, ShortIds, OffsetDateTime), CliError>,
) -> Result<(), ExitCode> {
    let result = outcome.and_then(|(output, shorts, now)| {
        let mut sink = console.sink(output.sink_style());
        output
            .emit(&mut sink, &shorts, now)
            .map_err(|error| CliError::Output(io_error(error)))?;
        // A closed stdout is success; any other failed write is reported now
        // that the command is done. EPIPE also suppresses a later pass error.
        sink.finish()
            .map_err(|error| CliError::Output(io_error(error)))?;
        if sink.is_closed() {
            return Ok(());
        }
        output.after_emit()
    });
    result.map_err(|err| {
        report_error(console.terminal, &err);
        ExitCode::from(err.exit_code())
    })
}

/// Handle `completions <shell>` before any context or store resolution:
/// printing completions needs no scribe root, store, provider or network,
/// writes nothing, and is not audited. `requested` carries the caller's
/// `--json`/`--format` selection so output errors honor it. Returns the
/// exit code when handled.
pub(crate) fn try_handle_completions(
    matches: &clap::ArgMatches,
    root: &clap::Command,
    terminal_env: &Env,
    requested: Option<Format>,
) -> Option<ExitCode> {
    let terminal = Terminal::detect(terminal_env, APP, requested);
    let mut sink = Sink::stdio(terminal);
    // cw-cli 0.1.1's `visible_tree` copies the `version` flag without its
    // `Command::version`, so a versioned binary panics in debug builds when
    // `clap_complete` builds the visible tree (release builds skip the
    // debug assert and succeed). Drop `version` for generation in debug
    // only: the parsing command still shows `-V/--version`, and the script
    // still covers every subcommand and global option. Release keeps the
    // full tree, including `-V/--version`. Remove this once the kit
    // propagates the version.
    #[cfg(debug_assertions)]
    let for_generation = root.clone().disable_version_flag(true);
    #[cfg(not(debug_assertions))]
    let for_generation = root.clone();
    if !cw_cli::completion::handle(matches, &for_generation, &mut sink) {
        return None;
    }
    match sink.finish() {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(error) => {
            let err = CliError::Output(io_error(error));
            report_error(terminal, &err);
            Some(ExitCode::from(err.exit_code()))
        }
    }
}

/// Handle an argument-parsing outcome that is not a parsed command line:
/// `--help` and `--version` (stdout, exit 0) or a usage error (stderr, exit 2).
pub(crate) fn finish_parse_error(err: &clap::Error, args: &[OsString], terminal: &Env) -> ExitCode {
    let code = u8::try_from(err.exit_code()).unwrap_or(2);
    if !err.use_stderr() {
        let written = stdout_lock().write_all(err.render().to_string().as_bytes());
        return match written {
            Err(error) if error.kind() != io::ErrorKind::BrokenPipe => ExitCode::from(1),
            _ => ExitCode::from(code),
        };
    }
    let env_format = terminal.app(APP).format().and_then(|value| value.to_str());
    let rendered = err.render().to_string();
    if raw_args_request_json(args, env_format) {
        write_json_error(&usage_message(err, &rendered), "usage_error");
    } else {
        // Through the sink, one line per line of clap's text, so a control
        // character clap repeats from the command line is escaped.
        Sink::stdio(Terminal::detect(terminal, APP, None)).notice_lines(rendered.lines());
    }
    ExitCode::from(code)
}

/// Ask the user `question` on stderr and read one line of the answer from
/// stdin. `None`, with nothing printed or read, when either is not a
/// terminal: there is nobody to ask (STD-01 R27).
///
/// # Errors
///
/// The read's error; a closed stdin is one, never an empty answer.
pub(crate) fn ask(question: &str) -> io::Result<Option<String>> {
    if !asks_a_person() {
        return Ok(None);
    }
    let mut stderr = stderr_lock();
    stderr.write_all(question.as_bytes())?;
    stderr.flush()?;
    let mut answer = String::new();
    if stdin_line(&mut answer)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "stdin closed before an answer",
        ));
    }
    Ok(Some(answer))
}

/// One line on stderr, now: why a worker is being stopped. It is Scribe's
/// own text, and the process may end before any other output is written.
pub(crate) fn warn(text: &str) {
    let mut stderr = stderr_lock();
    let _ = writeln!(stderr, "{text}");
    let _ = stderr.flush();
}

/// Several lines of stored text on stderr, one escaped line per line break.
pub(crate) fn notice<O: Write, E: Write>(sink: &mut Sink<O, E>, text: &str) {
    sink.notice_lines(text.split('\n'));
}

/// Emit a list's skipped-file warnings and notices to stderr.
pub(crate) fn emit_list_diagnostics<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    warnings: &[WarningPayload],
    notices: &[String],
) {
    for warning in warnings {
        sink.warn(&format!("skipped {}", warning.error));
    }
    for text in notices {
        notice(sink, text);
    }
}

/// A failure of the sink as an `io::Error`, the form the binary's error wraps.
fn io_error(error: cw_cli::Error) -> io::Error {
    match error {
        cw_cli::Error::Output(error) => error,
        cw_cli::Error::Encode(error) => io::Error::from(error),
    }
}

/// The message of a rendered clap error: everything before its `Usage:`
/// block, without the `error: ` prefix, as one line. clap puts the detail
/// (the missing argument, the rejected value) on the lines after the first.
/// When it renders a help page because a group has no subcommand, use the
/// usage line to report the missing subcommand instead of the group summary.
fn usage_message(err: &clap::Error, rendered: &str) -> String {
    if err.kind() == clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
        && let Some(command) = rendered
            .lines()
            .find_map(|line| line.strip_prefix("Usage: "))
            .and_then(|usage| {
                let mut words = usage.split_whitespace();
                let _binary = words.next()?;
                let command = words
                    .take_while(|word| !word.starts_with('[') && !word.starts_with('<'))
                    .last()?;
                usage
                    .split_whitespace()
                    .any(|word| word == "<COMMAND>")
                    .then_some(command)
            })
    {
        return format!("'{command}' requires a subcommand but one was not provided");
    }

    let detail: Vec<&str> = rendered
        .lines()
        .take_while(|line| !line.trim().is_empty())
        .map(str::trim)
        .collect();
    let joined = detail.join(" ");
    joined.strip_prefix("error: ").unwrap_or(&joined).to_owned()
}

/// Report an error on stderr: one JSON object in JSON mode, else one
/// `error: <message>` line with the cause chain folded in (STD-01 R19),
/// sent through the sink so control characters in human output are escaped.
fn report_error(terminal: Terminal, err: &CliError) {
    let mut message = format_chain(err);
    if let Some(hint) = err.hint() {
        message.push_str("; ");
        message.push_str(hint);
    }
    if terminal.mode() == Mode::Json {
        write_json_error(&message, err.code());
    } else {
        let text = format!("error: {message}");
        Sink::stdio(terminal).notice_lines(text.split('\n'));
    }
}

fn write_json_error(message: &str, code: &str) {
    let payload = ErrorPayload {
        error: message,
        code,
    };
    let mut err = Printable::new(stderr_lock());
    if serde_json::to_writer(&mut err, &payload).is_ok() {
        let _ = writeln!(err);
    }
}

/// The locked standard output stream.
#[expect(
    clippy::disallowed_methods,
    reason = "console.rs is the CLI output boundary for stdout (STD-02 R15)"
)]
fn stdout_lock() -> io::StdoutLock<'static> {
    io::stdout().lock()
}

/// The locked standard error stream.
#[expect(
    clippy::disallowed_methods,
    reason = "console.rs is the CLI output boundary for stderr (STD-02 R15)"
)]
fn stderr_lock() -> io::StderrLock<'static> {
    io::stderr().lock()
}

/// Ask the user `question` on stderr and read one line of the answer from
/// stdin without showing it. `None`, with nothing printed or read, when
/// either is not a terminal (STD-01 R27), or where the platform has no way
/// to switch the echo off.
///
/// # Errors
///
/// The terminal's or the read's error; a closed stdin is one, never an
/// empty answer.
pub(crate) fn ask_hidden(question: &str) -> io::Result<Option<Hidden>> {
    if !asks_a_person() {
        return Ok(None);
    }
    #[cfg(unix)]
    let read = super::hidden::read_hidden(
        || {
            let mut stderr = stderr_lock();
            stderr.write_all(question.as_bytes())?;
            stderr.flush()
        },
        end_prompt_line,
    )
    .map(|line| Some(line.map_or(Hidden::MoreThanOneLine, Hidden::Line)));
    // No way to switch the echo off here: nothing is asked.
    #[cfg(not(unix))]
    let read = {
        let _ = question;
        Ok(None)
    };
    read
}

/// Move the terminal to the next line after a prompt that no Enter ended.
#[cfg(unix)]
fn end_prompt_line() {
    let mut stderr = stderr_lock();
    let _ = stderr.write_all(b"\n");
    let _ = stderr.flush();
}

/// Whether a question on stderr reaches a person who can answer on stdin.
#[expect(
    clippy::disallowed_methods,
    reason = "console.rs is the CLI boundary that probes the terminal (STD-02 R15); whether \
              stdin is one is asked of std, as the kit recommends"
)]
fn asks_a_person() -> bool {
    use std::io::IsTerminal as _;
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// One line of the user's answer.
fn stdin_line(answer: &mut String) -> io::Result<usize> {
    io::stdin().read_line(answer)
}

/// The standard error handle the log subscriber writes through.
#[expect(
    clippy::disallowed_methods,
    reason = "console.rs is the CLI log-subscriber boundary for stderr (STD-02 R15)"
)]
fn stderr_handle() -> io::Stderr {
    io::stderr()
}
