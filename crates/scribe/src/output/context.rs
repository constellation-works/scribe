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
        Outcome::Rebuilt {
            layer,
            generation,
            sources,
            resumed,
        } => writeln!(
            out,
            "{layer} generation {generation}  {sources} sources  resumed {resumed}"
        ),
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
            if found.layers.contains(&"anchors") {
                writeln!(out, "Record and anchor layers  {}", found.status)?;
            } else {
                writeln!(out, "Record layer  {}", found.status)?;
            }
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
                if let Some(pointer) = &item.tentative {
                    writeln!(out, "Tentative  {pointer}")?;
                }
                if let Some(id) = &item.subject_id {
                    writeln!(
                        out,
                        "{id}  as of {}",
                        item.as_of.as_deref().unwrap_or_default()
                    )?;
                }
                if let Some(page) = &item.directory {
                    writeln!(
                        out,
                        "{}:{}  {} sources  {}",
                        page.subject.kind,
                        page.subject.value,
                        page.source_count,
                        page.citations.join(", ")
                    )?;
                    if let Some(manifest) = &page.manifest {
                        writeln!(out, "Declared by {manifest}")?;
                    }
                    writeln!(out, "Directory  {} of {}", page.shown, page.total)?;
                    for line in &page.lines {
                        writeln!(
                            out,
                            "{}  {}  {} as of {}  {} evidence  {}",
                            line.slot,
                            line.value,
                            line.state,
                            line.as_of,
                            line.evidence_count,
                            line.cite
                        )?;
                        if line.value_from > 0 || line.value_truncated {
                            writeln!(
                                out,
                                "  value from word {}{}",
                                line.value_from,
                                if line.value_truncated {
                                    ", continues at the cursor"
                                } else {
                                    ""
                                }
                            )?;
                        }
                        if let Some(id) = &line.subject_id {
                            writeln!(out, "  {id}")?;
                        }
                        if let Some(later) = &line.later_mentions {
                            writeln!(
                                out,
                                "  {}{} {}  {}",
                                later.count,
                                if later.truncated { "+" } else { "" },
                                later.label,
                                later.citations.join(", ")
                            )?;
                        }
                    }
                    if let Some(cursor) = &page.next_cursor {
                        writeln!(out, "Cursor  {cursor}")?;
                    }
                }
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
