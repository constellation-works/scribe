//! The errors the use cases share (ORB-27921): [`ReadError`], of the read
//! use cases (`entry`, `proposal`, `session` and `mark` lists and shows,
//! `search` and `transcript`), [`WriteError`], of the record writes
//! (`entry`, `proposal`, `tag` and `session activate|deactivate`), and
//! [`CommandError`], every failure a command can end with: the error the
//! ports and composition report, and every app error maps into.

use std::path::PathBuf;

use crate::SessionId;

/// Guidance for an Antigravity CLI request that would need an Orbit activity.
pub(crate) const ANTIGRAVITY_ORBIT_JOBS: &str = "antigravity is a transcript-only provider; run \
    model work through the Orbit jobs scribe-session-pass, scribe-session-catalog \
    or scribe-memory-refresh";

/// Why a read did not run.
#[derive(Debug)]
pub enum ReadError<E> {
    /// A store error or refusal.
    Core(crate::Error),
    /// A port failed.
    Port(E),
    /// A usage error (exit 2).
    Usage(String),
    /// A transcript could not be read.
    Read {
        /// The file.
        what: String,
        /// The read error.
        source: std::io::Error,
    },
    /// No such segment in the session.
    SegmentNotFound {
        /// The session.
        session: SessionId,
        /// The segment asked for.
        number: u32,
        /// How many it has.
        count: usize,
    },
    /// No transcript of the session on this host.
    TranscriptNotFound {
        /// The id looked up.
        id: SessionId,
        /// The transcripts directory searched.
        dir: PathBuf,
    },
    /// The transcript failed its provenance check.
    TranscriptRefused {
        /// The session.
        id: SessionId,
        /// Why.
        reason: String,
    },
}

impl<E> From<crate::Error> for ReadError<E> {
    fn from(err: crate::Error) -> Self {
        Self::Core(err)
    }
}

/// Why a record write did not run.
#[derive(Debug)]
pub enum WriteError<E> {
    /// A store error or refusal.
    Core(crate::Error),
    /// A port failed.
    Port(E),
    /// A usage error (exit 2).
    Usage(String),
    /// A transcript could not be read.
    Read {
        /// The file.
        what: String,
        /// The read error.
        source: std::io::Error,
    },
    /// A permanent write without `--confirm`: the record it would change.
    ConfirmRequired(String),
}

impl<E> From<crate::Error> for WriteError<E> {
    fn from(err: crate::Error) -> Self {
        Self::Core(err)
    }
}

/// Every failure an app's command can end with, as the CLI has always
/// reported it: the same message (its `Display`) and the same stable code
/// ([`CommandError::code`]). The ports report it too, so a host failure and
/// an app's refusal reach the caller, and the audit line, alike.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    /// The command chokepoint returned a classified error.
    #[error(transparent)]
    Kit(#[from] cw_base::Error),
    /// The store refused or failed.
    #[error(transparent)]
    Core(#[from] crate::Error),
    /// Arguments that each parse but together make no sense; exits 2.
    #[error("{0}")]
    Usage(String),
    /// A provider message id that several visible sessions hold; exits 2.
    #[error("message id {message:?} is in {} sessions; name one with --session", .sessions.len())]
    MessageAmbiguous {
        /// The id as given.
        message: String,
        /// Every visible session that holds it.
        sessions: Vec<crate::SessionId>,
    },
    /// No data directory could be resolved.
    #[error("no data directory: pass --root <dir> or set SCRIBE_ROOT (HOME is not set either)")]
    NoDataDir,
    /// A `[redact] env` name has no value in this process's environment, so
    /// text it was configured to mask could be stored unmasked.
    #[error(
        "configured [redact] env name(s) have no value in this environment: {}; refusing to write unmasked text (add the name(s) to the caller's env_pass or remove them from [redact] env)",
        .0.join(", ")
    )]
    RedactEnvUnset(Vec<String>),
    /// A hook's stdin was not the JSON Claude Code sends for that event.
    #[error("the hook input is not a Claude Code hook payload: {0}")]
    HookPayload(String),
    /// Reading stdin or a file the command was pointed at failed.
    #[error("cannot read {what}")]
    Read {
        /// What was being read: `stdin`, or the transcript's path.
        what: String,
        /// The operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// A deterministic session pass step could not finish.
    #[error("{message}")]
    SessionPassStep {
        /// Stable error code.
        code: &'static str,
        /// Diagnostic.
        message: String,
    },
    /// `scribe update` could not bring the executable or a project to the
    /// release.
    #[error("{message}")]
    Update {
        /// Stable error code: `update_failed`, `checksum_mismatch`,
        /// `checksum_signature_mismatch`, `binary_unowned`,
        /// `update_downgrade_refused`, `npm_required`, `npm_not_upgraded`,
        /// `npm_binary_missing` or `npm_binary_unusable`.
        code: &'static str,
        /// What failed and what to do.
        message: String,
    },
    /// The token pasted at the prompt of `summary on` was refused or not
    /// saved; nothing changed.
    #[error("{message}")]
    SignIn {
        /// The sign-in's own code, or `signin_not_saved`.
        code: &'static str,
        /// What was found and the step. Nothing of what was pasted.
        message: String,
    },
    /// `summary on` saved the pasted token and then failed.
    #[error(
        "the token you pasted is saved, so `scribe summary on` will not ask for it again, but \
         summaries were not turned on"
    )]
    SignInSaved(#[source] Box<Self>),
    /// `session pass --session` named a session that is not switched on.
    #[error(
        "session {0} is not switched on, so it is never passed; /scribe on in that session switches it on"
    )]
    SessionNotOn(crate::SessionId),
    /// `session show --segment <n>` (or `session:<id>#<n>`) named a segment
    /// the record's log does not have.
    #[error("session {session} has no segment {number}: its log has {count} segment(s)")]
    SegmentNotFound {
        /// The session.
        session: crate::SessionId,
        /// The segment asked for.
        number: u32,
        /// How many segments the log has.
        count: usize,
    },
    /// `entry forget` cannot be undone and requires explicit confirmation.
    #[error(
        "forgetting {0} blanks its text for good and cannot be undone; pass --confirm to forget it"
    )]
    ForgetConfirmRequired(String),
    /// A transcript failed the same provenance check as a pass.
    #[error("transcript for session {id} refused: {reason}")]
    TranscriptRefused {
        /// The session.
        id: crate::SessionId,
        /// Why the check refused it.
        reason: String,
    },
    /// `session catalog` found a record without a resumable catalog switch,
    /// or a switch that is not still on and due with `cataloged_by` set.
    /// The text is the next step, which names whoever writes the provider's
    /// windows.
    #[error("session {0} already has a record or was switched on; {1}")]
    SessionCataloged(crate::SessionId, String),
    /// No Claude Code transcript has this id.
    #[error("no transcript {id} under {}", dir.display())]
    TranscriptNotFound {
        /// The id that was looked up.
        id: crate::SessionId,
        /// The transcripts directory that was searched.
        dir: std::path::PathBuf,
    },
}

impl CommandError {
    /// The stable `snake_case` code (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Kit(source) => source.code(),
            Self::Core(error) => error.code(),
            Self::Usage(_) => "usage_error",
            Self::MessageAmbiguous { .. } => "id_ambiguous",
            Self::NoDataDir => "no_data_dir",
            Self::RedactEnvUnset(_) => "redact_env_unset",
            Self::HookPayload(_) => "hook_payload_invalid",
            Self::Read { .. } => "io_error",
            Self::SessionPassStep { code, .. } => code,
            Self::Update { code, .. } => code,
            Self::SignIn { code, .. } => code,
            Self::SignInSaved(error) => error.code(),
            Self::SessionNotOn(_) => "session_not_on",
            Self::SegmentNotFound { .. } => "segment_not_found",
            Self::ForgetConfirmRequired(_) => "confirm_required",
            Self::TranscriptRefused { .. } => "provenance_failed",
            Self::SessionCataloged(..) => "session_cataloged",
            Self::TranscriptNotFound { .. } => "transcript_not_found",
        }
    }
}

/// The record writes' error, each the variant it was before the flow moved.
impl From<WriteError<CommandError>> for CommandError {
    fn from(err: WriteError<CommandError>) -> Self {
        match err {
            WriteError::Core(cause) => Self::Core(cause),
            WriteError::Port(error) => error,
            WriteError::Usage(message) => Self::Usage(message),
            WriteError::Read { what, source } => Self::Read { what, source },
            WriteError::ConfirmRequired(id) => Self::ForgetConfirmRequired(id),
        }
    }
}

/// The reads' error, each the variant it was before the flow moved.
impl From<ReadError<CommandError>> for CommandError {
    fn from(err: ReadError<CommandError>) -> Self {
        match err {
            ReadError::Core(cause) => Self::Core(cause),
            ReadError::Port(error) => error,
            ReadError::Usage(message) => Self::Usage(message),
            ReadError::Read { what, source } => Self::Read { what, source },
            ReadError::SegmentNotFound {
                session,
                number,
                count,
            } => Self::SegmentNotFound {
                session,
                number,
                count,
            },
            ReadError::TranscriptNotFound { id, dir } => Self::TranscriptNotFound { id, dir },
            ReadError::TranscriptRefused { id, reason } => Self::TranscriptRefused { id, reason },
        }
    }
}

impl From<CommandError> for cw_base::Error {
    fn from(err: CommandError) -> Self {
        if let CommandError::Kit(error) = err {
            return error;
        }
        let code = err.code();
        let kind = match code {
            "usage_error" | "id_ambiguous" => cw_base::Kind::Usage,
            "store_locked" => cw_base::Kind::Busy,
            "io_error" => cw_base::Kind::Io,
            "store_too_new" => cw_base::Kind::Incompatible,
            "store_corrupt" => cw_base::Kind::Corrupt,
            "entry_not_found" | "session_not_found" | "proposal_not_found" => {
                cw_base::Kind::NotFound
            }
            "config_invalid" | "no_data_dir" | "redact_env_unset" => cw_base::Kind::Config,
            _ => cw_base::Kind::Refused,
        };
        Self::new(kind, code, err)
    }
}

impl super::PortError for CommandError {
    fn code(&self) -> &'static str {
        CommandError::code(self)
    }
}

#[cfg(test)]
mod preflight_tests {
    use super::CommandError;

    #[test]
    fn unsettled_schema_has_the_incompatible_kind() {
        let store = scribe_store::Error::UnsettledSchema {
            path: "scribe.db".into(),
            high: 999,
            supported: 21,
        };
        let error: cw_base::Error = CommandError::from(store).into();
        assert_eq!(error.code(), "store_too_new");
        assert_eq!(error.kind(), cw_base::Kind::Incompatible);
    }
}
