//! The `work` app: Scribe's own provider runs, without Orbit
//! (docs/design/worker/2_design.md §3–§5). Each run is confined
//! (`confine.rs`), supervised and capped (`call.rs`), and signed in with
//! Scribe's own sign-in, never the user's.
//!
//! The check behind `scribe status --check` makes one small confined run
//! with an invented request, to show that the sign-in, the sandbox and the
//! provider work together on this machine. It writes nothing to the store
//! and calls no other app.
//!
//! `summaries on` and `summaries off` set a provider's summary switch
//! (§9): whether Scribe's own runs summarise that provider's chats, or
//! nobody does.

mod call;
mod confine;
#[cfg(test)]
mod tests;

use serde::Serialize;

use crate::Provider;
use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line, Mode};
use crate::runtime::error::CommandError;
use crate::session::Summaries;
use crate::store::{Error as StoreError, SignIn, SignInFile};

/// The request the check sends. Invented text: it holds nothing of the
/// user's.
const CHECK_REQUEST: &[u8] = b"Reply with the single word: ready\n";

/// A `work` command.
pub enum Command {
    /// `status --check`: make one small confined run and report each part.
    Check,
    /// `summaries on` or `summaries off`: set `provider`'s summary switch.
    Summaries {
        /// The provider whose chats the switch is for.
        provider: Provider,
        /// On: Scribe's own runs summarise them. Off: nobody does.
        on: bool,
    },
}

impl Command {
    /// What the audit log records for this command: nothing for the check,
    /// which writes nothing (STD-01 R31), and one line for a switch that
    /// changed. Exhaustive, so a new command cannot compile without deciding
    /// (STD-02 R27).
    #[must_use]
    pub fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Check => None,
            Self::Summaries { on: true, .. } => Some(AuditMeta {
                command: "summaries on",
                mode: Mode::Items,
            }),
            Self::Summaries { on: false, .. } => Some(AuditMeta {
                command: "summaries off",
                mode: Mode::Items,
            }),
        }
    }

    /// The record this command names: the provider of a switch.
    #[must_use]
    pub fn subject(&self, _ctx: &Context) -> AuditSubject {
        match self {
            Self::Check => AuditSubject::default(),
            Self::Summaries { provider, .. } => AuditSubject {
                target: Some(provider.as_str().to_owned()),
                author: None,
            },
        }
    }
}

/// Where a provider's summary switch stands after `summaries on` or `off`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Switched {
    /// The provider.
    pub provider: &'static str,
    /// `on` or `off`.
    pub summaries: &'static str,
    /// Whether this command changed it.
    pub changed: bool,
}

/// One part of the check: in order when `code` is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Part {
    /// The stable code of what is wrong, or `None`.
    pub code: Option<&'static str>,
    /// What was found, in a sentence. Never the sign-in itself.
    pub detail: Option<String>,
    /// The command or step that fixes it.
    pub fix: Option<String>,
}

impl Part {
    fn wrong(code: &'static str, detail: impl Into<String>, fix: Option<String>) -> Self {
        Self {
            code: Some(code),
            detail: Some(detail.into()),
            fix,
        }
    }

    /// Whether this part is in order.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.code.is_none()
    }
}

/// What `status --check` found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    /// Scribe's own sign-in for the provider.
    pub sign_in: Part,
    /// Whether this machine can confine a run.
    pub sandbox: Part,
    /// The provider's program.
    pub provider: Part,
    /// The run itself: `not_run` when an earlier part is not in order.
    pub answer: Part,
}

/// What a `work` command returns.
pub enum Outcome {
    /// What the check found.
    Checked(Box<Check>),
    /// Where the switch stands now.
    Switched(Switched),
}

/// The check writes nothing, so it has no line. A switch names its provider
/// when it changed, and writes no line when it did not.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        match self {
            Self::Checked(_) => vec![Line::success(None)],
            Self::Switched(switched) => {
                Line::written(Some(switched.provider.to_owned()), switched.changed)
            }
        }
    }
}

/// Dispatch the command through the kit with its declared audit policy.
///
/// # Errors
///
/// The store's errors when its root cannot be read. What the check finds
/// wrong is in the [`Check`], not an error.
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError> {
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    execute(ctx, audit, |_handle| {
        Ok(match command {
            Command::Check => Outcome::Checked(Box::new(check(ctx))),
            Command::Summaries { provider, on } => Outcome::Switched(switch(ctx, provider, on)?),
        })
    })
}

/// Where `provider`'s summary switch stands, as `summaries on` and `off`
/// report it: `on`, or `off` for a switch that is off or was never set. An
/// unreadable store reads as `off`; the command that writes reports it.
#[must_use]
pub fn summaries(ctx: &Context, provider: Provider) -> &'static str {
    match ctx.store().read().sessions().summaries(provider) {
        Ok(switch) if switch.position == Summaries::On => "on",
        Ok(_) | Err(_) => "off",
    }
}

/// Set `provider`'s summary switch. Only Claude Code can be turned on: no
/// other provider has a run of Scribe's own yet. Any provider can be turned
/// off, which also ends Orbit's turn for it.
fn switch(ctx: &Context, provider: Provider, on: bool) -> Result<Switched, CommandError> {
    if on && provider != Provider::ClaudeCode {
        return Err(CommandError::Usage(format!(
            "summaries are not available for {provider} yet; nothing changed"
        )));
    }
    let core = ctx.core();
    let now = core.clock.now();
    let (before, after) = core.store.write(|tx| -> crate::Result<_> {
        let sessions = tx.sessions();
        let before = sessions.summaries_now(provider)?;
        Ok((before, sessions.set_summaries(provider, on, now)?))
    })?;
    Ok(Switched {
        provider: provider.as_str(),
        summaries: match after.position {
            Summaries::On => "on",
            Summaries::Off | Summaries::NeverSet => "off",
        },
        changed: before != after,
    })
}

fn check(ctx: &Context) -> Check {
    let (sign_in, token) = sign_in(ctx);
    let sandbox = match confine::probe() {
        Ok(()) => Part::default(),
        Err(unavailable) => Part::wrong("sandbox_unavailable", unavailable.0, None),
    };
    let program = ctx.provider_program("claude");
    let provider = match &program {
        Some(_) => Part::default(),
        None => Part::wrong(
            "provider_missing",
            "no `claude` program is on PATH",
            Some(String::from("install Claude Code, then run this again")),
        ),
    };
    let answer = match (token, program) {
        (Some(token), Some(program)) if sandbox.ok() => {
            let request = call::Request {
                program: &program,
                sign_in: &token,
                stdin: CHECK_REQUEST,
                deadline: call::DEADLINE,
                cap: call::ANSWER_CAP,
            };
            match call::call(ctx, &request) {
                Ok(answer) => Part {
                    code: None,
                    detail: Some(format!("the provider answered ({} bytes)", answer.len())),
                    fix: None,
                },
                Err(failed) => Part::wrong(failed.code(), failed.detail(&request), None),
            }
        }
        _ => Part::wrong(
            "not_run",
            "no run was made, because a part above is not in order",
            None,
        ),
    };
    Check {
        sign_in,
        sandbox,
        provider,
        answer,
    }
}

/// The state of the Claude Code sign-in, and the sign-in when it is usable.
fn sign_in(ctx: &Context) -> (Part, Option<SignIn>) {
    let path = ctx.store().claude_sign_in_path();
    let again = format!(
        "remove {} and save the token of `claude setup-token` there again",
        path.display()
    );
    match ctx.store().claude_sign_in() {
        Ok(SignInFile::Ready(token)) => (Part::default(), Some(token)),
        Ok(SignInFile::Missing) => (
            Part::wrong(
                "signin_missing",
                format!("{} does not exist", path.display()),
                Some(format!(
                    "run `claude setup-token` and save its token in {}, mode 600, in a folder of mode 700",
                    path.display()
                )),
            ),
            None,
        ),
        Ok(SignInFile::Empty) => (
            Part::wrong(
                "signin_empty",
                format!("{} is empty", path.display()),
                Some(again),
            ),
            None,
        ),
        Ok(SignInFile::NotOneLine) => (
            Part::wrong(
                "signin_malformed",
                format!("{} is not one line of text", path.display()),
                Some(again),
            ),
            None,
        ),
        Err(error) => {
            let (code, fix) = match error.code() {
                "store_permissions" => ("signin_permissions", loosened(&error)),
                "store_symlink" => ("signin_link", Some(again)),
                "store_foreign_owner" => ("signin_owner", Some(again)),
                "store_not_regular" => ("signin_not_regular", Some(again)),
                _ => ("signin_unreadable", None),
            };
            (Part::wrong(code, error.to_string(), fix), None)
        }
    }
}

/// The command that closes what `error` found open to other users.
fn loosened(error: &StoreError) -> Option<String> {
    if let StoreError::Permissions { path, fix, .. } = error {
        Some(format!("chmod {fix} {}", path.display()))
    } else {
        None
    }
}
