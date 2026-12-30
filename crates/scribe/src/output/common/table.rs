//! Shared table building and cell formatting helpers for list and report views.

use cw_cli::{Cell as KitCell, Column, Mode, Role, Table};
use scribe_core::ShortIds;
use std::borrow::Cow;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

/// The kit's result of a write; the binary's error wraps its failure.
pub(crate) type Result = cw_cli::Result<()>;

/// One cell of a row as scribe builds it: its text, which the plain line and
/// the detail view read back, and what its color means.
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    /// The text; an absent value is `-`, never empty (STD-01 R14), except in a
    /// continuation row.
    pub(crate) text: String,
    /// Semantic color role.
    pub(crate) role: Role,
}

impl Cell {
    /// A cell with no emphasis.
    pub(crate) fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            role: Role::Neutral,
        }
    }
}

/// The invocation's time, to print a time in the one short UTC form.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock(pub(crate) OffsetDateTime);

impl Clock {
    /// `at` as [`short_time`] reads it against this time.
    pub(crate) fn time(self, at: OffsetDateTime) -> String {
        short_time(at, self.0)
    }
}

pub(crate) fn left(header: &'static str) -> Column {
    Column::new(header)
}

pub(crate) fn right(header: &'static str) -> Column {
    Column::new(header).right()
}

pub(crate) fn cut(header: &'static str) -> Column {
    Column::new(header).truncatable()
}

/// The kit table for `rows`. In a table a cell holding `-` or nothing is an
/// absent value: it shows as `-` (STD-01 R14), and on a terminal the kit
/// leaves out a column with no value in any row. A row whose first cell is
/// empty continues the row above it (a proposal's quote line), so its blanks
/// stay blank; they hold no value and keep no column.
pub(crate) fn table(mode: Mode, columns: Vec<Column>, rows: Vec<Vec<Cell>>) -> Table {
    let mut table = Table::new(columns);
    for row in rows {
        let continuation = row.first().is_some_and(|cell| cell.text.is_empty());
        table.push(row.into_iter().map(|cell| {
            let absent = cell.text == "-" || (cell.text.is_empty() && !continuation);
            let kit = if absent && mode == Mode::Table {
                KitCell::absent()
            } else {
                KitCell::new(cell.text)
            };
            kit.role(cell.role)
        }));
    }
    table
}

/// Display names for non-JSON output; JSON retains provider ids.
pub(crate) fn table_shorts(mode: Mode, shorts: &ShortIds) -> Option<&ShortIds> {
    (mode != Mode::Json).then_some(shorts)
}

/// The ids a list renders for `mode`: prefix-only session ids in a table, the
/// display ids on other non-JSON output, and none in JSON (provider ids).
pub(crate) fn list_shorts(mode: Mode, shorts: &ShortIds) -> Option<Cow<'_, ShortIds>> {
    if mode == Mode::Table {
        Some(Cow::Owned(shorts.prefixes_only()))
    } else {
        table_shorts(mode, shorts).map(Cow::Borrowed)
    }
}

/// A session id in its display form when `shorts` is set.
pub(crate) fn shown_id(id: &str, shorts: Option<&ShortIds>) -> String {
    shorts.map_or_else(|| id.to_owned(), |short| short.display(id).to_owned())
}

/// Render a session citation without changing its segment suffix.
pub(crate) fn shown_cite(cite: &str, shorts: &ShortIds) -> String {
    let Some(session) = cite.strip_prefix("session:") else {
        return cite.to_owned();
    };
    let (id, suffix) = session
        .split_once('#')
        .map_or((session, ""), |(id, _)| (id, &session[id.len()..]));
    format!("session:{}{suffix}", shorts.display(id))
}

/// One tab-separated line, no header, no color (STD-01 R9). Free text is
/// flattened to one line by [`one_line`]; `--json` and `show` carry it
/// verbatim.
pub(crate) fn plain_line(cells: &[Cell]) -> String {
    let texts: Vec<&str> = cells.iter().map(|cell| cell.text.as_str()).collect();
    texts.join("\t")
}

/// Free text on one line: every run of whitespace, tabs and line breaks
/// included, becomes one space, so a record never spans fields or lines.
/// Empty text is `-` (STD-01 R14).
pub(crate) fn one_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        String::from("-")
    } else {
        flat
    }
}

pub(crate) fn or_dash(text: &str) -> &str {
    if text.is_empty() { "-" } else { text }
}

pub(crate) fn joined(items: &[String]) -> String {
    if items.is_empty() {
        String::from("-")
    } else {
        items.join(",")
    }
}

pub(crate) fn yes_no(flag: bool) -> &'static str {
    if flag { "yes" } else { "no" }
}

pub(crate) fn due_role(due: bool) -> Role {
    if due { Role::Warn } else { Role::Neutral }
}

pub(crate) fn timestamp(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_else(|_| String::from("-"))
}

/// A human view's time, the one short UTC form of the whole CLI (STD-01 R38):
/// `HH:MM` for a time on `now`'s UTC day, `MM-DD HH:MM` for any other day.
/// Sorting, plain output and JSON use the full instant ([`timestamp`]); plain
/// is the piped form (STD-01 R9), so it never depends on today's date.
/// A record's offset can put its UTC time outside the supported range, which
/// has no short form; a view shows `-` there rather than panicking.
pub(crate) fn short_time(at: OffsetDateTime, now: OffsetDateTime) -> String {
    let (Some(at), Some(now)) = (
        at.checked_to_offset(UtcOffset::UTC),
        now.checked_to_offset(UtcOffset::UTC),
    ) else {
        return String::from("-");
    };
    let clock = format!("{:02}:{:02}", at.hour(), at.minute());
    if at.date() == now.date() {
        clock
    } else {
        format!("{:02}-{:02} {clock}", u8::from(at.month()), at.day())
    }
}

/// A UTC day for a heading a person reads: `23 Nov 2026`, or `-` when the
/// offset puts the UTC time outside the supported range.
pub(crate) fn day(at: OffsetDateTime) -> String {
    let Some(at) = at.checked_to_offset(UtcOffset::UTC) else {
        return String::from("-");
    };
    let date = at.date();
    let month = date.month().to_string();
    format!("{} {} {}", date.day(), &month[..3], date.year())
}

/// A list cell's time: [`short_time`] in table mode (on a terminal, or with
/// `--format table` on a pipe), the full instant ([`timestamp`]) otherwise.
pub(crate) fn list_timestamp(at: OffsetDateTime, mode: Mode, now: OffsetDateTime) -> String {
    if mode == Mode::Table {
        short_time(at, now)
    } else {
        timestamp(at)
    }
}

pub(crate) fn optional_list_timestamp(
    at: Option<OffsetDateTime>,
    mode: Mode,
    now: OffsetDateTime,
) -> String {
    at.map(|at| list_timestamp(at, mode, now))
        .unwrap_or_else(|| String::from("-"))
}

/// [`short_time`] of a stored RFC 3339 stamp; `-` when it does not parse.
pub(crate) fn short_time_string(value: &str, now: OffsetDateTime) -> String {
    OffsetDateTime::parse(value, &Rfc3339)
        .map(|at| short_time(at, now))
        .unwrap_or_else(|_| String::from("-"))
}
