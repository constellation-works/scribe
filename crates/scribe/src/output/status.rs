//! Payload and rendering for `scribe status`.

use cw_cli::Mode;
use scribe_core::app::session::{
    Cause, ENDED_SHOWN, Health, PROFILE_COMMAND, ProfileState, Renewer, SignInFault, Worker,
};
use scribe_core::app::work::{Check, Part, TimerState};
use serde::Serialize;
use std::fmt::Write as _;
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::Sink;
use super::common::detail::emit_detail;
use super::common::record::Timestamp;
use super::common::table::{Result, one_line};
use crate::error::CliError;

/// The step that tries every part of Scribe's own run, for a provider
/// whose summaries are on.
const CHECK: &str = "Check every part of Scribe's own run on this machine: scribe status --check";

/// The second way out of a pause, for a refusal that was not the sign-in's
/// fault.
const END_PAUSE: &str = "If `scribe status --check` finds every part in order, end the pause: \
                         scribe summary on";

/// The step that runs Scribe's own worker by hand, for a provider whose
/// summaries are on: Orbit's plugin gets no work for it.
const WORK: &str = "Run Scribe's worker and read what it reports: scribe summary run";

/// The step that renews a profile the weekly refresh has not renewed for
/// two weeks, where Orbit's job writes it: the job, run now.
const RENEW_ORBIT: &str = "Run Orbit's weekly profile job now: orbit run job scribe-memory-refresh";

/// The step that renews such a profile where Scribe's own worker writes it.
const RENEW_WORKER: &str =
    "Run Scribe's worker, which writes the profile weekly: scribe summary run";

/// What an unusable sign-in file means for everything that is saved.
const NOT_MASKED: &str = "what Scribe saves is masked without the sign-in's value";

/// The step for a provider that ends its calls without an answer. A worker
/// neither prints nor stores what the provider says; the check shows it.
const ASK_PROVIDER: &str = "See what the provider says, with one call of the check: \
                            scribe status --check";

/// The step that writes the timer's job and has it loaded.
const INSTALL: &str = "Install the timer's job, which starts the worker every five minutes: \
                       scribe summary on";

/// The step for a worker whose recorded launcher is gone. The check looks
/// on the shell's `PATH` and would find the provider there, so it is not
/// the step: recording anew is.
const RECORD: &str = "Record where Claude Code is now, from a shell that finds `claude`, \
                      installing it first where none does: scribe summary on";

/// The three ways out for a worker that lacks a name of `[redact] env`,
/// the one without a price first.
const REDACT_ENV: [&str; 3] = [
    "The timer's worker lacks a name of [redact] env and stores nothing. Run the worker from a \
     shell that has every name: scribe summary run",
    if cfg!(target_os = "macos") {
        "Or give the names to the service manager, where every program of your session can \
         read them: launchctl setenv <NAME> <value>"
    } else {
        "Or give the names to the service manager, where every program of your session can \
         read them: systemctl --user set-environment <NAME>=<value>"
    },
    "Or take the names out of [redact] env in config.toml under the store root, and Scribe no \
     longer masks their values",
];

/// The worker that runs now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct RunningPayload {
    pub(crate) pid: u32,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) since: Timestamp,
    /// Whether it has run for longer than a worker may.
    pub(crate) stuck: bool,
}

/// How the worker last ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct EndPayload {
    /// The end's code, or `null` when it ran out of work.
    pub(crate) code: Option<String>,
    /// The first of the ends in a row that had this code.
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) since: Timestamp,
}

/// Scribe's own sign-in file, where it gives no sign-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SignInPayload {
    /// The stable code, as `scribe status --check` gives it.
    code: &'static str,
    /// What was found, with the file's path.
    detail: String,
    /// The step that repairs it, when there is one.
    fix: Option<String>,
}

impl SignInPayload {
    fn new(fault: &SignInFault) -> Self {
        Self {
            code: fault.code,
            detail: fault.detail.clone(),
            fix: fault.fix.clone(),
        }
    }
}

/// Scribe's own worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct WorkerPayload {
    pub(crate) provider: &'static str,
    /// `on` or `off`: where the provider's summaries stand.
    pub(crate) summaries: &'static str,
    /// When they were last turned on or off.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) since: Option<Timestamp>,
    /// The timer's job as its files say; `null` while summaries are off.
    pub(crate) timer: Option<TimerState>,
    /// The worker that runs now, or `null`.
    pub(crate) running: Option<RunningPayload>,
    /// How a worker last ended since summaries were turned on, or `null`.
    pub(crate) last_end: Option<EndPayload>,
    pub(crate) calls_today: u32,
    /// The limit in force, or `null` while the config that sets it is
    /// refused.
    pub(crate) daily_limit: Option<u32>,
}

impl WorkerPayload {
    fn new(worker: &Worker) -> Self {
        Self {
            provider: worker.provider.as_str(),
            summaries: if worker.on { "on" } else { "off" },
            since: worker.since,
            timer: worker.timer.clone(),
            running: worker.running.map(|running| RunningPayload {
                pid: running.pid,
                since: running.since,
                stuck: running.stuck,
            }),
            last_end: worker.ended.as_ref().map(|ended| EndPayload {
                code: ended.code.clone(),
                since: ended.since,
            }),
            calls_today: worker.calls_today,
            daily_limit: worker.daily_limit,
        }
    }
}

/// A worker's profile run that failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProfileFailurePayload {
    /// The failure's code.
    pub(crate) code: String,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) at: Timestamp,
}

/// Who writes the profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProfilePayload {
    /// The user's answer to `scribe summary profile`: `claude-code`,
    /// `codex` or `none`; `null` while the question was never answered.
    pub(crate) writer: Option<&'static str>,
    /// Whether the profile waits for that answer: it could hold another
    /// provider's words.
    pub(crate) paused: bool,
    /// The chosen provider, where nothing writes the profile for it now:
    /// it has no run of Scribe's own yet, or its summaries are not on.
    pub(crate) waits_for: Option<&'static str>,
    /// When a worker's profile run last finished, or `null`.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) last_run: Option<Timestamp>,
    /// The last profile run that failed since one finished, or `null`.
    pub(crate) last_failure: Option<ProfileFailurePayload>,
}

impl ProfilePayload {
    fn new(profile: &ProfileState) -> Self {
        Self {
            writer: profile.choice.map(|writer| writer.as_str()),
            paused: profile.paused,
            waits_for: profile.waits_for.map(|provider| provider.as_str()),
            last_run: profile.ran,
            last_failure: profile
                .failed
                .as_ref()
                .map(|(at, code)| ProfileFailurePayload {
                    code: code.clone(),
                    at: *at,
                }),
        }
    }
}

/// A waiting chat whose latest passes failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FailingPayload {
    pub(crate) session: String,
    /// Failed passes in a row.
    pub(crate) failures: u32,
    /// The latest failure's code, or `null` when the store has none.
    pub(crate) error_code: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) at: Option<Timestamp>,
}

/// `scribe status`. Field names are a contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusPayload {
    /// `signin_expired`, `worker_stuck`, `timer_missing`, `passes_failing`,
    /// `no_pass_ran`, or the code the worker last ended with where every
    /// later worker meets it too (`daily_limit`, a code of `--check`,
    /// `redact_env_unset`, or `worker_failed` for any other); last of all
    /// `profile_paused`, which stops only the profile; `null` when nothing
    /// needs attention.
    pub(crate) problem: Option<&'static str>,
    /// What the summaries line says: `working`, `off`, `on` where they
    /// are on and no chat was summarised yet, `never_ran`, or what the
    /// problem makes of them: `paused`, `stuck`, `no_timer`, `failing` or
    /// `stopped`.
    pub(crate) summaries: &'static str,
    /// When a chat was last summarised, or `null` when none ever was.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) last_success: Option<Timestamp>,
    /// Chats waiting for a summary.
    pub(crate) waiting: usize,
    /// Those whose latest passes failed, most failures first.
    pub(crate) failing: Vec<FailingPayload>,
    /// When a provider hook last ran, or `null` when the log has none.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) last_hook: Option<Timestamp>,
    /// Chats no longer in use whose typed messages are not all saved.
    pub(crate) unfinished: usize,
    /// Chats that ended, were never read, and stopped waiting for a
    /// transcript in the last seven days. No problem and no step.
    pub(crate) ended_unread: usize,
    /// Scribe's own worker; `null` where its provider's summaries were
    /// never set.
    pub(crate) worker: Option<WorkerPayload>,
    /// Scribe's own sign-in file, where one exists that gives no sign-in:
    /// what is saved is then masked without its value. `null` otherwise.
    pub(crate) sign_in: Option<SignInPayload>,
    /// Who writes the profile; `null` while no provider's summaries are on.
    pub(crate) profile: Option<ProfilePayload>,
    /// The day, `YYYY-MM-DD`, since which the profile has not been renewed,
    /// where it is older than two weeks and a refresh is expected. Absent
    /// otherwise, so the output of a profile that is renewed in time is
    /// unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) profile_not_renewed_since: Option<String>,
    /// What to do next, in order.
    pub(crate) next: Vec<String>,
}

impl StatusPayload {
    /// The payload of `health`.
    pub(crate) fn new(health: &Health) -> Self {
        let problem = health.cause();
        let mut next = next(health, problem);
        // The step for the sign-in file, unless the worker's end named it.
        let repair = health.sign_in.as_ref().and_then(|fault| fault.fix.clone());
        next.extend(repair.filter(|step| !next.contains(step)));
        Self {
            problem: problem.map(Cause::code),
            summaries: stands(health, problem),
            last_success: health.last_success,
            waiting: health.waiting.len(),
            failing: health
                .failing
                .iter()
                .map(|chat| FailingPayload {
                    session: chat.session.to_string(),
                    failures: chat.failures,
                    error_code: chat.code.clone(),
                    at: chat.at,
                })
                .collect(),
            last_hook: health.last_hook,
            unfinished: health.unfinished,
            ended_unread: health.ended_unread,
            worker: health.worker.as_ref().map(WorkerPayload::new),
            sign_in: health.sign_in.as_ref().map(SignInPayload::new),
            profile: health.profile.as_ref().map(ProfilePayload::new),
            profile_not_renewed_since: health.stale_profile.map(|stale| stale.since.to_string()),
            next,
        }
    }
}

/// What `summary refresh` did: `changed` as in `init`'s report, and the
/// job as that report's `timer` has it, absent where it was left as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct TimerRefresh {
    changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    timer: Option<TimerState>,
}

impl TimerRefresh {
    pub(crate) fn new(timer: Option<TimerState>) -> Self {
        Self {
            changed: timer.is_some(),
            timer,
        }
    }
}

/// What the summaries line says. Summaries work only where a pass
/// succeeded for a provider whose summaries are not off.
fn stands(health: &Health, problem: Option<Cause>) -> &'static str {
    match problem {
        Some(Cause::SignIn) => "paused",
        Some(Cause::Stuck) => "stuck",
        Some(Cause::Timer) => "no_timer",
        Some(Cause::Failing) => "failing",
        Some(Cause::NoPass | Cause::Ended(_) | Cause::Config(_)) => "stopped",
        // A paused profile says nothing of the summaries.
        Some(Cause::Profile) | None if health.works => "working",
        Some(Cause::Profile) | None if !health.own.is_empty() => "on",
        Some(Cause::Profile) | None if health.worker.is_some() => "off",
        Some(Cause::Profile) | None => "never_ran",
    }
}

/// The steps for a worker that is in its own way.
fn worker_steps(health: &Health, problem: Cause) -> Vec<String> {
    let worker = health.worker.as_ref();
    match problem {
        Cause::Stuck => worker
            .and_then(|worker| worker.running)
            .map(|running| {
                format!(
                    "Process {pid} has held the worker's lock since {}. See what it is, and \
                     end it if it is `scribe summary run`: ps -p {pid}",
                    short(running.since),
                    pid = running.pid
                )
            })
            .into_iter()
            .collect(),
        Cause::Timer => {
            let never_ran = worker
                .and_then(|worker| worker.timer.as_ref())
                .is_some_and(|timer| timer.state == "installed");
            if never_ran {
                vec![String::from(WORK), String::from(INSTALL)]
            } else {
                vec![String::from(INSTALL)]
            }
        }
        Cause::Config(_) => worker
            .and_then(|worker| worker.config.as_ref())
            .map(|fault| format!("Correct Scribe's config: {}", fault.detail))
            .into_iter()
            .collect(),
        Cause::Ended("daily_limit") => vec![format!(
            "Nothing to do: the day's {} calls are used, and the worker goes on after \
             midnight UTC.",
            worker
                .and_then(|worker| worker.daily_limit)
                .unwrap_or_default()
        )],
        Cause::Ended("redact_env_unset") => REDACT_ENV.map(String::from).to_vec(),
        Cause::Ended("provider_missing") => vec![String::from(RECORD)],
        // The worker's own report says what could not start; the check
        // runs another launcher, the one on the shell's `PATH`.
        Cause::Ended("call_not_started") => vec![String::from(WORK), String::from(CHECK)],
        Cause::Ended("worker_failed") => vec![String::from(WORK)],
        Cause::Ended("provider_failing") => vec![String::from(ASK_PROVIDER)],
        // A sign-in file or a sandbox that is not in order: the check
        // reads the same file and tries the same confinement.
        Cause::Ended(_) => vec![String::from(CHECK)],
        Cause::SignIn | Cause::Failing | Cause::NoPass | Cause::Profile => Vec::new(),
    }
}

fn next(health: &Health, problem: Option<Cause>) -> Vec<String> {
    let mut steps = summary_steps(health, problem);
    // Where this scribe manages no job, or the user's one job runs another
    // store, nothing is wrong, and the worker is the user's to start.
    let by_hand = health
        .worker
        .as_ref()
        .and_then(|worker| worker.timer.as_ref())
        .filter(|timer| matches!(timer.state, "unavailable" | "other_store"));
    if let (None, Some(timer)) = (problem, by_hand) {
        steps.push(format!(
            "No timer starts the worker for this store. {}: scribe summary run",
            capitalised(timer.fix.as_deref().unwrap_or("run it yourself"))
        ));
    }
    if health.unfinished > 0 {
        steps.push(String::from(
            "Save the typed messages no hook saved: scribe session catch-up",
        ));
    }
    // Whatever else is wrong: the profile waits for this answer only.
    if health.profile_paused() {
        steps.push(format!(
            "Choose which provider writes your profile, or none: {PROFILE_COMMAND}"
        ));
    }
    // A profile that no refresh has renewed for two weeks: the step that
    // renews it, for whoever writes it.
    if let Some(stale) = health.stale_profile {
        steps.push(String::from(match stale.renewer {
            Renewer::Orbit => RENEW_ORBIT,
            Renewer::Worker => RENEW_WORKER,
        }));
    }
    steps
}

fn summary_steps(health: &Health, problem: Option<Cause>) -> Vec<String> {
    match problem {
        Some(Cause::SignIn) => health
            .paused
            .iter()
            .flat_map(|paused| [paused.step(), String::from(END_PAUSE)])
            .collect(),
        Some(cause @ (Cause::Stuck | Cause::Timer | Cause::Config(_) | Cause::Ended(_))) => {
            worker_steps(health, cause)
        }
        Some(Cause::NoPass)
            if health
                .stall
                .is_some_and(|stall| health.own.contains(&stall.provider)) =>
        {
            vec![String::from(WORK), String::from(CHECK)]
        }
        Some(Cause::NoPass) => vec![
            String::from(
                "In the workspace that runs Scribe's routine, check that it is enabled: orbit routine list",
            ),
            String::from(
                "In the workspace that owns Scribe's routines, upgrade Scribe's Orbit plugin from a copy of <checkout>/plugin/.orbit-plugin made outside every repository (keeping the .orbit-plugin directory name; Orbit refuses a source inside the repository it resolves): PLUGIN_TMP=\"$(TMPDIR=/tmp mktemp -d)\"; if git -C \"$PLUGIN_TMP\" rev-parse --git-dir >/dev/null 2>&1; then echo \"$PLUGIN_TMP is inside a repository\" >&2; else PLUGIN_SRC=\"$PLUGIN_TMP/.orbit-plugin\"; cp -R <checkout>/plugin/.orbit-plugin \"$PLUGIN_SRC\" && orbit plugin upgrade scribe \"$PLUGIN_SRC\" --grant fs; fi",
            ),
        ],
        Some(Cause::Failing) => {
            let own = health
                .failing
                .first()
                .is_some_and(|chat| health.own.contains(&chat.provider));
            let mut steps = vec![String::from(if own {
                CHECK
            } else {
                "Read the failed runs in the workspace that runs Scribe's routine: orbit run history"
            })];
            if let Some(chat) = health.failing.first() {
                steps.push(format!(
                    "See the chat that fails most: scribe session show {}",
                    chat.session
                ));
            }
            steps
        }
        // Only where no chat waits: chats that wait with nothing wrong are
        // recorded already, and the worker has them next.
        Some(Cause::Profile) | None
            if health.last_success.is_none() && health.waiting.is_empty() =>
        {
            vec![String::from(
                "No chat was ever summarised here. Type /scribe on in a chat to record it.",
            )]
        }
        Some(Cause::Profile) | None => Vec::new(),
    }
}

/// Render `summary refresh`: the timer's line, or that nothing changed.
pub(crate) fn emit_timer_refresh<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    refresh: &TimerRefresh,
) -> Result {
    sink.emit_text(refresh, |refresh| {
        let Some(timer) = &refresh.timer else {
            return String::from("nothing changed\n");
        };
        let state = timer.state.replace('_', " ");
        match (&timer.code, &timer.detail) {
            (Some(code), Some(detail)) => {
                format!("timer:        {state} ({code}) · {}\n", one_line(detail))
            }
            _ => format!("timer:        {state}\n"),
        }
    })
}

/// `at` in UTC, to the minute, or `-` when conversion leaves the supported range.
fn short(at: Timestamp) -> String {
    let Some(at) = at.checked_to_offset(time::UtcOffset::UTC) else {
        return String::from("-");
    };
    format!("{} {:02}:{:02}Z", at.date(), at.hour(), at.minute())
}

/// `text` with its first letter in upper case.
fn capitalised(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// The lines of Scribe's own worker: its switch, its timer, the worker
/// that runs, how the last one ended and the day's calls.
fn write_worker(out: &mut impl std::fmt::Write, worker: &WorkerPayload) -> std::fmt::Result {
    let since = worker
        .since
        .map_or_else(String::new, |since| format!(" since {}", short(since)));
    writeln!(
        out,
        "switch:       {} {}{since}",
        worker.provider, worker.summaries
    )?;
    if let Some(timer) = &worker.timer {
        let state = timer.state.replace('_', " ");
        match (&timer.code, &timer.detail) {
            (Some(code), Some(detail)) => {
                writeln!(out, "timer:        {state} ({code}) · {}", one_line(detail))?;
            }
            _ => writeln!(out, "timer:        {state}")?,
        }
    }
    if let Some(running) = &worker.running {
        writeln!(
            out,
            "running:      process {} since {}",
            running.pid,
            short(running.since)
        )?;
    }
    if worker.summaries == "on" {
        match &worker.last_end {
            Some(end) => writeln!(
                out,
                "last end:     {} since {}",
                end.code.as_deref().map_or("no work left", one_line_code),
                short(end.since)
            )?,
            None => writeln!(out, "last end:     none yet")?,
        }
    }
    match worker.daily_limit {
        Some(limit) => writeln!(out, "calls today:  {} of {limit}", worker.calls_today),
        // No limit is in force while the config that sets it is refused.
        None => writeln!(
            out,
            "calls today:  {}, limit unknown: the config is refused",
            worker.calls_today
        ),
    }
}

/// The profile's lines: who writes it, and the last run that failed.
fn write_profile(out: &mut impl std::fmt::Write, profile: &ProfilePayload) -> std::fmt::Result {
    let ran = profile
        .last_run
        .map_or_else(String::new, |at| format!(" · last run {}", short(at)));
    match (profile.writer, profile.waits_for) {
        _ if profile.paused => writeln!(
            out,
            "profile:      paused · it could hold another provider's words, and nobody was \
             chosen to write it"
        )?,
        (Some("none"), _) => writeln!(out, "profile:      nobody writes it, as chosen")?,
        (Some(writer), Some(_)) => writeln!(
            out,
            "profile:      {writer} was chosen, and nothing writes it until {writer} has a \
             run of Scribe's own with its summaries on"
        )?,
        (Some(writer), None) => writeln!(out, "profile:      written by {writer}{ran}")?,
        (None, _) => writeln!(out, "profile:      written by the worker{ran}")?,
    }
    if let Some(failure) = &profile.last_failure {
        writeln!(
            out,
            "profile run:  failed ({}) on {} · the next is tried a day later",
            one_line_code(&failure.code),
            short(failure.at)
        )?;
    }
    Ok(())
}

/// A stored code as it is printed: itself when it reads as a code.
fn one_line_code(code: &str) -> &str {
    let plain = !code.is_empty()
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    if plain { code } else { "unknown" }
}

/// Render `scribe status`.
pub(crate) fn show<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    status: &StatusPayload,
) -> Result {
    emit_detail(sink, now, status, |out, mode| {
        if mode == Mode::Json {
            return Ok(());
        }
        let at = |at: Option<Timestamp>| at.map_or_else(|| String::from("never"), short);
        let stands = match status.summaries {
            "on" => "on, no chat summarised yet",
            other => &other.replace('_', " "),
        };
        match status.problem {
            Some(problem) => writeln!(out, "summaries:    {stands} ({problem})")?,
            None => writeln!(out, "summaries:    {stands}")?,
        }
        if let Some(worker) = &status.worker {
            write_worker(out, worker)?;
        }
        if let Some(sign_in) = &status.sign_in {
            writeln!(
                out,
                "sign-in:      not usable ({}) · {}; {NOT_MASKED}",
                sign_in.code,
                one_line(&sign_in.detail)
            )?;
        }
        if let Some(profile) = &status.profile {
            write_profile(out, profile)?;
        }
        if let Some(since) = &status.profile_not_renewed_since {
            writeln!(out, "profile age:  not renewed since {since}")?;
        }
        writeln!(out, "last success: {}", at(status.last_success))?;
        writeln!(out, "waiting:      {}", status.waiting)?;
        writeln!(out, "last hook:    {}", at(status.last_hook))?;
        for chat in &status.failing {
            writeln!(
                out,
                "failing:      {} · {} in a row · {} · {}",
                chat.session,
                chat.failures,
                chat.error_code.as_deref().unwrap_or("unknown"),
                at(chat.at)
            )?;
        }
        if status.unfinished > 0 {
            writeln!(out, "unfinished:   {}", status.unfinished)?;
        }
        if status.ended_unread > 0 {
            writeln!(
                out,
                "ended unread: {} in the last {} days: no transcript came back; records and \
                 saved messages are as they were",
                status.ended_unread,
                ENDED_SHOWN.whole_days()
            )?;
        }
        // A step can name a path: one line each, whatever the path holds.
        for step in &status.next {
            writeln!(out, "next:         {}", one_line(step))?;
        }
        Ok(())
    })
}

/// Render `scribe status --check`: the four parts of one confined run.
pub(crate) fn show_check<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    check: &Check,
) -> Result {
    emit_detail(sink, now, check, |out, mode| {
        if mode == Mode::Json {
            return Ok(());
        }
        for (name, part) in [
            ("sign-in:", &check.sign_in),
            ("sandbox:", &check.sandbox),
            ("provider:", &check.provider),
            ("answer:", &check.answer),
        ] {
            write_part(out, name, part)?;
        }
        Ok(())
    })
}

/// Render where a provider's summary switch stands.
pub(crate) fn show_summaries<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    switched: &scribe_core::app::work::Switched,
) -> Result {
    emit_detail(sink, now, switched, |out, mode| {
        if mode != Mode::Json {
            let stands = switched.summaries.replace('_', " ");
            writeln!(out, "{}\t{stands}", switched.provider)?;
        }
        Ok(())
    })
}

/// Render who writes the profile.
pub(crate) fn show_profile_writer<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    chosen: &scribe_core::app::work::Chosen,
) -> Result {
    emit_detail(sink, now, chosen, |out, mode| {
        if mode != Mode::Json {
            writeln!(out, "profile\t{}", chosen.profile)?;
        }
        Ok(())
    })
}

/// The failure a switch ends with when the service manager refused what
/// was asked of it for the timer's job: reported after where the switch
/// stands, which the command did set (STD-01 R20).
pub(crate) fn timer_failure(
    switched: &scribe_core::app::work::Switched,
) -> Option<crate::error::CliError> {
    let timer = &switched.timer;
    if !timer.failed {
        return None;
    }
    let stands = if switched.summaries == "on" {
        "summaries are on, but no timer runs"
    } else {
        "summaries are off, but the timer's job was not unloaded"
    };
    Some(CliError::TimerFailed(
        timer.code.unwrap_or("timer_failed"),
        format!(
            "{stands}: {}; {}",
            timer
                .detail
                .as_deref()
                .unwrap_or("the service manager failed"),
            timer.fix.as_deref().unwrap_or_default()
        ),
    ))
}

/// The failure `summary off --forget-sign-in` ends with when the sign-in
/// file could not be deleted: reported after where the switch stands,
/// which the command did set (STD-01 R20).
pub(crate) fn sign_in_left(switched: &scribe_core::app::work::Switched) -> Option<CliError> {
    let sign_in = switched.sign_in.as_ref()?;
    // An unusable sign-in that `summary on` found has a code too, and
    // is a notice: the switch was the command's whole task.
    if sign_in.state != "left" {
        return None;
    }
    let code = sign_in.code?;
    Some(CliError::SignInLeft(
        code,
        format!(
            "summaries are {}, but Scribe's copy of the sign-in is not deleted: {}; {}",
            switched.summaries.replace('_', " "),
            sign_in.detail.as_deref().unwrap_or_default(),
            sign_in.fix.as_deref().unwrap_or_default()
        ),
    ))
}

/// Render what one worker did.
pub(crate) fn show_worked<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    report: &scribe_core::app::work::Report,
) -> Result {
    emit_detail(sink, now, report, |out, mode| {
        if mode == Mode::Json {
            return Ok(());
        }
        writeln!(out, "{:<13} {}", "provider:", report.provider)?;
        let status = report.status.replace('_', " ");
        match &report.detail {
            Some(detail) if report.code.is_none() => {
                writeln!(out, "{:<13} {status} · {detail}", "status:")?;
            }
            _ => writeln!(out, "{:<13} {status}", "status:")?,
        }
        if report.status != "done" {
            return Ok(());
        }
        writeln!(
            out,
            "{:<13} {} written, {} failed",
            "windows:", report.written, report.failed
        )?;
        writeln!(
            out,
            "{:<13} {} ({} today)",
            "calls:", report.calls, report.calls_today
        )?;
        writeln!(out, "{:<13} {}", "waiting:", report.waiting)?;
        // Only the worker of the hour reads on, and says so.
        if let Some(looked) = report.caught_up {
            writeln!(
                out,
                "{:<13} {} typed messages saved, {} of {} chats not read",
                "caught up:",
                looked.messages,
                looked.failed,
                looked.chats + looked.failed
            )?;
        }
        // Only the worker of the week writes the profile, and says so.
        if let Some(profile) = report.profile {
            writeln!(out, "{:<13} {}", "profile:", profile.replace('_', " "))?;
        }
        match (report.code, &report.detail) {
            // The detail of a pause names the sign-in's path.
            (Some(code), Some(detail)) => {
                writeln!(out, "{:<13} {code} · {}", "stopped:", one_line(detail))?;
            }
            (Some(code), None) => writeln!(out, "{:<13} {code}", "stopped:")?,
            (None, _) => {}
        }
        Ok(())
    })
}

/// One part of `--check`: `ok`, or its code, what was found and the fix.
/// What was found and the fix can name a path, or quote a provider: each
/// stays one line, whatever it holds.
fn write_part(out: &mut impl std::fmt::Write, name: &str, part: &Part) -> std::fmt::Result {
    let detail = part.detail.as_deref().map(one_line);
    match (part.code, &detail) {
        (None, None) => writeln!(out, "{name:<13} ok")?,
        (None, Some(detail)) => writeln!(out, "{name:<13} ok · {detail}")?,
        (Some(code), None) => writeln!(out, "{name:<13} {code}")?,
        (Some(code), Some(detail)) => writeln!(out, "{name:<13} {code} · {detail}")?,
    }
    if let Some(fix) = &part.fix {
        writeln!(out, "{:<13} {}", "fix:", one_line(fix))?;
    }
    Ok(())
}
