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
//!
//! `scribe work` is one worker (`run.rs`): it summarises the Claude Code
//! chats that are due, through the session app's own `prepare` and `apply`,
//! and ends. A watcher (`watch.rs`) ends it at its deadline, or when the
//! switch changes during a call.

mod call;
mod confine;
mod prompt;
mod run;
#[cfg(test)]
mod tests;
mod watch;

use serde::Serialize;
use serde_json::Value;
use std::cell::OnceCell;
use std::path::PathBuf;
use std::time::Duration;
use time::OffsetDateTime;

use crate::Provider;
use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line, Mode};
use crate::runtime::error::CommandError;
use crate::session::Summaries;
use crate::store::{Error as StoreError, MIN_SECRET_CHARS, SignIn, SignInFile, WorkerTurn};

pub use call::Failed;
pub use run::{Ask, DAILY_LIMIT, DEADLINE, Host, Report, START_BY, WINDOWS, run_with};

/// The request the check sends. Invented text: it holds nothing of the
/// user's.
const CHECK_REQUEST: &[u8] = b"Answer with the single word: ready\n";

/// The form the check's answer takes: the same flags carry it as carry a
/// summary's, so the check shows that they work.
const CHECK_SCHEMA: &str = concat!(
    r#"{"type":"object","properties":{"answer":{"type":"string"}},"#,
    r#""required":["answer"],"additionalProperties":false}"#
);

/// How long the removal after `summaries off` waits for a worker that the
/// switch ends: its watcher looks every two seconds, and stopping its
/// provider takes up to three more.
const OFF_WAIT: Duration = Duration::from_secs(10);

/// The provider's program, by the name it has on `PATH`.
const CLAUDE: &str = "claude";

/// What is found when no provider program is on `PATH`.
const NO_PROGRAM: &str = "no `claude` program is on PATH";

/// The provider's program and the sign-in, or the code and detail of what
/// is not in order.
type Tools = Result<(PathBuf, SignIn), (&'static str, String)>;

/// This machine, as a worker's [`Host`]: the real clock, and confined calls
/// with Scribe's own sign-in.
struct Machine<'a> {
    calling: &'a watch::Calling,
    /// Read once.
    sign_in: OnceCell<(Part, Option<SignIn>)>,
    /// Found once.
    tools: OnceCell<Tools>,
}

impl Machine<'_> {
    /// The sign-in file's state, and the sign-in when it is usable.
    fn token(&self, ctx: &Context) -> &(Part, Option<SignIn>) {
        self.sign_in.get_or_init(|| sign_in(ctx))
    }

    fn tools(&self, ctx: &Context) -> Result<&(PathBuf, SignIn), Failed> {
        self.tools
            .get_or_init(|| {
                let (part, token) = self.token(ctx).clone();
                let Some(token) = token else {
                    return Err((
                        part.code.unwrap_or("signin_unreadable"),
                        part.detail.unwrap_or_default(),
                    ));
                };
                confine::ready(ctx)
                    .map_err(|unavailable| ("sandbox_unavailable", unavailable.whole()))?;
                let program = ctx
                    .provider_program(CLAUDE)
                    .ok_or_else(|| ("provider_missing", String::from(NO_PROGRAM)))?;
                Ok((program, token))
            })
            .as_ref()
            .map_err(|(code, detail)| Failed::NotReady {
                code,
                detail: detail.clone(),
            })
    }
}

impl Host for Machine<'_> {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }

    fn daily_limit(&self) -> u32 {
        DAILY_LIMIT
    }

    fn ready(&self, ctx: &Context) -> Result<(), Failed> {
        let (program, _) = self.tools(ctx)?;
        call::rehearse(ctx, program, self.now())
    }

    fn mask_sign_in(&self, ctx: &Context) {
        if let Some(sign_in) = &self.token(ctx).1 {
            ctx.mask_also(call::CLAUDE_TOKEN, sign_in);
        }
    }

    fn call(&self, ctx: &Context, ask: &Ask<'_>) -> Result<Value, Failed> {
        let (program, token) = self.tools(ctx)?;
        let request = call::Request {
            program,
            sign_in: token,
            stdin: ask.text,
            schema: ask.schema,
            deadline: call::DEADLINE,
            cap: call::ANSWER_CAP,
            worker: Some(self.now()),
        };
        self.calling.began(ask.changes);
        let answer = call::call(ctx, &request);
        self.calling.ended();
        answer
    }
}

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
    /// `on`, `off`, or `never_set` for a switch nobody has set: there
    /// Orbit's plugin, where installed, still summarises.
    pub summaries: &'static str,
    /// Whether this command changed it.
    pub changed: bool,
    /// Whether this command ended the pause after a refused sign-in: only
    /// `summaries on` does, and the next worker then calls again.
    pub pause_ended: bool,
}

/// One part of the check: in order when `code` is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Part {
    /// The stable code of what is wrong, or `None`.
    pub code: Option<&'static str>,
    /// What was found, in a sentence. Never the sign-in itself.
    pub detail: Option<String>,
    /// The command or step that fixes it, where Scribe knows one
    /// (docs/design/worker/2_design.md §7).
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
/// when it changed or ended a pause, and writes no line when it did
/// neither.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        match self {
            Self::Checked(_) => vec![Line::success(None)],
            Self::Switched(switched) => Line::written(
                Some(switched.provider.to_owned()),
                switched.changed || switched.pause_ended,
            ),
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

/// Run one worker on this machine: summarise the Claude Code chats that are
/// due, within the worker's limits, and return what it did. `warn` says on
/// stderr why a worker is stopped from outside its own steps: at its
/// deadline, or when the summary switch changes during a call. Such a
/// worker ends by the stop signal and returns nothing.
///
/// # Errors
///
/// As [`run_with`].
pub fn run(ctx: &Context, warn: &(dyn Fn(&str) + Sync)) -> Result<Report, CommandError> {
    let calling = watch::Calling::new();
    let watch = watch::Watch {
        root: ctx.store().root().to_path_buf(),
        provider: Provider::ClaudeCode,
        began: OffsetDateTime::now_utc(),
        calling: &calling,
        warn,
    };
    let machine = Machine {
        calling: &calling,
        sign_in: OnceCell::new(),
        tools: OnceCell::new(),
    };
    let (done, ended) = std::sync::mpsc::sync_channel::<()>(1);
    std::thread::scope(|scope| {
        scope.spawn(move || watch.run(&ended));
        let report = run_with(ctx, &machine);
        drop(done);
        report
    })
}

/// Whether the store holds a summary of one of `provider`'s chats. The
/// store does not say who wrote one, so this cannot tell Orbit's plugin
/// from Scribe's own worker.
///
/// # Errors
///
/// A store read error.
pub fn summarised(ctx: &Context, provider: Provider) -> Result<bool, CommandError> {
    let loaded = ctx.store().read().sessions().loaded()?;
    Ok(loaded.records.iter().any(|record| {
        !record.summary.trim().is_empty() && record.provider.as_str() == provider.as_str()
    }))
}

/// Where `provider`'s summary switch stands, as it is shown: `on`, `off`
/// or `never_set`. Never set is not off: there Orbit's plugin, where it is
/// installed, still summarises.
///
/// # Errors
///
/// The store's read errors: a store that cannot be read is not reported as
/// off.
pub fn summaries(ctx: &Context, provider: Provider) -> Result<&'static str, CommandError> {
    let switch = ctx.store().read().sessions().summaries(provider)?;
    Ok(shown(switch.position))
}

/// A position of the switch, as it is shown.
pub(super) const fn shown(position: Summaries) -> &'static str {
    match position {
        Summaries::On => "on",
        Summaries::Off => "off",
        Summaries::NeverSet => "never_set",
    }
}

/// Whether Scribe can summarise `provider`'s chats with a run of its own.
#[must_use]
pub const fn available(provider: Provider) -> bool {
    crate::app::session::Writer::has_own_run(provider)
}

/// Set `provider`'s summary switch. Only Claude Code can be turned on: no
/// other provider has a run of Scribe's own yet. Any provider can be turned
/// off, which also ends Orbit's turn for it. Turning it on, also where it
/// is on already, ends the pause after a refused sign-in (§4): it is the
/// user's own word to try again. Turning it off leaves a pause as it is.
fn switch(ctx: &Context, provider: Provider, on: bool) -> Result<Switched, CommandError> {
    if on && !available(provider) {
        return Err(CommandError::Usage(format!(
            "summaries are not available for {provider} yet; nothing changed"
        )));
    }
    let core = ctx.core();
    let now = core.clock.now();
    let (before, after, pause_ended) = core.store.write(|tx| -> crate::Result<_> {
        let sessions = tx.sessions();
        let before = sessions.summaries_now(provider)?;
        let after = sessions.set_summaries(provider, on, now)?;
        // A refusal is removed either way, but it ends a pause only while
        // the file it refused is still in place: a file replaced or removed
        // since ended the pause already (§4).
        let pause_ended = on && {
            let refused = sessions.forget_sign_in_refusal(provider)?;
            refused.is_some_and(|file| {
                core.store.claude_sign_in_file().as_deref() == Some(file.as_str())
            })
        };
        Ok((before, after, pause_ended))
    })?;
    Ok(Switched {
        provider: provider.as_str(),
        summaries: shown(after.position),
        changed: before != after,
        pause_ended,
    })
}

/// After `summaries off`: remove what a worker's run left in the temporary
/// folder, once no provider's summaries are on, and say whether a folder
/// is left. No later worker comes to do it then, and it is the moment at
/// which the user expects nothing to be left (§4).
///
/// Call it once the command that set the switch has returned: a worker in
/// a call sees the switch only then. That worker is ending, so its lock is
/// waited for a few seconds; with no folder on record nothing is waited
/// for. The free lock proves that no worker of this store runs, so a
/// folder goes whatever its age.
///
/// A folder is left when the lock was not free in time or a folder could
/// not be removed. Nothing here is an error: the switch is set.
#[must_use]
pub fn folder_left_after_off(ctx: &Context) -> bool {
    folder_left_within(ctx, OFF_WAIT)
}

/// [`folder_left_after_off`], with how long the lock is waited for.
fn folder_left_within(ctx: &Context, wait: Duration) -> bool {
    let store = ctx.store();
    match store.workdirs_recorded() {
        Ok(false) => return false,
        Ok(true) => {}
        Err(_) => return true,
    }
    let on = Provider::ALL.into_iter().try_fold(false, |on, provider| {
        let switch = store.read().sessions().summaries(provider)?;
        Ok::<_, StoreError>(on || switch.position == Summaries::On)
    });
    match on {
        // A worker may be in a run, and the next one removes what is left.
        Ok(true) => return false,
        Ok(false) => {}
        Err(_) => return true,
    }
    match store.lock_worker_within(wait) {
        Ok(WorkerTurn::Ours(lock)) => lock
            .remove_left_workdirs(None)
            .map_or(true, |swept| swept.left > 0),
        Ok(WorkerTurn::Taken { .. }) | Err(_) => true,
    }
}

fn check(ctx: &Context) -> Check {
    let (sign_in, token) = sign_in(ctx);
    let sandbox = match confine::ready(ctx) {
        Ok(()) => Part::default(),
        Err(unavailable) => Part::wrong("sandbox_unavailable", unavailable.found, unavailable.fix),
    };
    let program = ctx.provider_program(CLAUDE);
    let provider = match &program {
        Some(_) => Part::default(),
        None => Part::wrong(
            "provider_missing",
            NO_PROGRAM,
            Some(String::from("install Claude Code, then run this again")),
        ),
    };
    let answer = match (token, program) {
        (Some(token), Some(program)) if sandbox.ok() => {
            let request = call::Request {
                program: &program,
                sign_in: &token,
                stdin: CHECK_REQUEST,
                schema: CHECK_SCHEMA,
                deadline: call::DEADLINE,
                cap: call::ANSWER_CAP,
                worker: None,
            };
            match call::call(ctx, &request) {
                Ok(_) => Part {
                    code: None,
                    detail: Some(String::from("the provider answered in the form asked for")),
                    fix: None,
                },
                Err(failed) => Part::wrong(failed.code(), failed.found(), failed.fix(ctx)),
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
    let again = crate::app::session::new_sign_in(&path);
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
        Ok(SignInFile::NotAToken) => (
            Part::wrong(
                "signin_malformed",
                format!(
                    "{} does not hold a token: a token has at least {MIN_SECRET_CHARS} \
                     characters and no quote or backslash",
                    path.display()
                ),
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
            (Part::wrong(code, found_text(&error), fix), None)
        }
    }
}

/// What `error` found, as a sentence and never the step that fixes it: the
/// step is the `fix` (output-contract.md, `status --check`). The text of a
/// permissions or a link error carries its step after what was found, so
/// those are built from the error's fields, and the step is left out.
fn found_text(error: &StoreError) -> String {
    if let StoreError::Permissions { path, mode, .. } = error {
        format!(
            "refusing {}: mode {mode:o} is open to other users",
            path.display()
        )
    } else if let StoreError::Symlink { path } = error {
        format!(
            "refusing {}: it is a symbolic link, and the store uses only regular files",
            path.display()
        )
    } else {
        error.to_string()
    }
}

/// The step that closes what `error` found open to other users, in the
/// kit's own words: a `chmod` that can be pasted into a shell, with the
/// path as one quoted word, or, for a path no command can name, what to
/// do by hand.
fn loosened(error: &StoreError) -> Option<String> {
    let StoreError::Permissions { .. } = error else {
        return None;
    };
    // The error's text is the kit's: what was found, then the remedy.
    let text = error.to_string();
    let remedy = text.strip_prefix(&format!("{}; ", found_text(error)))?;
    Some(
        remedy
            .strip_prefix("fix with: ")
            .unwrap_or(remedy)
            .to_owned(),
    )
}
