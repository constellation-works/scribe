//! Payloads and rendering for `scribe init`.

use std::io::Write;

use super::common::console::Sink;
use super::common::table::Result;

/// Render scaffold artifacts and actionable next steps without claiming capture.
pub(crate) fn emit<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    report: &scribe_core::app::init::InitReport,
) -> Result {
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
