//! What every app runs against (docs/design/0-scribe/specs/architecture.md,
//! §Runtime): the context, id resolution, error mapping and the audit lines a
//! use case owes, and no other subject.
//!
//! [`Ctx`] is the store and the ports a flow receives: composition's
//! `Context` implements them (`composition/host/`), so no flow
//! reads the environment or discovers a transcript itself. An app's `exec`
//! takes the `Context` and runs its flow on the `Ctx` it lends (ORB-27921
//! step 3).

pub mod audit;
pub mod error;
pub mod resolve;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use time::{OffsetDateTime, UtcOffset};

#[cfg(unix)]
use crate::ClaudeCapturePosition;
use crate::transcript::antigravity::HookLog;
use crate::{Config, Project, Provider, Redactor, SessionId, Store};

#[cfg(unix)]
pub use scribe_tools::transcript::{ClaudeRead, Touched};
pub use scribe_tools::transcript::{Discovered, TranscriptState, Unreadable};

/// The store and the ports a use case runs against. Composition's context
/// lends one per command; `E` is its port error, handed back unchanged.
#[derive(Clone, Copy)]
pub struct Ctx<'a, E> {
    /// The data root.
    pub store: &'a Store,
    /// Instruction notes for this invocation.
    pub notes: &'a dyn AuditNotes,
    /// The time a run stamps its records with.
    pub clock: &'a dyn Clock,
    /// The provider transcripts on this host.
    pub transcripts: &'a dyn Transcripts<Error = E>,
    /// The redactor for a config, from the environment the CLI runs in.
    pub redaction: &'a dyn Redaction<Error = E>,
    /// The user's known names and the machine's UTC offset.
    pub locale: &'a dyn Locale,
    /// Where the timer's job is looked for on this machine.
    pub machine: &'a dyn Machine,
}

/// What the health check asks of this machine to find the timer's job
/// (docs/design/worker/2_design.md §7): where the user's folders are and
/// which program manages jobs. It reads; nothing here changes anything.
pub trait Machine {
    /// The home folder, under which the job's files are: `None` when
    /// `HOME` was unset, empty or relative.
    fn home(&self) -> Option<&Path>;

    /// `path` with every link resolved, when it exists.
    fn physical(&self, path: &Path) -> Option<PathBuf>;

    /// The stand-in named for the service manager, when one is.
    fn service_manager_stand_in(&self) -> Option<&Path>;
}

/// No machine: nothing is known of a home folder, so no job is looked for.
impl Machine for () {
    fn home(&self) -> Option<&Path> {
        None
    }

    fn physical(&self, _path: &Path) -> Option<PathBuf> {
        None
    }

    fn service_manager_stand_in(&self) -> Option<&Path> {
        None
    }
}

/// A port's error: a stable code and a message, as the store's errors have.
pub trait PortError: std::fmt::Display {
    /// The stable error code.
    fn code(&self) -> &'static str;
}

/// The clock: the time a run stamps its records with.
pub trait Clock {
    /// Now, at the precision the CLI has always stamped with.
    fn now(&self) -> OffsetDateTime;

    /// Now, at the system clock's full precision. Only the instruction
    /// check's 30-minute window reads it, as it always has; every other site
    /// reads [`Clock::now`].
    fn now_precise(&self) -> OffsetDateTime;
}

/// What the session pass's memory checks read from the host (2_design.md
/// §15.5 checks 4 and 7), once per pass, so the checks stay pure.
pub trait Locale {
    /// The user's known names: `[user] name` from `config` when set, the OS
    /// account's login and full name, and the git `user.name` of `cwd` (the
    /// session's working directory), when each is known.
    fn user_names(&self, config: &Config, cwd: Option<&Path>) -> Vec<String>;

    /// The machine's UTC offset at `at`: UTC when it cannot be read.
    fn local_offset(&self, at: OffsetDateTime) -> UtcOffset;
}

/// The redactor for a config ([`Redactor`]), built from the live values of
/// the variables its `[redact] env` names.
pub trait Redaction {
    /// The port's error.
    type Error;

    /// The redactor for `config`.
    ///
    /// # Errors
    ///
    /// When a configured name has no value in the environment.
    fn redactor(&self, config: &Config) -> Result<Redactor, Self::Error>;
}

/// The provider transcripts on this host: where they are and their bytes,
/// read under the provenance checks.
pub trait Transcripts {
    /// The port's error.
    type Error: PortError;

    /// The `provider` transcripts directory, when there is one.
    fn dir(&self, provider: Provider) -> Option<PathBuf>;

    /// Every `provider` transcript on this host, by session id.
    ///
    /// # Errors
    ///
    /// When the transcripts tree cannot be listed.
    fn files(&self, provider: Provider) -> Result<Vec<(SessionId, PathBuf)>, Self::Error>;

    /// Read the checked log selected for an Antigravity lifecycle hook.
    ///
    /// # Errors
    ///
    /// Why the log could not be trusted or read.
    fn antigravity_hook(
        &self,
        path: &Path,
        session: &SessionId,
    ) -> Result<Option<HookLog>, Unreadable>;

    /// The provenance check of `path` as `session`'s `provider` transcript.
    ///
    /// # Errors
    ///
    /// Why the check refused it.
    fn check(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<TranscriptState, String>;

    /// The bytes of a transcript [`Transcripts::check`] passed.
    ///
    /// # Errors
    ///
    /// When it cannot be opened or read.
    fn read(&self, provider: Provider, path: &Path) -> std::io::Result<Vec<u8>>;

    /// Check and read `path` as `session`'s `provider` transcript; `None`
    /// when there is no file yet.
    ///
    /// # Errors
    ///
    /// [`Unreadable`].
    fn read_checked(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable>;

    /// Read a bounded tail of complete messages from a checked transcript.
    ///
    /// # Errors
    ///
    /// [`Unreadable`]. A missing file returns `Ok(None)`.
    fn read_tail(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<Option<Vec<scribe_tools::transcript::Message>>, Unreadable>;

    /// [`Transcripts::read_checked`] without its Codex rollout check: the
    /// file's path, type, owner, mode and size are checked on one open handle
    /// and its bytes returned unparsed. It differs from `read_checked` only
    /// for Codex, whose rollout it does not parse, so a caller that classifies
    /// the session itself (the instruction check) refuses a `codex exec`
    /// rollout as not interactive before it would refuse it as unreadable.
    ///
    /// # Errors
    ///
    /// [`Unreadable`].
    fn read_checked_unparsed(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable>;

    /// When `path` was last modified, when the file system says.
    fn modified(&self, path: &Path) -> Option<std::time::SystemTime>;

    /// The project a working directory belongs to.
    fn project_of(&self, cwd: &Path) -> Project;

    /// Check `path` as `session`'s `provider` transcript and read its
    /// opening header records; `None` when there is no file yet.
    ///
    /// # Errors
    ///
    /// [`Unreadable`].
    fn claude_header(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable>;

    /// Every `provider` transcript on this host by session id, and the
    /// entries named like one whose file type is refused.
    ///
    /// # Errors
    ///
    /// When the transcripts tree cannot be listed.
    fn discovered(&self, provider: Provider) -> Result<Discovered, Self::Error>;

    /// [`Transcripts::discovered`] in one walk that lists a session id named
    /// by several transcripts in `ambiguous` instead of failing, so a batch
    /// of sessions is checked from one listing.
    ///
    /// # Errors
    ///
    /// When the transcripts tree cannot be listed: this fails for every
    /// session alike.
    fn listed(&self, provider: Provider) -> Result<Discovered, Self::Error>;

    /// `session`'s own `provider` transcript, when there is one: another
    /// session's duplicate id elsewhere in the tree is not an error here, a
    /// duplicate of `session` itself still is.
    ///
    /// # Errors
    ///
    /// When the transcripts tree cannot be listed, or `session` is there twice.
    fn locate_own(
        &self,
        provider: Provider,
        session: &SessionId,
    ) -> Result<Option<PathBuf>, Self::Error>;

    /// Check `path` as `session`'s `provider` transcript and read its
    /// complete records after `prior`, the capture's saved position (from
    /// the start when it no longer matches); `None` when there is no file
    /// yet. `touched` says whether a change of modification time alone still
    /// matches.
    ///
    /// # Errors
    ///
    /// [`Unreadable`].
    #[cfg(unix)]
    fn claude_window(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
        prior: Option<&ClaudeCapturePosition>,
        limit: Option<u64>,
        touched: Touched,
    ) -> Result<Option<ClaudeRead>, Unreadable>;
}

/// What the CLI's audit middleware records about the instruction a command
/// acts on, noted as the command runs.
pub trait AuditNotes {
    /// The session the instruction was typed in.
    fn session(&self, session: &str);
    /// The message that carried the instruction.
    fn message(&self, message: &str);
}

impl AuditNotes for () {
    fn session(&self, _: &str) {}

    fn message(&self, _: &str) {}
}
