//! Payloads and rendering for `scribe entry mark`.

use cw_cli::{Column, Mode};
use scribe_core::ShortIds;
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::Sink;
use super::common::record::{WarningPayload, envelope};
use super::common::table::{
    Cell, Result, cut, left, list_timestamp, right, shown_id, table, table_shorts,
};

/// Render a `entry mark` result.
pub(crate) fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    items: &[scribe_core::annotation::MarkRecord],
    total: usize,
    warnings: &[WarningPayload],
) -> Result {
    let json = envelope("marks", items, total, warnings);
    let mode = sink.terminal().mode();
    sink.emit(&json, |_| {
        let rows = items
            .iter()
            .map(|record| mark_row(record, mode, now, table_shorts(mode, shorts)))
            .collect();
        table(mode, mark_columns(), rows)
    })
}

fn mark_columns() -> Vec<Column> {
    vec![
        left("SESSION"),
        cut("MESSAGE"),
        right("MARKER").optional(1),
        left("OUTCOME"),
        left("CODE"),
        right("ATTEMPTS").optional(0),
        left("AT"),
    ]
}

fn mark_row(
    record: &scribe_core::annotation::MarkRecord,
    mode: Mode,
    now: OffsetDateTime,
    shorts: Option<&ShortIds>,
) -> Vec<Cell> {
    vec![
        Cell::plain(shown_id(record.session.as_str(), shorts)),
        Cell::plain(record.message.clone()),
        Cell::plain(record.marker.to_string()),
        Cell::plain(record.outcome.as_str().to_owned()),
        Cell::plain(record.code.clone().unwrap_or_else(|| String::from("-"))),
        Cell::plain(record.attempts.to_string()),
        Cell::plain(list_timestamp(record.at, mode, now)),
    ]
}
