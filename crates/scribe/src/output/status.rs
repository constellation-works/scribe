//! Payload and rendering for `scribe status`.

use cw_cli::Mode;
use scribe_core::app::session::{Cause, Health};
use scribe_core::app::work::{Check, Part};
use serde::Serialize;
use std::fmt::Write as _;
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::Sink;
use super::common::detail::emit_detail;
use super::common::record::Timestamp;
use super::common::table::{Result, one_line};

/// The step that tries every part of Scribe's own run, for a provider
/// whose summaries are on.
const CHECK: &str = "Check every part of Scribe's own run on this machine: scribe status --check";

/// The second way out of a pause, for a refusal that was not the sign-in's
/// fault.
const END_PAUSE: &str = "If `scribe status --check` finds every part in order, end the pause: \
                         scribe summaries on";

/// The step that runs Scribe's own worker by hand, for a provider whose
/// summaries are on: Orbit's plugin gets no work for it.
const WORK: &str = "Run Scribe's worker and read what it reports: scribe work";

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
    /// `signin_expired`, `no_pass_ran` or `passes_failing`; `null` when
    /// nothing needs attention.
    pub(crate) problem: Option<&'static str>,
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
    /// What to do next, in order.
    pub(crate) next: Vec<String>,
}

impl StatusPayload {
    /// The payload of `health`.
    pub(crate) fn new(health: &Health) -> Self {
        let problem = health.cause();
        Self {
            problem: problem.map(Cause::code),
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
            next: next(health, problem),
        }
    }
}

fn next(health: &Health, problem: Option<Cause>) -> Vec<String> {
    let mut steps = summary_steps(health, problem);
    if health.unfinished > 0 {
        steps.push(String::from(
            "Save the typed messages no hook saved: scribe session catch-up",
        ));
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
                "Upgrade Scribe's Orbit plugin to this Scribe's version, from a checkout of the same release: orbit plugin upgrade scribe <checkout>/plugin/.orbit-plugin --grant fs",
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
        None if health.last_success.is_none() => vec![String::from(
            "No chat was ever summarised here. Type /scribe on in a chat to record it.",
        )],
        None => Vec::new(),
    }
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
        let at = |at: Option<Timestamp>| {
            at.map_or_else(
                || String::from("never"),
                |at| format!("{} {:02}:{:02}Z", at.date(), at.hour(), at.minute()),
            )
        };
        writeln!(
            out,
            "summaries:    {}",
            match status.problem {
                Some("signin_expired") => "paused (signin_expired)",
                Some("no_pass_ran") => "stopped (no_pass_ran)",
                Some(_) => "failing (passes_failing)",
                None if status.last_success.is_none() => "never ran",
                None => "working",
            }
        )?;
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
    Some(crate::error::CliError::TimerFailed(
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
fn write_part(out: &mut impl std::fmt::Write, name: &str, part: &Part) -> std::fmt::Result {
    match (part.code, &part.detail) {
        (None, None) => writeln!(out, "{name:<13} ok")?,
        (None, Some(detail)) => writeln!(out, "{name:<13} ok · {detail}")?,
        (Some(code), None) => writeln!(out, "{name:<13} {code}")?,
        (Some(code), Some(detail)) => writeln!(out, "{name:<13} {code} · {detail}")?,
    }
    if let Some(fix) = &part.fix {
        writeln!(out, "{:<13} {fix}", "fix:")?;
    }
    Ok(())
}
