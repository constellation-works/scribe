//! Payloads and rendering for `scribe update`.

use scribe_core::app::update::UpdateReport;
use std::io::Write;

use super::common::console::Sink;
use super::common::table::Result;

/// Render the executable's line, one line per project, one per receipt the
/// scribe root has no record of, then the steps left.
pub(crate) fn emit<O: Write, E: Write>(sink: &mut Sink<O, E>, report: &UpdateReport) -> Result {
    sink.emit_text(report, |report| {
        let mut text = format!(
            "{}\tscribe {} -> {}\t{}\n",
            kebab(&report.binary),
            report.running,
            report.release,
            report.executable.display()
        );
        for project in &report.projects {
            text.push_str(&format!(
                "{}\t{}\t{}\n",
                kebab(&project.status),
                project.provider,
                project.target.display()
            ));
        }
        for project in &report.unrecorded {
            text.push_str(&format!(
                "unrecorded\t{}\t{}\n",
                project.provider,
                project.target.display()
            ));
        }
        for step in &report.next {
            text.push_str(step);
            text.push('\n');
        }
        text
    })
}

/// A status as its `--json` spelling.
fn kebab(status: &impl serde::Serialize) -> String {
    serde_json::to_value(status)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}
