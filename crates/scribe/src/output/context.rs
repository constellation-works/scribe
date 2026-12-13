//! Render sourced excerpts and inventory counts.

use cw_cli::Sink;
use scribe_core::app::context::Outcome;
use std::fmt::Write as _;
use std::io::Write;
use time::OffsetDateTime;

use super::common::detail::emit_detail;

pub(super) fn emit<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    result: &Outcome,
) -> cw_cli::Result<()> {
    emit_detail(sink, now, result, |out, _| match result {
        Outcome::Inventory(report) => {
            if !report.available {
                writeln!(out, "Store unavailable")?;
            }
            writeln!(out, "Self-contained turns ({} estimate)", report.method)?;
            for (kind, count) in &report.by_kind {
                writeln!(out, "{kind}  {}/{}", count.self_contained, count.total)?;
            }
            writeln!(
                out,
                "Total  {}/{}",
                report.counts.self_contained, report.counts.total
            )
        }
        Outcome::Discovery(found) => {
            writeln!(out, "Record layer  {}", found.status)?;
            for warning in &found.warnings {
                writeln!(out, "Unavailable route  {warning}")?;
            }
            for item in &found.dossiers {
                write!(out, "{}", item.cite)?;
                if let Some(span) = &item.passage {
                    write!(out, " {} bytes {}..{}", span.message, span.start, span.end)?;
                }
                if let Some(speaker) = item.speaker {
                    write!(out, " {}", speaker.as_str())?;
                }
                writeln!(
                    out,
                    "  {}",
                    item.routes.keys().copied().collect::<Vec<_>>().join(", ")
                )?;
                writeln!(out, "{}", item.text)?;
            }
            if found.truncated {
                writeln!(
                    out,
                    "More evidence available through message list or search"
                )?;
            }
            Ok(())
        }
    })
}
