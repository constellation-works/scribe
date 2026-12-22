//! Shared detail-view builder and field formatting helpers for single-record
//! output (STD-01 R15).

use cw_cli::{Mode, Role, Sink, TextSpan, wrap};
use serde::Serialize;
use std::fmt::{self, Write as _};
use std::io::Write;
use time::OffsetDateTime;

use super::table::Clock;

/// The width of the detail view's label column.
const LABEL_WIDTH: usize = 12;

/// A detail view under construction: text in order, a span at a time, so a
/// value can carry the role that colors it. The kit escapes each span.
pub(crate) struct Detail {
    spans: Vec<TextSpan>,
    /// The terminal's width when the view wraps its values, else `None`.
    width: Option<usize>,
    /// The invocation's time, which decides whether a time is today's.
    now: OffsetDateTime,
}

impl Detail {
    /// The invocation's time, which a builder reads before it writes a field
    /// so the value can be formatted while the view is borrowed mutably.
    pub(crate) fn clock(&self) -> Clock {
        Clock(self.now)
    }

    /// The width values wrap to, or `None` when they are never wrapped.
    pub(crate) fn width(&self) -> Option<usize> {
        self.width
    }

    /// `text` in `role`'s color where color is on.
    pub(crate) fn styled(&mut self, text: &str, role: Role) {
        self.spans.push(TextSpan::new(text).role(role));
    }

    /// `text` and a line break, wrapped at word boundaries with no indent;
    /// a section body.
    pub(crate) fn body(&mut self, text: &str) -> fmt::Result {
        let text = wrap_lines(text, self.width, 0);
        writeln!(self, "{text}")
    }

    fn into_spans(self) -> Vec<TextSpan> {
        self.spans
    }
}

impl fmt::Write for Detail {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.spans.push(TextSpan::new(s));
        Ok(())
    }
}

/// Emit one record as JSON in JSON mode or via a built [`Detail`] view in
/// human modes. The detail view never truncates: it is where a truncated table
/// cell is read in full (STD-01 R15).
pub(crate) fn emit_detail<O, E, T, F>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    payload: &T,
    build: F,
) -> cw_cli::Result<()>
where
    O: Write,
    E: Write,
    T: Serialize,
    F: FnOnce(&mut Detail, Mode) -> fmt::Result,
{
    emit(sink, now, payload, None, build)
}

/// [`emit_detail`] for a view whose values wrap to the terminal's width: at
/// word boundaries, each later line under the value's start. With no width
/// (a pipe) nothing wraps (docs/design/0-scribe/specs/terminal-tables.md §3).
pub(crate) fn emit_wrapped_detail<O, E, T, F>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    payload: &T,
    build: F,
) -> cw_cli::Result<()>
where
    O: Write,
    E: Write,
    T: Serialize,
    F: FnOnce(&mut Detail, Mode) -> fmt::Result,
{
    let width = sink.terminal().width();
    emit(sink, now, payload, width, build)
}

fn emit<O, E, T, F>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    payload: &T,
    width: Option<usize>,
    build: F,
) -> cw_cli::Result<()>
where
    O: Write,
    E: Write,
    T: Serialize,
    F: FnOnce(&mut Detail, Mode) -> fmt::Result,
{
    let mode = sink.terminal().mode();
    let mut detail = Detail {
        spans: Vec::new(),
        width,
        now,
    };
    // Json mode writes the payload and never reads the view.
    if mode != Mode::Json {
        // Writing to a `Detail` cannot fail.
        let _ = build(&mut detail, mode);
    }
    sink.emit_text_spans(payload, |_| detail.into_spans())
}

/// `label  value`, with continuation lines indented under the value. A label
/// as long as the column or longer is followed by one space, never run into
/// its value.
pub(crate) fn field(out: &mut Detail, label: &str, value: &str) -> fmt::Result {
    field_role(out, label, value, Role::Neutral)
}

/// [`field`] with the value in `role`'s color where color is on.
pub(crate) fn field_role(out: &mut Detail, label: &str, value: &str, role: Role) -> fmt::Result {
    let width = LABEL_WIDTH.max(label.chars().count() + 1);
    // The kit only wraps with at least eight columns available. Give the
    // value a line of its own when the label would leave less room.
    if out
        .width
        .is_some_and(|terminal| terminal.saturating_sub(width) < 8)
    {
        writeln!(out, "{}", wrap_lines(label, out.width, 0))?;
        let value = wrap_lines(value, out.width, 0);
        out.spans.push(TextSpan::new(value).role(role));
        return writeln!(out);
    }
    write!(out, "{label:<width$}")?;
    let value = wrap_lines(value, out.width, width);
    out.spans.push(TextSpan::new(value).role(role));
    writeln!(out)
}

/// `text` with each of its lines wrapped by the kit to `width` columns, the
/// first of them after `indent` columns already written, and every later
/// line, wrapped or not, starting with `indent` spaces.
fn wrap_lines(text: &str, width: Option<usize>, indent: usize) -> String {
    let joiner = format!("\n{}", " ".repeat(indent));
    text.split('\n')
        .map(|line| wrap(line, width, indent))
        .collect::<Vec<_>>()
        .join(&joiner)
}

pub(crate) fn or_none(items: &[String]) -> String {
    if items.is_empty() {
        String::from("-")
    } else {
        items.join(", ")
    }
}

pub(crate) fn joined_lines(items: &[String]) -> String {
    if items.is_empty() {
        String::from("-")
    } else {
        items.join("\n")
    }
}
