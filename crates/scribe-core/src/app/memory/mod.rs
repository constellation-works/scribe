//! The `memory` app: what scribe remembers about the user — the profile,
//! `now` items and milestones (`scribe memory`, 2_design.md §15.4–§15.6, §19.3.5).
//!
//! `show` reads only; `ack`, `forget`, `restore`, `prepare`, `apply` and
//! `refresh` are audited writes (none invokes a model).

mod ack;
mod block;
mod forget;
mod refresh;
mod restore;
pub(crate) mod rule;
mod show;
#[cfg(test)]
mod tests;
mod verb;
mod window;
mod writer;

use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line};
use crate::runtime::error::CommandError;
use crate::runtime::{Ctx, PortError};
use crate::store::NowItem;
use crate::{AuthorName, MemoryShown, Provider, SessionId};

pub use block::{is_empty, text, warnings};
pub use refresh::{
    ApplyRefreshOutcome, ApplyRefreshRequest, Basis, PreparedProfileInputs, PreparedRefresh,
    ProfileInputs, REFRESH_SESSIONS, REFRESH_SUMMARY_CHARS, REFRESH_VERBATIM_CHARS,
    REFRESH_VERBATIM_SESSIONS, RefreshCursor, RefreshWritten, masked_parse_error,
};
pub use rule::check_sensitive_drafts;
#[cfg(test)]
pub(crate) use rule::named;
pub(crate) use rule::{ElementKind, Guard, MAX_PER_PASS, check, drafts, route_next};
pub use show::Shown;
pub use window::{WindowMemory, plan_window};
pub use writer::{
    Caller, NotNow, PROFILE_EVERY, PROFILE_RETRY, Words, WriterTurn, due, refused, since, stands,
};

#[cfg(any(test, feature = "test-support"))]
pub use verb::MemoryVerbs;
#[cfg(any(test, feature = "test-support"))]
pub use window::WindowMemoryTestWrites;

/// A `memory` command.
pub enum Command {
    /// `memory show`: profile revision `revision` when given, else the
    /// item `id` when given, else the block.
    Show {
        /// The profile revision.
        revision: Option<i64>,
        /// The item.
        id: Option<String>,
    },
    /// `memory ack`.
    Ack {
        /// The `now` item.
        id: String,
        /// The session that raised it: an id or unique prefix.
        session: SessionId,
        /// The agent acknowledging it.
        author: AuthorName,
        /// The provider whose transcripts resolve the session.
        provider: Provider,
    },
    /// `memory forget`.
    Forget {
        /// The item.
        id: String,
        /// The agent forgetting it.
        author: AuthorName,
        /// Whether `--confirm` was given.
        confirm: bool,
    },
    /// `memory restore`.
    Restore {
        /// The profile revision.
        revision: i64,
    },
    /// `memory refresh`: runs the deterministic part (replays any open
    /// `memory_journal` and archives legacy format-24 items), succeeds when
    /// nothing is new, and directs the caller to `orbit run job
    /// scribe-memory-refresh` when a model rebuild is needed.
    Refresh,
    /// `memory prepare` / `scribe.memory-refresh-prepare`: replays any open
    /// `memory_journal` and returns bounded inputs and optimistic [`Basis`].
    Prepare {
        /// Who runs it: the plugin's routine has nothing to do once a
        /// provider's summary switch has been set, and Scribe's own worker
        /// only prepares a request it may send.
        by: Caller,
    },
    /// `memory apply` / `scribe.memory-refresh-apply`: verifies and commits a
    /// supplied `ProfileAnswer` against its prepared [`Basis`].
    Apply {
        /// The prepared basis/cursor/stems and unchecked answer.
        request: Box<ApplyRefreshRequest>,
        /// Who runs it. The plugin's routine names no subject in its
        /// audit lines, as it always has, and is refused once a provider's
        /// summary switch has been set; Scribe's own worker is refused once
        /// its turn no longer stands.
        by: Caller,
    },
}

impl Command {
    /// What the audit log records for this command, or `None` when it is
    /// not audited: a read writes nothing, not even an audit line (STD-01
    /// R31). Exhaustive, so a new command cannot compile without deciding
    /// (STD-02 R27).
    #[must_use]
    pub fn audit(&self) -> Option<AuditMeta> {
        let command = match self {
            Self::Show { .. } => return None,
            Self::Ack { .. } => "memory ack",
            Self::Forget { .. } => "memory forget",
            Self::Restore { .. } => "memory restore",
            Self::Refresh | Self::Prepare { .. } | Self::Apply { .. } => "memory refresh",
        };
        // `refresh` is stepwise: its prepare commits the journal replay and
        // format-24 archive in their own write, so the `NeedsOrbit` hand-off
        // that follows does not roll them back.
        Some(AuditMeta {
            command,
            mode: match self {
                Self::Refresh | Self::Prepare { .. } => crate::runtime::audit::Mode::Stepwise,
                Self::Forget { .. } => crate::runtime::audit::Mode::Single,
                Self::Ack { .. }
                | Self::Restore { .. }
                | Self::Apply { .. }
                | Self::Show { .. } => crate::runtime::audit::Mode::Items,
            },
        })
    }

    /// The record and agent this command names, resolved before it runs so
    /// a refusal is attributable too. Exhaustive like [`Command::audit`].
    #[must_use]
    pub fn subject(&self, ctx: &Context) -> AuditSubject {
        let of = |id: &str, author: &AuthorName| AuditSubject {
            target: ctx
                .store()
                .read()
                .memory()
                .file(id)
                .ok()
                .map(|shown| format!("memory:{}", shown_id(&shown))),
            author: Some(author.as_str().to_owned()),
        };
        match self {
            Self::Show { .. }
            | Self::Prepare { .. }
            | Self::Apply {
                by: Caller::Routine,
                ..
            } => AuditSubject::default(),
            Self::Ack { id, author, .. } | Self::Forget { id, author, .. } => of(id, author),
            Self::Restore { .. }
            | Self::Refresh
            | Self::Apply {
                by: Caller::Hand | Caller::Worker(_),
                ..
            } => AuditSubject {
                target: Some(String::from("memory:profile")),
                author: None,
            },
        }
    }
}

/// What a `memory` command returns.
pub enum Outcome {
    /// What `show` read.
    Show(Box<Shown>),
    /// The item, and whether this changed it.
    Acked(Box<NowItem>, bool),
    /// The item forgotten.
    Forgotten(Box<MemoryShown>),
    /// The profile as it now is, and whether this wrote a revision.
    Restored(Box<MemoryShown>, bool),
    /// Deterministic `memory refresh` found nothing new.
    RefreshedNothingNew,
    /// Prepared refresh inputs and basis.
    Prepared(Box<PreparedRefresh>),
    /// Why Scribe's own worker writes no profile now.
    NotNow(NotNow),
    /// Result of `memory apply`.
    Applied(Box<ApplyRefreshOutcome>),
}

impl From<refresh::Prepared> for Outcome {
    fn from(prepared: refresh::Prepared) -> Self {
        match prepared {
            refresh::Prepared::Request(request) => Self::Prepared(request),
            refresh::Prepared::NotNow(not_now) => Self::NotNow(not_now),
        }
    }
}

/// A write names its item (`memory:<id>`) or the profile when it changed
/// it, and writes no line when it did not.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        let item = |shown: &MemoryShown| Some(format!("memory:{}", shown_id(shown)));
        match self {
            Self::Show(shown) => match &**shown {
                Shown::Item(shown) => vec![Line::success(item(shown))],
                Shown::Revision(_) | Shown::Block(..) => vec![Line::success(None)],
            },
            Self::Acked(now, changed) => {
                Line::written(Some(format!("memory:{}", now.stem)), *changed)
            }
            Self::Forgotten(shown) => vec![Line::success(item(shown))],
            Self::Restored(shown, written) => Line::written(item(shown), *written),
            Self::RefreshedNothingNew | Self::Prepared(_) | Self::NotNow(_) => Vec::new(),
            Self::Applied(outcome) => match &**outcome {
                ApplyRefreshOutcome::Written(_) => {
                    Line::written(Some(String::from("memory:profile")), true)
                }
                ApplyRefreshOutcome::Retry { .. } => Vec::new(),
            },
        }
    }
}

/// Why a `scribe memory` write did not run.
#[derive(Debug)]
pub enum Error<E> {
    /// A store error or refusal.
    Core(crate::Error),
    /// A port failed.
    Port(E),
    /// `forget` without `--confirm`: the item it would forget.
    ConfirmRequired(Box<MemoryShown>),
    /// `memory refresh` found new material that needs an Orbit job or
    /// interactive `prepare`/`apply`.
    NeedsOrbit {
        /// New sessions since the cursor.
        sessions: usize,
        /// Whether the user edited `memory/profile.md`.
        corrections: bool,
        /// Passed `now` items to settle.
        passed: usize,
        /// Whether a provider's summary switch has been set: Orbit's job
        /// then writes no profile, so it is not named.
        switched: bool,
    },
}

impl<E> From<crate::Error> for Error<E> {
    fn from(err: crate::Error) -> Self {
        Self::Core(err)
    }
}

/// `scribe memory`'s errors, each the variant it was before the flow moved.
impl From<Error<crate::runtime::error::CommandError>> for crate::runtime::error::CommandError {
    fn from(err: Error<crate::runtime::error::CommandError>) -> Self {
        match err {
            Error::Core(source) => Self::Core(source),
            Error::Port(error) => error,
            Error::ConfirmRequired(shown) => Self::ForgetConfirmRequired(shown_id(&shown)),
            Error::NeedsOrbit {
                sessions,
                corrections,
                passed,
                switched,
            } => {
                let mut pending = Vec::new();
                if sessions > 0 {
                    pending.push(format!("{sessions} session(s)"));
                }
                if corrections {
                    pending.push(String::from("profile edits"));
                }
                if passed > 0 {
                    pending.push(format!("{passed} passed now item(s)"));
                }
                let how = if switched {
                    "summaries were switched, so Orbit's job no longer writes the profile; \
                     use `scribe memory prepare --json` and `scribe memory apply`"
                } else {
                    "run `orbit run job scribe-memory-refresh`, or use `scribe memory prepare --json` and `scribe memory apply`"
                };
                Self::Usage(format!(
                    "memory refresh needs a model run ({}); {how}",
                    pending.join(", ")
                ))
            }
        }
    }
}

/// Dispatch the command through the kit with its declared audit policy.
///
/// # Errors
///
/// [`Error`]: a refusal, the config, the redactor, or the store.
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError> {
    enum Ready {
        Prepared(refresh::Prepared),
        Due(Box<refresh::ProfileInputs>),
    }
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    execute(ctx, audit, |handle| {
        if matches!(command, Command::Refresh)
            && ctx.provider() == Provider::Antigravity
            && ctx
                .store()
                .read()
                .sessions()
                .summaries(Provider::Antigravity)?
                .position
                == crate::session::Summaries::NeverSet
        {
            return Err(CommandError::Usage(
                crate::runtime::error::ANTIGRAVITY_ORBIT_JOBS.to_owned(),
            ));
        }
        if matches!(command, Command::Prepare { .. } | Command::Refresh) {
            let ((ready, batch), cleanup) = ctx.store().transaction_and_cleanup(|| {
                // `memory refresh` only counts what is due and sends nothing,
                // so only `memory prepare` builds the masked model inputs.
                let ready = if let Command::Prepare { by } = command {
                    Ready::Prepared(refresh::prepare(&ctx.core(), by)?)
                } else {
                    Ready::Due(Box::new(refresh::due(&ctx.core())?))
                };
                let batch = if ctx.store().pending_recovery() {
                    Some(handle.admit([cw_app::Item::wrote(None)])?)
                } else {
                    None
                };
                Ok::<_, CommandError>((ready, batch))
            })?;
            if let Some(batch) = batch {
                batch.committed();
            }
            cleanup?;
            return match ready {
                Ready::Prepared(prepared) => Ok(prepared.into()),
                Ready::Due(due) => {
                    refresh::check_deterministic(&ctx.core(), &due)?;
                    Ok(Outcome::RefreshedNothingNew)
                }
            };
        }
        Ok(run(&ctx.core(), command)?)
    })
}

/// Run `command` against `ctx`: dispatch only.
pub(crate) fn run<E: PortError>(ctx: &Ctx<'_, E>, command: Command) -> Result<Outcome, Error<E>> {
    Ok(match command {
        Command::Show { revision, id } => {
            Outcome::Show(Box::new(show::show(ctx, revision, id.as_deref())?))
        }
        Command::Ack {
            id,
            session,
            author,
            provider,
        } => {
            let (item, changed) = ack::ack(ctx, &id, &session, author, provider)?;
            Outcome::Acked(Box::new(item), changed)
        }
        Command::Forget {
            id,
            author,
            confirm,
        } => Outcome::Forgotten(Box::new(forget::forget(ctx, &id, author, confirm)?)),
        Command::Restore { revision } => {
            let (shown, written) = restore::restore(ctx, revision)?;
            Outcome::Restored(Box::new(shown), written)
        }
        Command::Refresh => {
            refresh::refresh_deterministic(ctx)?;
            Outcome::RefreshedNothingNew
        }
        Command::Prepare { by } => refresh::prepare(ctx, by)?.into(),
        Command::Apply { request, by } => {
            Outcome::Applied(Box::new(refresh::apply(ctx, &request, by)?))
        }
    })
}

/// The id `memory show` prints for an item: `profile`, or a now item's or
/// milestone's stem.
fn shown_id(shown: &MemoryShown) -> String {
    match shown {
        MemoryShown::Profile(_) => String::from("profile"),
        MemoryShown::Now(item) => item.stem.to_string(),
        MemoryShown::Milestone(milestone) => milestone.stem.to_string(),
        MemoryShown::Archived(row) => row.item.clone(),
    }
}
