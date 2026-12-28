//! One worker (docs/design/worker/2_design.md §2, §3, §9): while its limits
//! allow, `prepare` the next window of a Claude Code chat, make one
//! confined call for it, and `apply` the answer.
//!
//! It is the loop of Orbit's `scribe-session-pass` job without Orbit. The
//! steps are the session app's own, run as that job runs them and audited
//! as `session pass`: a worker adds no second way to accept an answer. What
//! it adds is when a call may start: only while the provider's summary
//! switch is on and has not changed since the worker began, within the
//! day's count, and before the worker's own limits. A provider that refused
//! the sign-in is paused: no worker calls it again until the sign-in file
//! is replaced (§4).
//!
//! After its windows a worker writes the profile, once a week and only
//! when the profile is its provider's to write (§6): `run/profile.rs`.

mod profile;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;
use time::OffsetDateTime;

use super::call::Failed;
use super::prompt;
use crate::Provider;
use crate::app::session::{self, ActivityAnswer, ApplyInput, FailInput, PrepareInput};
use crate::composition::Context;
use crate::runtime::error::CommandError;
use crate::session::{Summaries, SummarySwitch};
use crate::store::WorkerTurn;

/// The most windows one worker starts.
pub const WINDOWS: usize = 10;

/// A worker starts no window once it has run this long.
pub const START_BY: Duration = Duration::from_secs(12 * 60);

/// A worker makes no call and writes nothing once it has run this long, by
/// the wall clock: time asleep counts.
pub const DEADLINE: Duration = session::WORKER_DEADLINE;

/// The most calls in one UTC day where `[summaries] daily_limit` does not
/// say.
pub const DAILY_LIMIT: u32 = crate::config::DAILY_LIMIT.get();

/// The calls in a row that the provider ends without an answer at which
/// the worker ends (§3): the first such call is taken as its chat's own,
/// which backs off; the next one in a row is taken as the provider's.
const UNANSWERED: u32 = 2;

/// The most steps of any kind in one worker: its windows, and the chats it
/// passes over without a call.
const STEPS: usize = 64;

/// The provider whose chats a worker summarises.
const PROVIDER: Provider = Provider::ClaudeCode;

/// How long a worker's reading of the typed messages that no hook saved
/// holds: the next worker within it leaves them (§1, §2).
const LOOK_EVERY: time::Duration = time::Duration::hours(1);

/// What a worker says where summaries were never set.
const NEVER_SET: &str = "summaries were never turned on for this provider; Orbit's plugin, where \
                         it is installed, goes on as before";

/// What a worker reads the time from and makes its calls with.
pub trait Host {
    /// The wall clock.
    fn now(&self) -> OffsetDateTime;

    /// The most calls in one UTC day: the limit in force, read when a
    /// call is to be counted.
    ///
    /// # Errors
    ///
    /// The errors of reading the config that sets it. They end the worker
    /// as any failure of a step does, with the end on record.
    fn daily_limit(&self, ctx: &Context) -> Result<u32, CommandError>;

    /// Whether a call can be made on this machine: the sign-in, the
    /// sandbox, the provider's program, and a working folder the
    /// confinement accepts. Asked before a call is counted.
    ///
    /// # Errors
    ///
    /// What is not in order.
    fn ready(&self, ctx: &Context) -> Result<(), Failed>;

    /// Have every redactor of `ctx` mask Scribe's own sign-in for the
    /// provider, when the machine has a usable one. Called once, when the
    /// worker begins: after it took the sign-in file's identity and before
    /// it reads a transcript or prepares a window, so that every request
    /// and everything it stores is masked with the value.
    fn mask_sign_in(&self, ctx: &Context);

    /// Make one confined call and return its answer.
    ///
    /// # Errors
    ///
    /// Why there is no answer.
    fn call(&self, ctx: &Context, ask: &Ask<'_>) -> Result<Value, Failed>;
}

/// One call's request.
pub struct Ask<'a> {
    /// The text the provider reads on stdin.
    pub text: &'a [u8],
    /// The JSON schema its answer must match.
    pub schema: &'a str,
    /// The summary switch's counter the call belongs to.
    pub changes: u32,
}

/// What one worker did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// The provider whose chats it summarises.
    pub provider: &'static str,
    /// `done` when it ran; `off` when the provider's summaries are off and
    /// `never_set` when nobody has set them; `busy` when another worker
    /// holds the lock.
    pub status: &'static str,
    /// Why it ended before it ran out of work, or `None`.
    pub code: Option<&'static str>,
    /// What was found, in a sentence, when there is more to say.
    pub detail: Option<String>,
    /// Windows it made a call for.
    pub windows: usize,
    /// Windows it stored a summary for.
    pub written: usize,
    /// Windows that failed, and back off.
    pub failed: usize,
    /// Calls it counted.
    pub calls: u32,
    /// Calls counted today, by every worker.
    pub calls_today: u32,
    /// Chats still waiting when it ended.
    pub waiting: u64,
    /// What this worker's reading of the typed messages that no hook saved
    /// came to, or `None` for a worker that left it to the one of the hour.
    pub caught_up: Option<Looked>,
    /// What this worker's profile run came to (§6): `written`, `unchanged`
    /// when the answer was the profile as it is, `nothing_new` when there
    /// was nothing to send, `failed`; `None` for a worker that made none.
    pub profile: Option<&'static str>,
}

/// What a worker's hourly reading of typed messages came to (§1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Looked {
    /// Recorded chats read to the end of their transcript.
    pub chats: usize,
    /// Typed messages it saved that no hook had.
    pub messages: usize,
    /// Chats that could not be read; the others were.
    pub failed: usize,
}

/// What happens after a step.
enum Flow {
    /// Go on with this cursor.
    Next(Value),
    /// End the worker.
    Stop(&'static str, Option<String>),
}

/// What a call came to.
enum Asked {
    Answer(Value),
    /// The window failed; the chat backs off.
    Failed(&'static str, String),
    Stop(&'static str, Option<String>),
}

struct Worker<'a> {
    ctx: &'a Context,
    host: &'a dyn Host,
    began: OffsetDateTime,
    /// The switch when the worker began. Any change ends the worker.
    switch: SummarySwitch,
    /// The sign-in file as it lay when the worker began, before anything
    /// read it: a refusal names this file. Taken first, so a file swapped
    /// during the worker is never the one a refusal pauses.
    sign_in: Option<String>,
    report: Report,
    /// Calls in a row that the provider ended without an answer, since
    /// the worker began or the provider last answered.
    unanswered: u32,
    /// The counter of the user's choice of the profile's writer when the
    /// profile run began; `None` during the windows, which it does not
    /// govern. Any change ends the profile run.
    choice: Option<u32>,
}

impl Worker<'_> {
    /// The stop a worker past its deadline makes, checked before every
    /// call and every write.
    fn overdue(&self) -> Option<(&'static str, Option<String>)> {
        (self.host.now() - self.began >= DEADLINE).then(|| {
            (
                "worker_deadline",
                Some(format!(
                    "the worker ran past its {}-minute limit and stopped",
                    DEADLINE.as_secs() / 60
                )),
            )
        })
    }

    /// The stop a paused provider makes, checked before a window is
    /// started: it refused the sign-in file that is still in place. A
    /// refusal of another file is over, and is removed. The steps that need
    /// no call come before this and go on during a pause.
    fn paused(&self) -> Result<Option<(&'static str, Option<String>)>, CommandError> {
        let store = self.ctx.store();
        let Some(refusal) = store.read().sessions().sign_in_refusal(PROVIDER)? else {
            return Ok(None);
        };
        if self.sign_in.as_deref() == Some(refusal.file.as_str()) {
            return Ok(Some((
                "signin_expired",
                Some(session::sign_in_paused(
                    refusal.at,
                    &store.claude_sign_in_path(),
                )),
            )));
        }
        store.write(|tx| tx.sessions().forget_sign_in_refusal(PROVIDER))?;
        Ok(None)
    }

    /// Record that the provider refused the sign-in, so that no later
    /// worker calls it with the same file.
    fn refused(&self) -> Result<(), CommandError> {
        let Some(file) = self.sign_in.as_deref() else {
            return Ok(());
        };
        let at = self.host.now();
        self.ctx
            .store()
            .write(|tx| tx.sessions().refuse_sign_in(PROVIDER, at, file))?;
        Ok(())
    }

    fn prepare(&self, cursor: Option<&Value>) -> Result<Value, CommandError> {
        let input = cursor.map_or_else(
            || json!({}),
            |cursor| json!({"progress": [{"cursor": cursor}]}),
        );
        let mut input: PrepareInput = typed("session-pass-prepare", input)?;
        input.selection.worker = Some(PROVIDER);
        let command = session::Command::PassPrepare(input, self.ctx.host());
        let session::Outcome::PassPrepared(prepared) = session::exec(self.ctx, command)? else {
            return Err(step_error("prepare"));
        };
        output(&prepared)
    }

    fn apply(&mut self, input: Value) -> Result<Flow, CommandError> {
        if let Some((code, detail)) = self.overdue() {
            return Ok(Flow::Stop(code, detail));
        }
        let input: ApplyInput = typed("session-pass-apply", input)?;
        let command = session::Command::PassApply(Box::new(input), self.ctx.host());
        let session::Outcome::PassApplied(applied) = session::exec(self.ctx, command)? else {
            return Err(step_error("apply"));
        };
        Ok(Flow::Next(output(&applied)?))
    }

    /// Record that the window failed, so the chat backs off, and move on.
    fn fail(
        &mut self,
        prepared: &Value,
        code: &'static str,
        reason: &str,
    ) -> Result<Flow, CommandError> {
        if let Some((code, detail)) = self.overdue() {
            return Ok(Flow::Stop(code, detail));
        }
        let input: FailInput = typed(
            "session-pass-fail",
            json!({"basis": prepared["basis"], "error_code": code, "reason": reason}),
        )?;
        let command = session::Command::PassFail(Box::new(input), self.ctx.host());
        session::exec(self.ctx, command)?;
        self.report.failed += 1;
        // As the job does: an apply without an answer moves the run on.
        let moved =
            self.apply(json!({"basis": prepared["basis"], "cursor": prepared["cursor"]}))?;
        Ok(match moved {
            Flow::Next(applied) => Flow::Next(applied["cursor"].clone()),
            stop @ Flow::Stop(..) => stop,
        })
    }

    /// Make one call, unless the worker must stop first: past its deadline,
    /// the switch changed, or during the profile run the user's choice of
    /// its writer, the machine is not ready, or the day is full. A profile
    /// call reads the switch and the choice once more in the write that
    /// counts it.
    /// The call is counted before it is sent. A refused sign-in is put on
    /// record before the worker ends, so no later one calls with it.
    fn ask<T: DeserializeOwned>(
        &mut self,
        instructions: &str,
        request: &Value,
        schema: &str,
    ) -> Result<Asked, CommandError> {
        if let Some((code, detail)) = self.overdue() {
            return Ok(Asked::Stop(code, detail));
        }
        if summaries(self.ctx)? != self.switch {
            return Ok(Asked::Stop("summaries_changed", None));
        }
        if let Some(choice) = self.choice
            && self.ctx.store().read().sessions().profile_turn()?.changes != choice
        {
            return Ok(Asked::Stop("summaries_changed", None));
        }
        if let Err(failed) = self.host.ready(self.ctx) {
            return Ok(Asked::Stop(failed.code(), Some(failed.plain())));
        }
        let day = self.host.now().date();
        let limit = self.host.daily_limit(self.ctx)?;
        let (switch, choice) = (self.switch, self.choice);
        let counted = self.ctx.core().store.write(|tx| {
            // The profile's call holds another provider's words by the
            // user's choice: the choice and the switch once more, in the
            // write that counts the call, the last thing before it goes.
            if let Some(choice) = choice
                && (tx.sessions().summaries_now(PROVIDER)? != switch
                    || tx.sessions().profile_turn_now()?.changes != choice)
            {
                return Ok(None);
            }
            tx.sessions().count_summary_call(day, limit).map(Some)
        })?;
        let Some(counted) = counted else {
            return Ok(Asked::Stop("summaries_changed", None));
        };
        let Some(today) = counted else {
            // More than the limit, when it was lowered after those calls.
            let made = self.ctx.store().read().sessions().summary_calls(day)?;
            self.report.calls_today = made;
            return Ok(Asked::Stop(
                "daily_limit",
                Some(format!(
                    "{made} calls were made today; work goes on after midnight UTC"
                )),
            ));
        };
        self.report.calls += 1;
        self.report.calls_today = today;
        let text = prompt::text(instructions, request);
        let ask = Ask {
            text: &text,
            schema,
            changes: self.switch.changes,
        };
        let answered = self.host.call(self.ctx, &ask);
        if matches!(answered, Err(Failed::SignIn)) {
            self.refused()?;
        }
        Ok(match answered {
            Ok(answer) => {
                // The provider answers: what it ended before was not an
                // outage.
                self.unanswered = 0;
                if serde_json::from_value::<ActivityAnswer<T>>(answer.clone()).is_ok() {
                    Asked::Answer(answer)
                } else {
                    Asked::Failed(
                        "model_malformed",
                        String::from("the answer did not have the fields asked for"),
                    )
                }
            }
            Err(failed @ Failed::TimedOut(_)) => Asked::Failed("model_timeout", failed.plain()),
            Err(failed @ Failed::TooLarge(_)) => Asked::Failed("model_malformed", failed.plain()),
            Err(failed @ Failed::Refused { .. }) => {
                self.unanswered += 1;
                if self.unanswered < UNANSWERED {
                    Asked::Failed("model_failed", failed.plain())
                } else {
                    // A busy provider, a used-up plan or a refused flag is
                    // not this chat's: the worker ends, and the chat does
                    // not back off as the one before it did.
                    Asked::Stop(
                        "provider_failing",
                        Some(format!(
                            "the provider ended {UNANSWERED} calls in a row without an answer; \
                             the last: {}",
                            failed.plain()
                        )),
                    )
                }
            }
            // Not the chat's fault: the worker ends and the chat does not
            // back off.
            Err(
                failed @ (Failed::SignIn
                | Failed::Stopped
                | Failed::Unconfined(..)
                | Failed::NotStarted(_)
                | Failed::NotReady { .. }),
            ) => Asked::Stop(failed.code(), Some(failed.plain())),
        })
    }

    /// One window: a call, `apply`, and for a refused answer one more call
    /// and the final `apply`.
    fn window(&mut self, prepared: &Value) -> Result<Flow, CommandError> {
        let session_schema = scribe_tools::session_distill::session_schema_with_memory();
        let first = self.ask::<scribe_tools::session_distill::SessionAnswer>(
            prompt::SESSION,
            &prepared["window_request"],
            &session_schema,
        )?;
        let answer = match first {
            Asked::Answer(answer) => answer,
            Asked::Failed(code, reason) => return self.fail(prepared, code, &reason),
            Asked::Stop(code, detail) => return Ok(Flow::Stop(code, detail)),
        };
        let mut input = json!({
            "basis": prepared["basis"], "cursor": prepared["cursor"], "answer": answer,
        });
        let applied = match self.apply(input.clone())? {
            Flow::Next(applied) => applied,
            stop @ Flow::Stop(..) => return Ok(stop),
        };
        let header = applied["status"] == "retry_header";
        if !header && applied["status"] != "retry_window" {
            return Ok(self.settled(&applied));
        }
        let second = if header {
            self.ask::<scribe_tools::session_distill::SessionHeader>(
                prompt::HEADER,
                &applied["header_request"],
                scribe_tools::session_distill::SESSION_HEADER_SCHEMA,
            )?
        } else {
            self.ask::<scribe_tools::session_distill::SessionAnswer>(
                prompt::SESSION,
                &applied["window_request"],
                &session_schema,
            )?
        };
        let second = match second {
            Asked::Answer(answer) => answer,
            Asked::Failed(code, reason) => {
                let why = applied["correction"]
                    .as_str()
                    .unwrap_or("the answer was refused");
                return self.fail(prepared, code, &format!("{why}; retry: {reason}"));
            }
            Asked::Stop(code, detail) => return Ok(Flow::Stop(code, detail)),
        };
        input[if header { "header" } else { "retry_answer" }] = second;
        input["previous_status"] = applied["status"].clone();
        input["correction"] = applied["correction"].clone();
        input["repair"] = json!(true);
        Ok(match self.apply(input)? {
            Flow::Next(applied) => self.settled(&applied),
            stop @ Flow::Stop(..) => stop,
        })
    }

    /// Count a window `apply` settled, and go on from its cursor. A window
    /// refused because the switch changed ends the worker.
    fn settled(&mut self, applied: &Value) -> Flow {
        if applied["error_code"] == "summaries_changed" {
            return Flow::Stop("summaries_changed", None);
        }
        match applied["status"].as_str() {
            Some("written") => self.report.written += 1,
            Some("failed") => self.report.failed += 1,
            _ => {}
        }
        Flow::Next(applied["cursor"].clone())
    }
}

/// Run one worker with `host`'s clock and calls.
///
/// # Errors
///
/// A usage error for a provider that has no run of Scribe's own, and the
/// store's and the session steps' errors. What ends a worker early is in
/// the [`Report`], not an error.
pub fn run_with(ctx: &Context, host: &dyn Host) -> Result<Report, CommandError> {
    if ctx.provider() != PROVIDER {
        return Err(CommandError::Usage(format!(
            "summaries are not available for {} yet; nothing was started",
            ctx.provider()
        )));
    }
    let mut report = Report {
        provider: PROVIDER.as_str(),
        status: "done",
        ..Report::default()
    };
    // Held until this function returns, through every `apply`.
    let lock = match ctx.store().lock_worker()? {
        WorkerTurn::Ours(lock) => lock,
        WorkerTurn::Taken { holder } => {
            report.status = "busy";
            report.detail = Some(holder.map_or_else(
                || String::from("another worker is running"),
                |holder| format!("another worker is running: {holder}"),
            ));
            return Ok(report);
        }
    };
    let began = host.now();
    // What a stopped or killed worker left, once no provider of its can
    // still be running in it (§4). Under the lock, and whatever the switch
    // says: a worker that `summaries off` stopped left one too.
    lock.remove_left_workdirs(Some(began - DEADLINE))?;
    let switch = summaries(ctx)?;
    report.calls_today = ctx.store().read().sessions().summary_calls(began.date())?;
    if switch.position != Summaries::On {
        // Never set is not off: nobody turned summaries off, and Orbit's
        // plugin may still be summarising.
        report.status = super::shown(switch.position);
        if switch.position == Summaries::NeverSet {
            report.detail = Some(String::from(NEVER_SET));
        }
        return Ok(report);
    }
    // The worker takes its sign-in once, here, before anything it reads:
    // first the file as it lies, which a refusal names, then the value,
    // which every redactor of this worker masks from here on.
    let sign_in = ctx.store().claude_sign_in_file();
    host.mask_sign_in(ctx);
    report.caught_up = look(ctx, began)?;
    let done = worked(ctx, host, began, switch, sign_in, report);
    // The end is kept for `scribe status`: its code and when ends began to
    // have it, nothing else. An end like the one kept writes nothing, so a
    // worker that finds nothing to do every five minutes writes once.
    let code = match &done {
        Ok(report) => report.code,
        Err(error) => Some(error.code()),
    };
    let at = host.now();
    let kept = ctx.store().write(|tx| {
        tx.sessions()
            .keep_worker_end(PROVIDER, code, at, switch.changes)
    });
    let report = done?;
    kept?;
    Ok(report)
}

/// Once an hour, finish the typed messages that no hook saved (§1): those
/// of a chat that ended before its last message was read, and of chats no
/// hook reached. It is `scribe session catch-up`, run as that command and
/// audited as it. The hour counts from the worker that last did it, so of
/// the timer's twelve workers an hour one reads and eleven leave it.
///
/// A reading that could not be made is left to the next worker and never
/// ends this one.
fn look(ctx: &Context, began: OffsetDateTime) -> Result<Option<Looked>, CommandError> {
    let last = ctx.store().read().sessions().worker_look(PROVIDER)?;
    // A time ahead of the clock holds nothing back: the clock was set back.
    if last.is_some_and(|last| last <= began && began - last < LOOK_EVERY) {
        return Ok(None);
    }
    let caught = match session::exec(ctx, session::Command::CatchUp) {
        Ok(session::Outcome::CaughtUp(caught)) => caught,
        Ok(_) => return Err(step_error("catch-up")),
        Err(error) => {
            tracing::warn!(
                code = error.code(),
                "the worker's hourly reading was not made"
            );
            return Ok(None);
        }
    };
    ctx.store()
        .write(|tx| tx.sessions().keep_worker_look(PROVIDER, began))?;
    Ok(Some(Looked {
        chats: caught.chats,
        messages: caught.saved.iter().map(|(_, saved)| saved).sum(),
        failed: caught.failed.len(),
    }))
}

/// The steps of a worker that holds the lock and found summaries on.
/// `sign_in` is the sign-in file as it lay when the worker took it.
fn worked(
    ctx: &Context,
    host: &dyn Host,
    began: OffsetDateTime,
    switch: SummarySwitch,
    sign_in: Option<String>,
    report: Report,
) -> Result<Report, CommandError> {
    let mut worker = Worker {
        ctx,
        host,
        began,
        switch,
        sign_in,
        report,
        unanswered: 0,
        choice: None,
    };
    let mut cursor: Option<Value> = None;
    let mut steps = 0_usize;
    // Whether a step since the last selection settled a chat, made one
    // wait or made a call for a window.
    let mut moved = false;
    loop {
        // A step that moves takes its chat out of the next selection, so
        // the steps end by themselves; this bounds a store that gives the
        // same chats again and again.
        if steps == STEPS {
            worker.report.code = Some("step_limit");
            break;
        }
        steps += 1;
        if let Some((code, detail)) = worker.overdue() {
            worker.report.code = Some(code);
            worker.report.detail = detail;
            break;
        }
        let stop = if worker.report.windows >= WINDOWS {
            Some(("window_limit", None))
        } else if host.now() - began >= START_BY {
            Some(("start_limit", None))
        } else {
            None
        };
        let prepared = worker.prepare(cursor.as_ref())?;
        worker.report.waiting = waiting(&prepared["cursor"]);
        if prepared["done"] == true {
            // One selection takes a few chats. Select again while the last
            // one moved: a chat that was summarised, settled, backed off
            // or made to wait is not taken again, so the next selection
            // takes those behind it. A selection that moved nothing is the
            // end: no chat that could be summarised now is left.
            if moved {
                cursor = None;
                moved = false;
                continue;
            }
            break;
        }
        if prepared["needs_model"] != true {
            moved |= prepared["settled"]
                .as_array()
                .is_some_and(|settled| !settled.is_empty());
            cursor = Some(prepared["cursor"].clone());
            continue;
        }
        // A limit or a pause ends the worker only when there was a window
        // to start.
        let stop = match stop {
            Some(limit) => Some(limit),
            None => worker.paused()?,
        };
        if let Some((code, detail)) = stop {
            worker.report.code = Some(code);
            worker.report.detail = detail;
            break;
        }
        // A window counts once a call was made for it: a stop before the
        // first call starts none.
        let calls = worker.report.calls;
        let flow = worker.window(&prepared)?;
        if worker.report.calls > calls {
            worker.report.windows += 1;
            moved = true;
        }
        match flow {
            Flow::Next(next) => {
                worker.report.waiting = waiting(&next);
                cursor = Some(next);
            }
            Flow::Stop(code, detail) => {
                worker.report.code = Some(code);
                worker.report.detail = detail;
                break;
            }
        }
    }
    // The profile comes after the windows, so that it reads their
    // summaries, and only from a worker that ran out of work or of windows
    // while it may still start a call.
    let may_start =
        matches!(worker.report.code, None | Some("window_limit")) && host.now() - began < START_BY;
    if may_start && let Some((code, detail)) = worker.profile()? {
        worker.report.code = Some(code);
        worker.report.detail = detail;
    }
    Ok(worker.report)
}

/// Where the worker's provider's summary switch stands.
pub(super) fn summaries(ctx: &Context) -> Result<SummarySwitch, CommandError> {
    Ok(ctx.store().read().sessions().summaries(PROVIDER)?)
}

/// A session step that answered as another step would.
fn step_error(step: &str) -> CommandError {
    CommandError::SessionPassStep {
        code: "internal_error",
        message: format!("the session pass's {step} step returned another step's result"),
    }
}

/// The chats a cursor still holds.
fn waiting(cursor: &Value) -> u64 {
    let listed = cursor["sessions"].as_array().map_or(0, Vec::len);
    let next = cursor["next"].as_u64().unwrap_or(0);
    cursor["remaining"].as_u64().unwrap_or(0).saturating_add(
        u64::try_from(listed)
            .unwrap_or(u64::MAX)
            .saturating_sub(next),
    )
}

/// A step's input, read as the step reads it from the job.
fn typed<T: DeserializeOwned>(step: &str, input: Value) -> Result<T, CommandError> {
    serde_json::from_value(input)
        .map_err(|error| CommandError::Usage(format!("{step} input: {error}")))
}

/// A step's output, as the job would hand it on.
fn output<T: Serialize>(value: &T) -> Result<Value, CommandError> {
    serde_json::to_value(value)
        .map_err(|error| CommandError::Usage(format!("a session step's output: {error}")))
}
