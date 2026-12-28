//! Who writes a provider's session windows, and so what a hand-off tells
//! the user to run. The provider's summary switch decides
//! (docs/design/worker/2_design.md §9): never set, Orbit's plugin, as
//! before the switch existed; on, Scribe's own worker; off, nobody. Once
//! the switch is set, the plugin answers that there is nothing to do, so no
//! text may send the user to one of its jobs. Nor may a text name `scribe
//! summary on` for a provider Scribe has no run of its own for: there the
//! command is refused, and without `--provider` it would turn on another
//! provider's summaries.

use crate::runtime::{Ctx, PortError};
use crate::session::Summaries;
use crate::{Provider, SessionId};

/// Who writes the windows of a provider's chats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Writer {
    /// Orbit's plugin: the provider's switch was never set.
    #[default]
    Orbit,
    /// Scribe's own worker: summaries are on.
    Worker,
    /// Nobody: summaries are off, and `scribe summary on` turns them on.
    Nobody,
    /// Nobody, and nothing turns them on: summaries are off for this
    /// provider, and Scribe has no run of its own for it yet.
    NoRun(Provider),
}

impl Writer {
    /// The writer for `provider`, as its switch stands now.
    ///
    /// # Errors
    ///
    /// A store read error.
    pub fn of<E: PortError>(ctx: &Ctx<'_, E>, provider: Provider) -> crate::Result<Self> {
        Ok(
            match ctx.store.read().sessions().summaries(provider)?.position {
                Summaries::NeverSet => Self::Orbit,
                Summaries::On => Self::Worker,
                Summaries::Off if Self::has_own_run(provider) => Self::Nobody,
                Summaries::Off => Self::NoRun(provider),
            },
        )
    }

    /// Whether Scribe can summarise `provider`'s chats with a run of its
    /// own. Only Claude Code's, so far.
    #[must_use]
    pub const fn has_own_run(provider: Provider) -> bool {
        matches!(provider, Provider::ClaudeCode)
    }

    /// What `session catalog` says once the catalog switch is on. `job` is
    /// the input of Orbit's catalog job.
    #[must_use]
    pub fn catalog_begun(self, provider: Provider, job: &str) -> String {
        match self {
            Self::Orbit => format!(
                "the catalog switch is on; run orbit run job scribe-session-catalog {job} to write its windows"
            ),
            Self::Worker => format!(
                "the catalog switch is on; summaries are on for {provider}, so Scribe's own \
                 worker writes its windows; run scribe summary run"
            ),
            Self::Nobody => format!(
                "the catalog switch is on; summaries are off for {provider}, so nothing writes \
                 its windows; scribe summary on turns them on"
            ),
            Self::NoRun(provider) => format!(
                "the catalog switch is on; summaries are off for {provider}, so nothing writes \
                 its windows; {}",
                no_run(provider)
            ),
        }
    }

    /// The end of a chat's reply to `/scribe catalog`: when the windows of
    /// the chat it names are written. `job` is the input of Orbit's catalog
    /// job.
    #[must_use]
    pub fn catalog_in_chat(self, provider: Provider, job: &str) -> String {
        match self {
            Self::Orbit => format!(
                "its windows run at the next session pass, or now with `orbit run job scribe-session-catalog {job}`"
            ),
            Self::Worker => String::from(
                "its windows run when Scribe's own worker next runs, or now with `scribe summary run`",
            ),
            Self::Nobody => format!(
                "summaries are off for {provider}, so its windows wait until `scribe summary on`"
            ),
            Self::NoRun(provider) => format!(
                "summaries are off for {provider}, so nothing writes its windows; {}",
                no_run(provider)
            ),
        }
    }

    /// What follows "the switch stays due" when a catalog failed.
    #[must_use]
    pub fn catalog_retry(self) -> String {
        match self {
            Self::Orbit => String::from(
                "run 'orbit run job scribe-session-catalog' for the session again to resume",
            ),
            Self::Worker => String::from(
                "summaries are on, so Scribe's own worker ('scribe summary run') resumes it",
            ),
            Self::Nobody => {
                String::from("summaries are off, so nothing resumes it until 'scribe summary on'")
            }
            Self::NoRun(provider) => format!(
                "summaries are off for {provider}, so nothing resumes it; {}",
                no_run(provider)
            ),
        }
    }

    /// What `session pass` says when it took no session and none waits. A
    /// pass by hand that names no session leaves out a provider whose
    /// switch is set, so "none is due" alone would mislead there.
    #[must_use]
    pub fn none_due(self, provider: Provider) -> String {
        match self {
            Self::Orbit => String::from("no session pass is due"),
            Self::Worker => format!(
                "no session pass is due here; summaries are on for {provider}, so Scribe's \
                 own worker passes its sessions; run scribe summary run"
            ),
            Self::Nobody => format!(
                "no session pass is due here; summaries are off for {provider}, so nothing \
                 passes its sessions; scribe summary on turns them on"
            ),
            Self::NoRun(provider) => format!(
                "no session pass is due here; summaries are off for {provider}, so nothing \
                 passes its sessions; {}",
                no_run(provider)
            ),
        }
    }

    /// What `session pass` says when windows wait for a model. `forced`
    /// are the chats named by hand among them.
    #[must_use]
    pub fn pass_ready(self, provider: Provider, forced: &[SessionId]) -> String {
        match self {
            Self::Orbit => {
                let mut command = "orbit run job scribe-session-pass".to_owned();
                if !forced.is_empty() {
                    command.push_str(&format!(
                        " --input 'sessions={}'",
                        serde_json::json!(forced)
                    ));
                }
                format!("session windows are ready; run {command}")
            }
            Self::Worker => format!(
                "session windows are ready; summaries are on for {provider}, so Scribe's own \
                 worker writes them in its own order; run scribe summary run"
            ),
            Self::Nobody => format!(
                "session windows are ready; summaries are off for {provider}, so nothing \
                 writes them; scribe summary on turns them on"
            ),
            Self::NoRun(provider) => format!(
                "session windows are ready; summaries are off for {provider}, so nothing \
                 writes them; {}",
                no_run(provider)
            ),
        }
    }

    /// What follows the failed passes a report names: how they are tried
    /// again.
    #[must_use]
    pub fn pass_retry(self) -> String {
        match self {
            Self::Orbit => String::from(
                "automatic retries use backoff; use 'orbit run job scribe-session-pass' with explicit sessions to retry now",
            ),
            Self::Worker => String::from(
                "summaries are on, so Scribe's own worker ('scribe summary run') retries them, with backoff",
            ),
            Self::Nobody => {
                String::from("summaries are off, so nothing retries them until 'scribe summary on'")
            }
            Self::NoRun(provider) => format!(
                "summaries are off for {provider}, so nothing retries them; {}",
                no_run(provider)
            ),
        }
    }

    /// What follows "already has a record or was switched on" when a
    /// catalog is refused for a chat that is recorded already.
    #[must_use]
    pub fn recorded(self) -> String {
        match self {
            Self::Orbit => {
                String::from("use 'orbit run job scribe-session-pass' with this session")
            }
            Self::Worker => String::from(
                "summaries are on, so Scribe's own worker ('scribe summary run') passes it when it is due",
            ),
            Self::Nobody => {
                String::from("summaries are off, so nothing passes it until 'scribe summary on'")
            }
            Self::NoRun(provider) => format!(
                "summaries are off for {provider}, so nothing passes it; {}",
                no_run(provider)
            ),
        }
    }
}

/// What is said of a provider whose summaries are off and that Scribe
/// cannot summarise: no command follows, because none helps.
fn no_run(provider: Provider) -> String {
    format!("Scribe cannot summarise {provider} chats yet")
}
