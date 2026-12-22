//! Full message bodies and their coverage and continuation, and the
//! terminal listing that groups turns by session.

use cw_cli::{Mode, Sink, wrap};
use scribe_core::ShortIds;
use scribe_core::app::message::{Outcome, Turn};
use scribe_core::message::MessageFidelity;
use std::fmt::{self, Write as _};
use std::io::Write;
use time::{Date, OffsetDateTime, UtcOffset};

use super::common::detail::{Detail, emit_detail, emit_wrapped_detail};
use super::common::table::one_line;

/// The lines kept from each end of a long turn in a terminal listing. A
/// provider can put attachments first and the typed words last.
const TURN_ENDS: usize = 3;

/// How far a turn's words sit under its line.
const INDENT: usize = 6;

/// The commands a terminal listing names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listing {
    /// `message show`, ready for a message id.
    pub(crate) show: String,
    /// The next page, when there is one.
    pub(crate) next: Option<String>,
}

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

/// `message list`: on a terminal one heading per session, then each turn's
/// time, speaker and whole id over its wrapped words. A pipe and `--json`
/// keep the full record that [`emit`] prints.
pub(super) fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    page: &Outcome,
    listing: &Listing,
) -> cw_cli::Result<()> {
    if sink.terminal().mode() != Mode::Table {
        return emit(sink, now, page);
    }
    let shorts = shorts.prefixes_only();
    emit_wrapped_detail(sink, now, page, |out, _| {
        for warning in &page.warnings {
            writeln!(out, "{warning}")?;
        }
        let mut last = None;
        for turn in &page.messages {
            let session = &turn.record.session;
            let at = turn.record.at.to_offset(UtcOffset::UTC);
            let same = last.is_some_and(|(id, _)| id == session);
            if !same {
                if last.is_some() {
                    writeln!(out)?;
                }
                let mut words = vec![shorts.display(session.as_str()).to_owned()];
                if let Some(heading) = page.headings.get(session) {
                    if !heading.title.trim().is_empty() {
                        words.push(one_line(&heading.title));
                    }
                    words.push(heading.project.clone());
                }
                words.push(day(at.date()));
                let line = wrap(&words.join("  "), out.width(), 2);
                writeln!(out, "{line}")?;
            } else if last.is_some_and(|(_, date)| date != at.date()) {
                writeln!(out, "  {}", day(at.date()))?;
            }
            last = Some((session, at.date()));
            row(out, turn, at, listing)?;
        }
        if !page.messages.is_empty() {
            writeln!(out)?;
        }
        if !page.gaps.is_empty() {
            let line = format!("No stored message for {}", page.gaps.join(", "));
            out.body(&line)?;
        }
        write!(out, "{}", count(page))?;
        if let Some(next) = &listing.next {
            write!(out, "; next page: {next}")?;
        }
        writeln!(out)
    })
}

fn row(out: &mut Detail, turn: &Turn, at: OffsetDateTime, listing: &Listing) -> fmt::Result {
    let item = &turn.record;
    write!(
        out,
        "  {:02}:{:02}  {}  {}",
        at.hour(),
        at.minute(),
        item.role.as_str(),
        item.message
    )?;
    match item.fidelity {
        MessageFidelity::Stored => {}
        MessageFidelity::Masked => write!(out, "  (secrets masked)")?,
        MessageFidelity::Unknown => write!(out, "  (may differ from the original)")?,
    }
    writeln!(out)?;
    let pad = " ".repeat(INDENT);
    let room = out.width().map(|width| width.saturating_sub(INDENT));
    let wrapped = wrap(item.text.trim(), room, 0);
    let lines: Vec<&str> = wrapped.lines().map(str::trim_end).collect();
    // Leaving out one line would save nothing: the note takes its place.
    let left_out = match lines.len().saturating_sub(2 * TURN_ENDS) {
        0 | 1 => 0,
        more => more,
    };
    for (index, line) in lines.iter().enumerate() {
        if left_out > 0 && (TURN_ENDS..TURN_ENDS + left_out).contains(&index) {
            if index == TURN_ENDS {
                writeln!(
                    out,
                    "{pad}[{left_out} more lines: {} {}]",
                    listing.show,
                    scribe_core::shell_word(&item.message)
                )?;
            }
        } else if line.is_empty() {
            writeln!(out)?;
        } else {
            writeln!(out, "{pad}{line}")?;
        }
    }
    let mut cited: Vec<&str> = turn
        .passages
        .iter()
        .filter_map(|evidence| evidence.entry.as_deref())
        .collect();
    cited.dedup();
    if !cited.is_empty() {
        writeln!(out, "{pad}cited by {}", cited.join(", "))?;
    }
    Ok(())
}

/// `23 Nov 2026`.
fn day(date: Date) -> String {
    let month = date.month().to_string();
    format!("{} {} {}", date.day(), &month[..3], date.year())
}

/// How many of the matching messages this page holds, and which.
fn count(page: &Outcome) -> String {
    let [start, end] = page.range;
    match (page.total, start) {
        (0, _) => String::from("No messages"),
        (1, _) => String::from("1 message"),
        (total, 0) if end == total => format!("{total} messages"),
        (total, 0) => format!("{end} of {total} messages"),
        (total, _) => format!("messages {} to {end} of {total}", start + 1),
    }
}
