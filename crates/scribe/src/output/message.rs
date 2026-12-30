//! Full message bodies and their coverage and continuation off a terminal,
//! and the terminal layout that groups turns by session.

use cw_cli::{Mode, Sink, wrap};
use scribe_core::ShortIds;
use scribe_core::app::message::{Holders, Outcome, Turn};
use scribe_core::message::MessageFidelity;
use std::fmt::{self, Write as _};
use std::io::Write;
use time::{OffsetDateTime, UtcOffset};

use super::common::detail::{Detail, emit_detail, emit_wrapped_detail};
use super::common::replay::show_command;
use super::common::table::{day, one_line};

/// The lines kept from each end of a long turn in a terminal listing. A
/// provider can put attachments first and the typed words last.
const TURN_ENDS: usize = 3;

/// How far a turn's words sit under its line.
const INDENT: usize = 6;

/// The commands a terminal listing names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listing {
    /// `scribe` as the caller must run it to read the same store.
    pub(crate) program: String,
    /// The sessions that hold each listed message id.
    pub(crate) holders: Holders,
    /// Turns on a page.
    pub(crate) limit: usize,
    /// The command for the next page, when there is one.
    pub(crate) next: Option<String>,
}

/// The full record: what a pipe and `--json` carry.
fn record<O: Write, E: Write>(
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

/// On a terminal, one heading per session, then each turn's time, speaker and
/// whole id over its wrapped words. A `listing` also shortens long turns and
/// ends with its count; `message show` (none) prints its turns whole. A pipe
/// and `--json` keep the full [`record`].
pub(super) fn emit<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    page: &Outcome,
    listing: Option<&Listing>,
) -> cw_cli::Result<()> {
    if sink.terminal().mode() != Mode::Table {
        return record(sink, now, page);
    }
    let shorts = shorts.prefixes_only();
    let context = page.messages.iter().any(|turn| turn.context);
    emit_wrapped_detail(sink, now, page, |out, _| {
        for warning in &page.warnings {
            writeln!(out, "{warning}")?;
        }
        let mut last = None;
        for turn in &page.messages {
            let session = &turn.record.session;
            let at = turn.record.at.checked_to_offset(UtcOffset::UTC);
            let date = at.map(OffsetDateTime::date);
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
                words.push(at.map_or_else(|| String::from("-"), day));
                let line = wrap(&words.join("  "), out.width(), 2);
                writeln!(out, "{line}")?;
            } else if last.is_some_and(|(_, prev)| prev != date) {
                writeln!(out, "  {}", at.map_or_else(|| String::from("-"), day))?;
            }
            last = Some((session, date));
            // Among neighbours, point at the turn that was asked for.
            let mark = if context && !turn.context { ">" } else { " " };
            row(out, turn, at, mark, listing)?;
        }
        let Some(listing) = listing else {
            return Ok(());
        };
        if !page.messages.is_empty() {
            writeln!(out)?;
        }
        if !page.gaps.is_empty() {
            let line = format!("No stored message for {}", page.gaps.join(", "));
            out.body(&line)?;
        }
        write!(out, "{}", count(page, listing.limit))?;
        if let Some(next) = &listing.next {
            write!(out, "; next: {next}")?;
        }
        writeln!(out)
    })
}

fn row(
    out: &mut Detail,
    turn: &Turn,
    at: Option<OffsetDateTime>,
    mark: &str,
    listing: Option<&Listing>,
) -> fmt::Result {
    let item = &turn.record;
    match at {
        Some(at) => write!(
            out,
            "{mark} {:02}:{:02}  {}  {}",
            at.hour(),
            at.minute(),
            item.role.as_str(),
            item.message
        )?,
        None => write!(out, "{mark} -  {}  {}", item.role.as_str(), item.message)?,
    }
    match item.fidelity {
        MessageFidelity::Stored => {}
        MessageFidelity::Masked => write!(out, "  (secrets masked)")?,
        MessageFidelity::Unknown => write!(out, "  (may differ from the original)")?,
    }
    writeln!(out)?;
    let pad = " ".repeat(INDENT);
    let room = out.width().map(|width| width.saturating_sub(INDENT));
    let wrapped = wrap(item.text.trim_matches('\n').trim_end(), room, 0);
    let lines: Vec<&str> = wrapped.lines().map(str::trim_end).collect();
    // Leaving out one line would save nothing: the note takes its place.
    let left_out = match lines.len().saturating_sub(2 * TURN_ENDS) {
        more if more > 1 && listing.is_some() => more,
        _ => 0,
    };
    for (index, line) in lines.iter().enumerate() {
        if left_out > 0 && (TURN_ENDS..TURN_ENDS + left_out).contains(&index) {
            if index == TURN_ENDS
                && let Some(listing) = listing
            {
                let session = listing
                    .holders
                    .get(&item.message)
                    .is_some_and(|held| held.len() > 1)
                    .then(|| item.session.as_str());
                match show_command(&listing.program, "message", session, 0, &item.message) {
                    Some(show) => writeln!(out, "{pad}[{left_out} more lines: {show}]")?,
                    None => writeln!(out, "{pad}[{left_out} more lines]")?,
                }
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

/// Which page this is, or how many messages when they all fit on it.
fn count(page: &Outcome, limit: usize) -> String {
    let pages = page.total.div_ceil(limit);
    match (page.total, page.range[0]) {
        (0, _) => String::from("No messages"),
        (1, _) => String::from("1 message"),
        (total, 0) if pages == 1 => format!("{total} messages"),
        (total, start) if start % limit == 0 => {
            format!("page {} of {pages}, {total} messages", start / limit + 1)
        }
        // A cursor taken with another --limit can start inside a page.
        (total, start) => format!("messages {} to {} of {total}", start + 1, page.range[1]),
    }
}
