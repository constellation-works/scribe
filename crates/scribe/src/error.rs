//! The surface error type: every failure a command can end with.
//!
//! Domain errors arrive through the one translator, `#[from]` on
//! [`CliError::Core`], applied by `?` (STD-02 R12); nothing matches core
//! variants ad hoc. Usage errors are clap's, which reports them and exits 2
//! before a command runs, except [`CliError::Usage`]: arguments that each
//! parse but contradict each other.

use scribe_core::CommandError;
use std::io;

/// Why a command failed. Every variant but [`CliError::Usage`] exits 1
/// (STD-01 R20).
#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    /// The store refused or failed.
    #[error(transparent)]
    Core(#[from] scribe_core::Error),
    /// Arguments that each parse but together make no sense; exits 2.
    #[error("{0}")]
    Usage(String),
    /// A provider message id that several sessions hold, with the command
    /// that shows each; exits 2.
    #[error(
        "message id {message:?} is in {} sessions; run one of:\n  {}",
        .commands.len(),
        .commands.join("\n  ")
    )]
    MessageAmbiguous {
        /// The id as given.
        message: String,
        /// One runnable command per session.
        commands: Vec<String>,
    },
    /// An app command failed.
    #[error(transparent)]
    Command(CommandError),
    /// Reading stdin or a file the command was pointed at failed.
    #[error("cannot read {what}")]
    Read {
        /// What was being read: `stdin`, or the transcript's path.
        what: String,
        /// The operating-system error.
        #[source]
        source: io::Error,
    },
    /// A session pass ran and at least one pass failed. The report is printed
    /// first; its redacted reasons are included here for the routine's root
    /// cause.
    #[error("{0}")]
    PassFailed(String),
    /// The service manager refused what `summaries on` or `off` asked of it
    /// for the timer's job; where the switch stands is printed first. Its
    /// code is the first field.
    #[error("{1}")]
    TimerFailed(&'static str, String),
    /// `summaries off --forget-sign-in` could not delete Scribe's own
    /// sign-in file; where the switch stands is printed first. Its code is
    /// the first field.
    #[error("{1}")]
    SignInLeft(&'static str, String),
    /// `session catch-up` could not read some chats; the report is printed
    /// first.
    #[error("{0}")]
    CatchUpFailed(String),
    /// Writing the result to stdout failed for a reason other than a closed pipe.
    #[error("cannot write output")]
    Output(#[source] io::Error),
}

impl CliError {
    /// Stable `snake_case` code for the JSON error object (STD-01 R19).
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Core(source) => source.code(),
            Self::Usage(_) => "usage_error",
            Self::MessageAmbiguous { .. } => "id_ambiguous",
            Self::Command(error) => error.code(),
            Self::Read { .. } => "io_error",
            Self::PassFailed(_) => "session_pass_failed",
            Self::TimerFailed(code, _) | Self::SignInLeft(code, _) => code,
            Self::CatchUpFailed(_) => "session_catch_up_failed",
            Self::Output(_) => "output_error",
        }
    }

    /// The process exit code. Only usage errors exit 2.
    pub(crate) fn exit_code(&self) -> u8 {
        if matches!(self, Self::Usage(_)) || matches!(self.code(), "id_ambiguous" | "usage_error") {
            2
        } else {
            1
        }
    }

    /// The fix, where it is known and not already in the message (STD-01
    /// R21). A remedy must be runnable as written (STD-02 R26), so this one
    /// reminds the reader to keep the same data directory.
    pub(crate) fn hint(&self) -> Option<&'static str> {
        match self.core_error() {
            Some(scribe_core::Error::EntryNotFound { .. }) => {
                Some("run 'scribe entry list' with the same --root to see existing ids")
            }
            Some(scribe_core::Error::SessionNotFound { .. }) => {
                Some("run 'scribe session list' with the same --root to see existing ids")
            }
            _ if matches!(
                self.command_error(),
                Some(CommandError::SegmentNotFound { .. })
            ) =>
            {
                Some(
                    "run 'scribe session show' on the same id, without --segment, to see its segments",
                )
            }
            _ => None,
        }
    }

    pub(crate) fn core_error(&self) -> Option<&scribe_core::Error> {
        if let Self::Core(error) = self {
            return Some(error);
        }
        if let Some(CommandError::Core(error)) = self.command_error() {
            return Some(error);
        }
        None
    }

    pub(crate) fn command_error(&self) -> Option<&CommandError> {
        let Self::Command(error) = self else {
            return None;
        };
        if let CommandError::Kit(kit) = error {
            return kit.downcast_ref();
        }
        Some(error)
    }
}

/// Preserve directly handled errors and wrap other command errors.
impl From<CommandError> for CliError {
    fn from(err: CommandError) -> Self {
        match err {
            CommandError::Core(error) => Self::Core(error),
            CommandError::Usage(message) => Self::Usage(message),
            CommandError::Read { what, source } => Self::Read { what, source },
            other @ (CommandError::Kit(_)
            | CommandError::NoDataDir
            | CommandError::RedactEnvUnset(_)
            | CommandError::HookPayload(_)
            | CommandError::SessionPassStep { .. }
            | CommandError::Update { .. }
            | CommandError::SignIn { .. }
            | CommandError::SignInSaved(_)
            | CommandError::SessionNotOn(_)
            | CommandError::SegmentNotFound { .. }
            | CommandError::ForgetConfirmRequired(_)
            | CommandError::TranscriptRefused { .. }
            | CommandError::SessionCataloged(..)
            | CommandError::MessageAmbiguous { .. }
            | CommandError::TranscriptNotFound { .. }) => Self::Command(other),
        }
    }
}

/// `err` with its cause chain folded in: its Display text followed by each
/// `source()` Display text joined with `: `. Folding the chain this way is
/// Scribe's existing behavior; STD-01 R19 governs only how callers present
/// the result (on stderr, as `error: <message>` or as a JSON object with
/// `error` and `code`), not the traversal or delimiter. A hint is the
/// caller's to append.
pub(crate) fn format_chain(err: &dyn std::error::Error) -> String {
    let mut message = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}
