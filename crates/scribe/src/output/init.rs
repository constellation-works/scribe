//! Payloads and rendering for `scribe init`.

use serde::Serialize;
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::{Sink, notice};
use super::common::table::{Result, one_line};
use super::status;

/// What is said when this scribe wrote and loaded the timer's job again.
const TIMER_RELOADED: &str = "the timer of `scribe work` was written and loaded again: the job \
    installed was another version's";

/// What `scribe init` did about summaries after its own work
/// (docs/design/worker/2_design.md §6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct InitSummaries {
    /// Whether the user was asked and answered.
    pub(crate) asked: bool,
    /// Where the provider's switch stands after init: `on`, `off`, or
    /// `never_set`.
    pub(crate) state: &'static str,
    /// Whether init changed anything about summaries.
    pub(crate) changed: bool,
    /// What the switch returned where init set it, as `summaries on`
    /// shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) switch: Option<Box<scribe_core::app::work::Switched>>,
    /// Lines for stderr.
    #[serde(skip)]
    pub(crate) notices: Vec<String>,
}

/// Init's report as one JSON object: its own fields as they were, and
/// `summaries` where they are part of the report.
#[derive(Serialize)]
struct Shown<'a> {
    #[serde(flatten)]
    report: &'a scribe_core::app::init::InitReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    summaries: Option<&'a InitSummaries>,
}

/// Render scaffold artifacts and actionable next steps without claiming
/// capture. `summaries` is what init did about them where that is part of
/// this report, and `None` where it follows as an output of its own.
pub(crate) fn emit<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    report: &scribe_core::app::init::InitReport,
    summaries: Option<&InitSummaries>,
) -> Result {
    if let Some(timer) = &report.timer {
        notice(sink, &timer_notice(timer));
    }
    for text in summaries.iter().flat_map(|summaries| &summaries.notices) {
        notice(sink, text);
    }
    sink.emit_text(&Shown { report, summaries }, |shown| {
        let report = shown.report;
        let mut text = String::new();
        for file in &report.files {
            text.push_str(&format!("{}\t{}\n", file.status, file.path.display()));
        }
        if report.recorded {
            text.push_str(&format!("recorded\t{}\n", report.target.display()));
        }
        for step in &report.next {
            text.push_str(step);
            text.push('\n');
        }
        text
    })
}

/// Render what init did about summaries after its report: its lines on
/// stderr, and the switch as `summaries on` shows it where init set it.
pub(crate) fn emit_summaries<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    summaries: &InitSummaries,
) -> Result {
    for text in &summaries.notices {
        notice(sink, text);
    }
    match &summaries.switch {
        Some(switched) => status::show_summaries(sink, now, switched),
        None => Ok(()),
    }
}

/// One line on what became of the timer's job: loaded again, or why no
/// timer runs now and the step that brings it back.
fn timer_notice(timer: &scribe_core::app::session::TimerState) -> String {
    if timer.code.is_none() {
        return String::from(TIMER_RELOADED);
    }
    let detail = timer.detail.as_deref().unwrap_or_default();
    let fix = timer.fix.as_deref().unwrap_or_default();
    one_line(&format!(
        "the timer of `scribe work` could not be loaded again, so no timer runs: {detail}; {fix}"
    ))
}
