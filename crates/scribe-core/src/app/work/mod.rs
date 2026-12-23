//! The `work` app: Scribe's own provider runs, without Orbit
//! (docs/design/worker/2_design.md §3–§5). Each run is confined
//! (`confine.rs`), supervised and capped (`call.rs`), and signed in with
//! Scribe's own sign-in, never the user's.
//!
//! So far it has one command, the check behind `scribe status --check`: one
//! small confined run with an invented request, to show that the sign-in,
//! the sandbox and the provider work together on this machine. It writes
//! nothing to the store and calls no other app.

mod call;
mod confine;
#[cfg(test)]
mod tests;

use serde::Serialize;

use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line};
use crate::runtime::error::CommandError;
use crate::store::{Error as StoreError, SignIn, SignInFile};

/// The request the check sends. Invented text: it holds nothing of the
/// user's.
const CHECK_REQUEST: &[u8] = b"Reply with the single word: ready\n";

/// A `work` command.
pub enum Command {
    /// `status --check`: make one small confined run and report each part.
    Check,
}

impl Command {
    /// What the audit log records for this command: nothing, because the
    /// check writes nothing (STD-01 R31). Exhaustive, so a new command
    /// cannot compile without deciding (STD-02 R27).
    #[must_use]
    pub fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::Check => None,
        }
    }

    /// The record and agent this command names: none.
    #[must_use]
    pub fn subject(&self, _ctx: &Context) -> AuditSubject {
        AuditSubject::default()
    }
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
}

/// The check writes nothing, so it has no line.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        match self {
            Self::Checked(_) => vec![Line::success(None)],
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
        })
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
