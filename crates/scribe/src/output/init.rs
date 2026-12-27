//! Payloads and rendering for `scribe init`.

use std::io::Write;

use super::common::console::Sink;
use super::common::table::{Result, one_line};

/// What is said when this scribe wrote and loaded the timer's job again.
const TIMER_RELOADED: &str = "the timer of `scribe work` was written and loaded again: the job \
    installed was another version's";

/// Render scaffold artifacts and actionable next steps without claiming capture.
pub(crate) fn emit<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    report: &scribe_core::app::init::InitReport,
) -> Result {
    if let Some(timer) = &report.timer {
        super::common::console::notice(sink, &timer_notice(timer));
    }
    sink.emit_text(report, |report| {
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
