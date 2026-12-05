//! The host's side of the apps' ports ([`Ctx`]): the clock, the provider
//! transcripts on this host and the redactor, implemented on composition's
//! [`Context`]; every port reports a [`CommandError`].

#[cfg(test)]
mod tests;
pub(crate) mod transcripts;

use std::path::{Path, PathBuf};
use time::OffsetDateTime;

use super::Context;
#[cfg(unix)]
use crate::ClaudeCapturePosition;
#[cfg(unix)]
use crate::runtime::ClaudeRead;
use crate::runtime::errors::CommandError;
use crate::runtime::{
    AuditNotes, Clock, Ctx, Discovered, Redaction, TranscriptState, Transcripts, Unreadable,
};
use crate::{Config, Project, Provider, Redactor, SessionId};
use transcripts as payload;

impl Context {
    /// Known names for scrubbing legacy memory. The store calls this only
    /// when it has unverified text to move.
    pub(crate) fn memory_user_names(&self) -> crate::Result<Vec<String>> {
        let config = crate::config::load(self.store().read().tags().config_text()?)?;
        let mut names: Vec<String> = config.user.name().map(str::to_owned).into_iter().collect();
        names.extend(account_names());
        let cwd = super::working_dir();
        let home = super::read(&super::HOME).map(PathBuf::from);
        names.extend(scribe_tools::project::git_user_name(
            cwd.as_deref(),
            home.as_deref(),
        ));
        Ok(names)
    }

    /// The store and this context's ports, for a use case's `run`.
    pub(crate) fn core(&self) -> Ctx<'_, CommandError> {
        Ctx {
            store: self.store(),
            notes: &(),
            clock: self,
            transcripts: self,
            redaction: self,
        }
    }

    pub(crate) fn core_with_notes<'a>(
        &'a self,
        notes: &'a dyn AuditNotes,
    ) -> Ctx<'a, CommandError> {
        Ctx {
            notes,
            ..self.core()
        }
    }

    /// Display names for session ids, unique across the stored sessions,
    /// this provider's transcripts on disk and `extra` (the group members
    /// and openers the output names) ([`resolve::short_ids`](crate::runtime::resolve::short_ids)).
    #[must_use]
    pub fn short_ids(&self, extra: impl IntoIterator<Item = String>) -> crate::ShortIds {
        crate::runtime::resolve::short_ids(&self.core(), self.provider(), extra)
    }
}

impl Clock for Context {
    fn now(&self) -> OffsetDateTime {
        Context::now(self)
    }

    fn now_precise(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
}

impl Redaction for Context {
    type Error = CommandError;

    fn redactor(&self, config: &Config) -> Result<Redactor, CommandError> {
        Context::redactor(self, config)
    }
}

impl Transcripts for Context {
    type Error = CommandError;

    fn dir(&self, provider: Provider) -> Option<PathBuf> {
        self.with_provider(provider)
            .transcripts()
            .map(PathBuf::from)
    }

    fn files(&self, provider: Provider) -> Result<Vec<(SessionId, PathBuf)>, CommandError> {
        payload::files_for(&self.with_provider(provider))
    }

    fn check(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<TranscriptState, String> {
        payload::check(&self.with_provider(provider), path, session)
    }

    fn read(&self, provider: Provider, path: &Path) -> std::io::Result<Vec<u8>> {
        payload::read_for(&self.with_provider(provider), path)
    }

    fn read_checked(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        payload::read_checked(&self.with_provider(provider), path, session)
    }

    fn read_checked_unparsed(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        payload::read_checked_bytes(&self.with_provider(provider), path, session)
    }

    fn modified(&self, path: &Path) -> Option<std::time::SystemTime> {
        scribe_tools::transcript::modified(path)
    }

    fn project_of(&self, cwd: &Path) -> Project {
        scribe_tools::project::of(cwd)
    }

    fn claude_header(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        payload::claude_header(&self.with_provider(provider), path, session)
    }

    fn locate_own(
        &self,
        provider: Provider,
        session: &SessionId,
    ) -> Result<Option<PathBuf>, CommandError> {
        payload::locate_own(&self.with_provider(provider), session)
    }

    fn discovered(&self, provider: Provider) -> Result<Discovered, CommandError> {
        payload::discovered_for(&self.with_provider(provider))
    }

    #[cfg(unix)]
    fn claude_window(
        &self,
        provider: Provider,
        path: &Path,
        session: &SessionId,
        prior: Option<&ClaudeCapturePosition>,
    ) -> Result<Option<ClaudeRead>, Unreadable> {
        payload::claude_window(&self.with_provider(provider), path, session, prior)
    }
}

fn account_names() -> Vec<String> {
    #[cfg(unix)]
    {
        use nix::unistd::{User, geteuid};
        match User::from_uid(geteuid()) {
            Ok(Some(user)) => {
                let full_name = user.gecos.to_string_lossy();
                let name = full_name.split(',').next().unwrap_or_default();
                vec![user.name, name.to_owned()]
            }
            Ok(None) => Vec::new(),
            Err(error) => {
                tracing::warn!(%error, "could not look up the account name for memory migration");
                Vec::new()
            }
        }
    }
    #[cfg(not(unix))]
    Vec::new()
}
