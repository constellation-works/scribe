//! Payloads and rendering for `scribe init`.

use serde::Serialize;
use std::io::Write;

use super::common::console::{Sink, notice};
use super::common::table::{Result, one_line};

/// What is said when this scribe wrote and loaded the timer's job again.
const TIMER_RELOADED: &str = "the timer of `scribe summary run` was written and loaded again: \
    the job installed was another version's";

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
    /// What the switch returned where init set it, as `summary on`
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

/// Say on stderr what init did about summaries, after its report.
pub(crate) fn say_summaries<O: Write, E: Write>(sink: &mut Sink<O, E>, summaries: &InitSummaries) {
    for text in &summaries.notices {
        notice(sink, text);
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
        "the timer of `scribe summary run` could not be loaded again, so no timer runs: {detail}; {fix}"
    ))
}
