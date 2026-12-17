//! Full message bodies and their coverage and continuation.

use cw_cli::Sink;
use scribe_core::app::message::Outcome;
use std::fmt::Write as _;
use std::io::Write;
use time::OffsetDateTime;

use super::common::detail::emit_detail;

pub(super) fn emit<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    page: &Outcome,
) -> cw_cli::Result<()> {
    emit_detail(sink, now, page, |out, _| {
        for warning in &page.warnings {
            writeln!(out, "{warning}")?;
        }
        for turn in &page.messages {
            let item = &turn.record;
            writeln!(
                out,
                "{} {}  {}  {}  {}  {:?}  {:?}",
                item.session,
                item.message,
                item.role.as_str(),
                item.at,
                turn.reason,
                item.fidelity,
                item.order
            )?;
            for evidence in &turn.passages {
                let passage = &evidence.passage;
                write!(out, "  bytes {}..{}", passage.start, passage.end)?;
                if let Some(entry) = &evidence.entry {
                    write!(out, "  {entry}")?;
                }
                writeln!(out)?;
                for (label, reference) in [
                    ("instruction", &evidence.instruction),
                    ("approval", &evidence.approval),
                ] {
                    if let Some(link) = reference {
                        writeln!(
                            out,
                            "  {label} {} {} {}..{}",
                            link.session, link.message, link.start, link.end
                        )?;
                    }
                }
            }
            writeln!(out, "{}", item.text)?;
        }
        for entry in &page.gaps {
            writeln!(out, "Unresolved citation for {entry}")?;
        }
        writeln!(
            out,
            "Turns {}..{} of {} ({} pages remaining)",
            page.range[0], page.range[1], page.total, page.remaining_pages
        )?;
        writeln!(
            out,
            "Assistant turns retained only when cited. Pending sessions {}. Incomplete coverage {}.",
            page.pending_indexing.len(),
            page.incomplete_coverage.len()
        )?;
        if let Some(cursor) = &page.next_cursor {
            writeln!(out, "--cursor {cursor}")?;
        }
        Ok(())
    })
}
