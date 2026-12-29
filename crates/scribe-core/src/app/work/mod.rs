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
//! `summary refresh` writes and loads the timer's job again where the one
//! installed is not this scribe's own: `scribe update` runs it with the new
//! binary (§2).
//!
//! `summary on` and `summary off` set a provider's summary switch
//! (§9): whether Scribe's own runs summarise that provider's chats, or
//! nobody does.
//!
//! `scribe summary run` is one worker (`run.rs`): it summarises the Claude Code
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
use std::path::{Path, PathBuf};
use std::time::Duration;
use time::OffsetDateTime;

use crate::Provider;
use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line, Mode};
use crate::runtime::error::CommandError;
use crate::session::{Summaries, WorkerSetup};
use crate::store::{Error as StoreError, SignIn, WorkerTurn};

pub use crate::app::session::{NOT_CANCELLED, SignInFault, TimerState, Typed};
pub use crate::session::ProfileWriter;
pub use call::Failed;
pub use run::{Ask, DAILY_LIMIT, DEADLINE, Host, Report, START_BY, WINDOWS, run_with};

/// The code of a sign-in file that `summary off --forget-sign-in` could
/// not remove.
pub const SIGN_IN_LEFT: &str = "signin_not_removed";

/// The request the check sends. Invented text: it holds nothing of the
/// user's.
const CHECK_REQUEST: &[u8] = b"Answer with the single word: ready\n";

/// The form the check's answer takes: the same flags carry it as carry a
/// summary's, so the check shows that they work.
const CHECK_SCHEMA: &str = concat!(
    r#"{"type":"object","properties":{"answer":{"type":"string"}},"#,
    r#""required":["answer"],"additionalProperties":false}"#
);

/// How long the removal after `summary off` waits for a worker that the
/// switch ends: its watcher looks every two seconds, and stopping its
/// provider takes up to three more.
const OFF_WAIT: Duration = Duration::from_secs(10);

/// The provider's program, by the name it has on `PATH`.
const CLAUDE: &str = "claude";

/// What is found when no provider program is on `PATH`.
const NO_PROGRAM: &str = "no `claude` program is on PATH";

/// The variables whose value `summary on` records for the timer's job,
/// besides the home folder: where the providers keep their chats, and the
/// trust store the host configured. Each names a folder or a file. A
/// proxy's address, which may carry a password, is never recorded.
const RECORDED: &[&str] = &[
    "ANTIGRAVITY_APP_DATA_DIR",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
];

/// The variable a job is told the home folder by.
const HOME: &str = "HOME";

/// Why there is no provider's program to run.
struct Missing {
    /// What was found, in a sentence.
    detail: String,
    /// The step that helps.
    fix: &'static str,
}

impl Missing {
    /// The detail and the fix, in one line.
    fn whole(&self) -> String {
        format!("{}; {}", self.detail, self.fix)
    }
}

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
                let program =
                    program(ctx).map_err(|missing| ("provider_missing", missing.whole()))?;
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

    fn daily_limit(&self, ctx: &Context) -> Result<u32, CommandError> {
        daily_limit(ctx)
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
    /// `summary refresh`: write and load the timer's job again where the
    /// one installed for this store differs from this scribe's own.
    Refresh,
    /// `summary on` or `summary off`: set `provider`'s summary switch.
    Summaries {
        /// The provider whose chats the switch is for.
        provider: Provider,
        /// On: Scribe's own runs summarise them. Off: nobody does.
        on: bool,
        /// Also delete Scribe's own sign-in for the provider, once the
        /// switch is set (docs/design/worker/2_design.md §4).
        forget_sign_in: bool,
        /// What the user pasted at the prompt of `summary on`, to be
        /// saved as Scribe's own sign-in before the switch is set (§4).
        sign_in: Option<Typed>,
    },
    /// `summary profile`: the user's answer to who writes the profile
    /// (docs/design/worker/2_design.md §6).
    Profile {
        /// The provider whose run of Scribe's own writes it, or nobody.
        writer: ProfileWriter,
    },
    /// `init` asked the user about `provider`'s summaries, and the answer
    /// was not a yes: keep that, so that it asks once
    /// (docs/design/worker/2_design.md §6).
    AskedAtInit {
        /// The provider whose chats the question was about.
        provider: Provider,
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
            // Admits its line itself, and only where it will write.
            Self::Refresh => Some(AuditMeta {
                command: "summary refresh",
                mode: Mode::Stepwise,
            }),
            Self::Summaries { on: true, .. } => Some(AuditMeta {
                command: "summaries on",
                mode: Mode::Items,
            }),
            Self::Summaries { on: false, .. } => Some(AuditMeta {
                command: "summaries off",
                mode: Mode::Items,
            }),
            Self::Profile { .. } => Some(AuditMeta {
                command: "summaries profile",
                mode: Mode::Items,
            }),
            Self::AskedAtInit { .. } => Some(AuditMeta {
                command: "summaries asked",
                mode: Mode::Items,
            }),
        }
    }

    /// The record this command names: the provider of a switch or of init's
    /// question, or the writer chosen for the profile.
    #[must_use]
    pub fn subject(&self, _ctx: &Context) -> AuditSubject {
        match self {
            Self::Check | Self::Refresh => AuditSubject::default(),
            Self::Summaries { provider, .. } | Self::AskedAtInit { provider } => AuditSubject {
                target: Some(provider.as_str().to_owned()),
                author: None,
            },
            Self::Profile { writer } => AuditSubject {
                target: Some(writer.as_str().to_owned()),
                author: None,
            },
        }
    }
}

/// Who writes the profile after `summary profile`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Chosen {
    /// The writer: `claude-code`, `codex`, or `none` for nobody.
    pub profile: &'static str,
    /// Whether this command changed it.
    pub changed: bool,
    /// Why nothing writes the profile for the chosen provider now, or
    /// `None` when its worker does or nobody was chosen.
    pub detail: Option<String>,
}

/// Where a provider's summary switch stands after `summary on` or `off`.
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
    /// `summary on` does, and the next worker then calls again.
    pub pause_ended: bool,
    /// The job that starts the worker, after this command
    /// (docs/design/worker/2_design.md §2).
    pub timer: TimerState,
    /// What `summary on` found here and recorded for the worker's runs,
    /// or `None` for a command that recorded nothing.
    pub recorded: Option<Recorded>,
    /// The names in `[redact] env` after `summary on`. The timer's
    /// worker has none of them and stores nothing while one is missing.
    pub timer_lacks: Vec<String>,
    /// Whether the job this command loaded stops when the account's last
    /// session on this machine ends: Linux without lingering (§2).
    pub timer_stops_at_logout: bool,
    /// What this command did about Scribe's own sign-in or found of it,
    /// or `None`: `summary off` without `--forget-sign-in`, and
    /// `summary on` with a usable sign-in that it left alone (§4).
    pub sign_in: Option<Box<OwnSignIn>>,
}

/// What `summary on` or `summary off --forget-sign-in` did about
/// Scribe's own sign-in file, or found of it. Nothing of what the file
/// holds or held is in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OwnSignIn {
    /// After `summary on`: `saved` when the token pasted at its prompt
    /// was saved, or `unusable` when there is no usable sign-in and none
    /// was asked for. After `summary off --forget-sign-in`: `removed`;
    /// `none` when there was no file to remove, as for a provider Scribe
    /// keeps no sign-in for; or `left` when the file could not be removed.
    pub state: &'static str,
    /// [`SIGN_IN_LEFT`] for a file that was left; the sign-in's own code
    /// for an unusable one.
    pub code: Option<&'static str>,
    /// What was found, with the file's path.
    pub detail: Option<String>,
    /// The step that removes a file that was left, or that gives Scribe a
    /// usable sign-in.
    pub fix: Option<String>,
}

impl OwnSignIn {
    /// A state that needs no step.
    fn done(state: &'static str) -> Box<Self> {
        Box::new(Self {
            state,
            code: None,
            detail: None,
            fix: None,
        })
    }
}

/// What `summary on` recorded for the worker's runs: paths and names
/// only (§2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Recorded {
    /// The full path of the provider's launcher, or `None` when none is on
    /// `PATH` here.
    pub launcher: Option<String>,
    /// Each variable the timer's job sets, and the path it names.
    pub paths: Vec<RecordedPath>,
}

/// One variable the timer's job sets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RecordedPath {
    /// The variable's name.
    pub name: String,
    /// The folder or file it names.
    pub path: String,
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
    /// Who writes the profile now.
    Chosen(Chosen),
    /// The store keeps that init asked.
    Asked,
    /// What became of the timer's job, or `None` where it was left as it
    /// is.
    Refreshed(Option<TimerState>),
}

/// What a switch does about the timer's job once its own write is
/// committed (§2).
enum Follow {
    /// On: write the job's files and have them loaded.
    Install(crate::app::session::TimerPlan),
    /// Off, and no provider's summaries are on: remove the job.
    Remove,
    /// Off, while another provider's summaries are on: the job stays.
    Leave,
}

impl Follow {
    /// Do it, and say what became of the job. Nothing here can undo the
    /// switch: what could not be done is in the answer.
    fn carry_out(self, ctx: &Context) -> TimerState {
        match self {
            Self::Install(plan) => plan.carry_out(ctx),
            Self::Remove => crate::app::session::timer_remove(ctx),
            Self::Leave => TimerState::read(ctx),
        }
    }
}

/// What a command did inside its own write.
enum Done {
    Checked(Box<Check>),
    /// The switch as it is written, and what follows it.
    Set(Box<Switched>, Follow),
    /// The profile's writer as it is written.
    Chosen(Chosen),
    /// That init asked about a provider's summaries, and whether this
    /// command wrote it.
    Asked(Provider, bool),
    /// What will write the timer's job again, or `None` to leave it.
    Refresh(Option<crate::app::session::TimerPlan>),
}

/// The check writes nothing, so it has no line. A switch names its provider
/// when it changed, ended a pause, or saved or removed the sign-in, and
/// writes no line when it did none of these. A choice of the profile's
/// writer names the writer when it changed, and writes no line when it did
/// not. That init asked names the provider, once. A refresh admits its own
/// line before it writes.
impl Audited for Done {
    fn lines(&self) -> Vec<Line> {
        match self {
            Self::Checked(_) => vec![Line::success(None)],
            Self::Refresh(_) => Vec::new(),
            Self::Set(switched, _) => Line::written(
                Some(switched.provider.to_owned()),
                switched.changed
                    || switched.pause_ended
                    || switched
                        .sign_in
                        .as_ref()
                        .is_some_and(|sign_in| matches!(sign_in.state, "removed" | "saved")),
            ),
            Self::Chosen(chosen) => Line::written(Some(chosen.profile.to_owned()), chosen.changed),
            Self::Asked(provider, written) => {
                Line::written(Some(provider.as_str().to_owned()), *written)
            }
        }
    }
}

/// Dispatch the command through the kit with its declared audit policy.
///
/// A switch is one write, and the command's audit line with it. The
/// timer's job comes after that write is committed, never inside it: the
/// service manager may take its time or fail, and summaries are on or off
/// whatever it does. Off is therefore set before the job is touched, and a
/// worker sees it from then on.
///
/// A refresh writes no store. It finds by reading what it would write,
/// admits its line where there is something, and only then writes the job.
///
/// # Errors
///
/// The store's errors when its root cannot be read. What the check finds
/// wrong is in the [`Check`], not an error.
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError> {
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    let done = execute(ctx, audit, |handle| {
        Ok(match command {
            Command::Check => Done::Checked(Box::new(check(ctx))),
            Command::Refresh => {
                let plan = crate::app::session::refresh_timer_plan(ctx);
                if plan.is_some() {
                    handle.admit([cw_app::Item::wrote(None)])?;
                }
                Done::Refresh(plan)
            }
            Command::Summaries {
                provider,
                on,
                forget_sign_in: forget,
                sign_in,
            } => {
                // Before the switch: a token that is refused or not saved
                // changes nothing.
                let saved = sign_in.is_some();
                if let Some(typed) = sign_in {
                    crate::app::session::save_typed(ctx.store(), typed).map_err(not_saved)?;
                }
                let (mut switched, follow) = switch(ctx, provider, on).map_err(|error| {
                    if saved {
                        CommandError::SignInSaved(Box::new(error))
                    } else {
                        error
                    }
                })?;
                // After the switch's own write: off stands whatever
                // becomes of the file.
                if forget {
                    switched.sign_in = Some(forget_sign_in(ctx, provider));
                } else if saved {
                    switched.sign_in = Some(Box::new(OwnSignIn {
                        detail: Some(format!(
                            "the token is saved in {}",
                            ctx.store().claude_sign_in_path().display()
                        )),
                        ..*OwnSignIn::done("saved")
                    }));
                } else if on && provider == Provider::ClaudeCode {
                    switched.sign_in = unusable_sign_in(ctx);
                }
                Done::Set(Box::new(switched), follow)
            }
            Command::Profile { writer } => Done::Chosen(choose(ctx, writer)?),
            Command::AskedAtInit { provider } => {
                let now = ctx.core().clock.now();
                let written = ctx.core().store.write(|tx| -> crate::Result<_> {
                    tx.sessions().keep_asked_at_init(provider, now)
                })?;
                Done::Asked(provider, written)
            }
        })
    })?;
    Ok(match done {
        Done::Checked(check) => Outcome::Checked(check),
        Done::Set(mut switched, follow) => {
            switched.timer = follow.carry_out(ctx);
            switched.timer_stops_at_logout =
                switched.timer.state == "loaded" && crate::app::session::timer_stops_at_logout();
            Outcome::Switched(*switched)
        }
        Done::Chosen(chosen) => Outcome::Chosen(chosen),
        Done::Asked(..) => Outcome::Asked,
        Done::Refresh(plan) => Outcome::Refreshed(plan.map(|plan| plan.carry_out(ctx))),
    })
}

/// Record the user's answer to who writes the profile. Any of the
/// answers the question offers is recorded, also a provider that has no
/// run of Scribe's own yet or whose summaries are not on: nothing writes
/// the profile for it until it has one, and the answer says so. No other
/// provider ever writes it in its place.
fn choose(ctx: &Context, writer: ProfileWriter) -> Result<Chosen, CommandError> {
    let core = ctx.core();
    let now = core.clock.now();
    let (changed, on) = core.store.write(|tx| -> crate::Result<_> {
        let sessions = tx.sessions();
        let (_, changed) = sessions.choose_profile_writer(writer, now)?;
        let on = match writer {
            ProfileWriter::Provider(provider) => {
                sessions.summaries_now(provider)?.position == Summaries::On
            }
            ProfileWriter::Nobody => false,
        };
        Ok((changed, on))
    })?;
    let detail = match writer {
        ProfileWriter::Provider(provider) if !available(provider) => Some(format!(
            "{provider} has no run of Scribe's own yet: nothing writes the profile until it \
             has one, and the profile stays as it is"
        )),
        ProfileWriter::Provider(provider) if !on => Some(format!(
            "summaries for {provider} are not on: nothing writes the profile until they are, \
             and the profile stays as it is"
        )),
        ProfileWriter::Provider(_) | ProfileWriter::Nobody => None,
    };
    Ok(Chosen {
        profile: writer.as_str(),
        changed,
        detail,
    })
}

/// The error of a pasted token that was refused or not saved: its code,
/// what was found and the step.
fn not_saved(fault: SignInFault) -> CommandError {
    CommandError::SignIn {
        code: fault.code,
        message: match fault.fix {
            Some(fix) => format!("{}; {fix}", fault.detail),
            None => fault.detail,
        },
    }
}

/// What `summary on` says of a sign-in it did not ask for and that is
/// not usable: its code and the step. `None` for a usable one.
fn unusable_sign_in(ctx: &Context) -> Option<Box<OwnSignIn>> {
    let fault = crate::app::session::usable_sign_in(ctx.store()).err()?;
    Some(Box::new(OwnSignIn {
        state: "unusable",
        code: Some(fault.code),
        detail: Some(fault.detail),
        fix: fault.fix,
    }))
}

/// Why `summary on` would ask for the token at its prompt for
/// `provider`, with the file the token is saved as, or `None` where it
/// would not: the sign-in is usable, or its place is not the user's own
/// private file.
///
/// Everything that can refuse `summary on` by reading is read here
/// first, so nobody pastes a token into a command that then refuses: the
/// config, what the worker's runs need, and the timer's plan.
///
/// # Errors
///
/// What would refuse the switch.
pub fn token_to_ask_for(
    ctx: &Context,
    provider: Provider,
) -> Result<Option<(SignInFault, std::path::PathBuf)>, CommandError> {
    if provider != Provider::ClaudeCode || !available(provider) {
        return Ok(None);
    }
    daily_limit(ctx)?;
    let (setup, _) = found(ctx, ctx.core().clock.now())?;
    crate::app::session::timer_plan(ctx, &setup.paths)?;
    Ok(crate::app::session::usable_sign_in(ctx.store())
        .err()
        .filter(crate::app::session::asks_for_token)
        .map(|fault| (fault, ctx.store().claude_sign_in_path())))
}

/// The most calls Scribe's own worker makes in one UTC day: `[summaries]
/// daily_limit` of the store's config, or the default.
///
/// # Errors
///
/// The errors of reading the config, a refused value among them.
pub fn daily_limit(ctx: &Context) -> Result<u32, CommandError> {
    let config = crate::config::load(ctx.store().read().tags().config_text()?)?;
    Ok(config.daily_limit.get())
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

/// Whether `init` asked about `provider`'s summaries before and the answer
/// was not a yes: it does not ask again.
///
/// # Errors
///
/// The store's read errors.
pub fn asked_at_init(ctx: &Context, provider: Provider) -> Result<bool, CommandError> {
    Ok(ctx.store().read().sessions().asked_at_init(provider)?)
}

/// The provider that still reads `off`'s chats once `off`'s own summaries
/// are off: the one the user chose to write the profile, which is written
/// from all recorded chats, while its summaries are on. Without a choice
/// nobody does: the profile is then written only where every text in it is
/// its writer's own (docs/design/worker/2_design.md §6).
///
/// # Errors
///
/// The store's read errors.
pub fn profile_reader(ctx: &Context, off: Provider) -> Result<Option<Provider>, CommandError> {
    let store = ctx.store().read();
    let sessions = store.sessions();
    let Some(ProfileWriter::Provider(writer)) = sessions.profile_turn()?.choice else {
        return Ok(None);
    };
    let reads = writer != off && sessions.summaries(writer)?.position == Summaries::On;
    Ok(reads.then_some(writer))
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
fn switch(ctx: &Context, provider: Provider, on: bool) -> Result<(Switched, Follow), CommandError> {
    if on && !available(provider) {
        return Err(CommandError::Usage(format!(
            "summaries are not available for {provider} yet; nothing changed"
        )));
    }
    let core = ctx.core();
    let now = core.clock.now();
    // What may be done about the job is settled by reading, before the
    // switch is written: a scribe that may not load one changes nothing.
    // Off reads none of this: nothing may stand in its way.
    let found = if on {
        let (setup, lacks) = found(ctx, now)?;
        let plan = crate::app::session::timer_plan(ctx, &setup.paths)?;
        Some((setup, lacks, plan))
    } else {
        None
    };
    let setup = found.as_ref().map(|(setup, ..)| setup);
    let (before, after, pause_ended, any_on) = core.store.write(|tx| -> crate::Result<_> {
        let sessions = tx.sessions();
        let before = sessions.summaries_now(provider)?;
        let after = sessions.set_summaries(provider, on, now)?;
        if let Some(setup) = setup {
            sessions.record_worker_setup(provider, setup)?;
        }
        // A refusal is removed either way, but it ends a pause only while
        // the file it refused is still in place: a file replaced or removed
        // since ended the pause already (§4).
        let pause_ended = on && {
            let refused = sessions.forget_sign_in_refusal(provider)?;
            refused.is_some_and(|file| {
                core.store.claude_sign_in_file().as_deref() == Some(file.as_str())
            })
        };
        let mut any_on = false;
        for provider in Provider::ALL {
            any_on |= sessions.summaries_now(provider)?.position == Summaries::On;
        }
        Ok((before, after, pause_ended, any_on))
    })?;
    // The job follows the switch, once this write is committed.
    let (follow, recorded, timer_lacks) = match found {
        Some((setup, lacks, plan)) => (Follow::Install(plan), Some(setup), lacks),
        None if any_on => (Follow::Leave, None, Vec::new()),
        None => (Follow::Remove, None, Vec::new()),
    };
    let switched = Switched {
        provider: provider.as_str(),
        summaries: shown(after.position),
        changed: before != after,
        pause_ended,
        // As its files say now; what follows the write replaces it.
        timer: TimerState::read(ctx),
        recorded: recorded.map(|setup| Recorded {
            launcher: setup.launcher,
            paths: setup
                .paths
                .into_iter()
                .map(|(name, path)| RecordedPath { name, path })
                .collect(),
        }),
        timer_lacks,
        timer_stops_at_logout: false,
        sign_in: None,
    };
    Ok((switched, follow))
}

/// Delete Scribe's own sign-in for `provider` and say what became of it.
/// Nothing here is an error: the switch is set, and what could not be done
/// is in the answer.
fn forget_sign_in(ctx: &Context, provider: Provider) -> Box<OwnSignIn> {
    let done = OwnSignIn::done;
    if provider != Provider::ClaudeCode {
        return done("none");
    }
    match ctx.store().forget_claude_sign_in() {
        Ok(true) => done("removed"),
        Ok(false) => done("none"),
        Err(error) => Box::new(OwnSignIn {
            state: "left",
            code: Some(SIGN_IN_LEFT),
            // The kit's step for a link is to put the file in its place,
            // which is not what whoever removes a sign-in wants.
            detail: Some(if let StoreError::Symlink { path } = &error {
                format!(
                    "{} is a link, and Scribe deletes only a file of its own",
                    path.display()
                )
            } else {
                error.to_string()
            }),
            // An interrupted save can have left the token beside it.
            fix: Some(format!(
                "remove {} yourself, with any file beside it whose name begins with \
                 `.cw-fs-tmp-`",
                ctx.store().claude_sign_in_path().display()
            )),
        }),
    }
}

/// After `summary off`: remove what a worker's run left in the temporary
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

/// What `summary on` records for the worker's runs, read from this
/// command's own environment, and the names in `[redact] env`. A variable
/// whose value Scribe masks is never recorded, whatever it names.
///
/// # Errors
///
/// [`CommandError::Usage`] for a path that is not UTF-8, which no record
/// and no job file can carry, and the errors of reading the config.
fn found(ctx: &Context, now: OffsetDateTime) -> Result<(WorkerSetup, Vec<String>), CommandError> {
    let config = crate::config::load(ctx.store().read().tags().config_text()?)?;
    let masked = config.secret_names();
    let text = |name: &str, path: &Path| {
        path.to_str().map(String::from).ok_or_else(|| {
            CommandError::Usage(format!(
                "{name} names a path that is not UTF-8, which Scribe cannot record: {}; \
                 nothing changed",
                path.display()
            ))
        })
    };
    let mut paths = Vec::new();
    if let Some(home) = ctx.home() {
        paths.push((String::from(HOME), text(HOME, home)?));
    }
    for (name, value) in ctx.child_env(RECORDED) {
        let name = name.to_string_lossy().into_owned();
        if !value.is_empty() {
            let path = text(&name, Path::new(&value))?;
            paths.push((name, path));
        }
    }
    paths.retain(|(name, _)| !masked.contains(name));
    paths.sort();
    // A launcher found through a relative folder of `PATH` would name
    // another file from the job's working folder: it is not recorded.
    let launcher = ctx
        .find_program(CLAUDE)
        .filter(|found| found.is_absolute())
        .map(|found| text("the `claude` on PATH", &found))
        .transpose()?;
    let setup = WorkerSetup {
        launcher,
        paths,
        recorded: now,
    };
    Ok((setup, config.redact_env))
}

/// The provider's program for a worker's run, with every link resolved:
/// behind the launcher that `summary on` recorded, and on a store where
/// none is recorded the `claude` on `PATH`. A background job has a `PATH`
/// without the user's folders, so a worker of the timer finds the program
/// by the record alone.
fn program(ctx: &Context) -> Result<PathBuf, Missing> {
    let again = "run `scribe summary on` again where `claude` is on PATH";
    let recorded = ctx
        .store()
        .read()
        .sessions()
        .worker_setup(Provider::ClaudeCode)
        .map_err(|error| Missing {
            detail: format!("the recorded launcher could not be read: {error}"),
            fix: again,
        })?
        .and_then(|setup| setup.launcher);
    match recorded {
        Some(launcher) => ctx.physical(Path::new(&launcher)).ok_or_else(|| Missing {
            detail: format!("the recorded launcher {launcher} is gone"),
            fix: again,
        }),
        None => ctx.provider_program(CLAUDE).ok_or_else(|| Missing {
            detail: String::from(NO_PROGRAM),
            fix: "install Claude Code, then run `scribe summary on` again",
        }),
    }
}

fn check(ctx: &Context) -> Check {
    let (sign_in, token) = sign_in(ctx);
    // The `claude` on this shell's `PATH`: the check reads the sign-in file
    // and nothing else of the store, so not the launcher that
    // `summary on` recorded. What a worker of the timer found is in its
    // last end, which `scribe status` shows.
    let program = ctx.provider_program(CLAUDE);
    // Whether the machine can confine a run at all, and then whether it
    // can confine this one: the folder for temporary files and the folders
    // a run must not see, as they lie around the provider's program. Both
    // are the sandbox's, and neither starts anything.
    let unavailable = confine::ready(ctx).err().or_else(|| {
        program
            .as_deref()
            .and_then(|program| call::unconfinable(ctx, program))
    });
    let sandbox = match unavailable {
        None => Part::default(),
        Some(unavailable) => Part::wrong("sandbox_unavailable", unavailable.found, unavailable.fix),
    };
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
    match crate::app::session::usable_sign_in(ctx.store()) {
        Ok(token) => (Part::default(), Some(token)),
        Err(fault) => (Part::wrong(fault.code, fault.detail, fault.fix), None),
    }
}
