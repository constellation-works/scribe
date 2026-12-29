//! Payloads and rendering for `scribe group`.

use cw_cli::{Column, Mode};
use scribe_core::ShortIds;
use std::fmt::Write as _;
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::Sink;
use super::common::detail::{emit_wrapped_detail, field};
use super::common::record::{WarningPayload, envelope};
use super::common::table::{
    Cell, Result, cut, left, one_line, or_dash, plain_line, right, short_time_string, shown_cite,
    shown_id, table,
};

/// The full field list: `group show` labels and the tab-separated line.
const GROUP_COLUMNS: [&str; 11] = [
    "ID",
    "TITLE",
    "KIND",
    "PROJECT",
    "OPENED",
    "CLOSED",
    "OPENER",
    "RELATED",
    "SEATS",
    "SUMMARY",
    "FORMATION HANDOFF",
];

/// The capability belongs to this CLI. Keep it out of the stored group and exports.
#[derive(serde::Serialize)]
struct GroupPayload<'a> {
    #[serde(flatten)]
    group: &'a scribe_core::group::Group,
    seatless_join: bool,
}

fn payload(group: &scribe_core::group::Group) -> GroupPayload<'_> {
    GroupPayload {
        group,
        seatless_join: true,
    }
}

/// Render a `group list` result.
pub(crate) fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    items: &[scribe_core::group::Group],
    total: usize,
    warnings: &[WarningPayload],
) -> Result {
    let records: Vec<_> = items.iter().map(payload).collect();
    let json = envelope("items", &records, total, warnings);
    let mode = sink.terminal().mode();
    sink.emit(&json, |_| {
        // The table holds short values only; the tab-separated form keeps
        // every field, and `group show` and `--json` carry them all.
        let (columns, rows) = if mode == Mode::Table {
            (
                group_list_columns(),
                items
                    .iter()
                    .map(|group| group_list_row(group, now))
                    .collect(),
            )
        } else {
            (
                GROUP_COLUMNS.iter().map(|label| left(label)).collect(),
                items
                    .iter()
                    .map(|group| group_row(group, Some(shorts)))
                    .collect(),
            )
        };
        table(mode, columns, rows)
    })
}

/// Render a single group (`group show` and group write verbs).
pub(crate) fn show<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    group: &scribe_core::group::Group,
) -> Result {
    emit_wrapped_detail(sink, now, &payload(group), |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => writeln!(out, "{}", plain_line(&group_row(group, Some(shorts)))),
        Mode::Table => {
            let clock = out.clock();
            for (label, cell) in GROUP_COLUMNS
                .iter()
                .take(GROUP_COLUMNS.len() - 2)
                .zip(group_row(group, Some(shorts)))
            {
                let label = label.to_ascii_lowercase();
                if label == "seats" && out.width().is_some() {
                    field(
                        out,
                        &label,
                        or_dash(&seat_lines(group, Some(shorts)).join("\n")),
                    )?;
                } else if label == "opened" {
                    field(out, &label, &short_time_string(&group.opened, clock.0))?;
                } else if label == "closed" {
                    let closed = group
                        .closed
                        .as_deref()
                        .map_or_else(|| String::from("-"), |at| short_time_string(at, clock.0));
                    field(out, &label, &closed)?;
                } else {
                    field(out, &label, &cell.text)?;
                }
            }
            if let Some(summary) = &group.summary {
                field(out, "summary", summary)?;
            }
            if let Some(handoff) = &group.formation_handoff {
                field(out, "formation handoff", &handoff.to_string())?;
            }
            Ok(())
        }
    })
}

/// Render bounded evidence for a group close (always JSON).
pub(crate) fn emit_evidence<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    value: &serde_json::Value,
) -> Result {
    sink.emit_text(value, |_| String::new())
}

/// The `group list` table: short values only (STD-01 R15). The opener,
/// related references, seat chains and summary are in `group show`.
fn group_list_columns() -> Vec<Column> {
    vec![
        left("ID"),
        cut("TITLE"),
        left("KIND").optional(0),
        left("PROJECT").optional(1),
        left("OPENED"),
        left("CLOSED"),
        right("SEATS"),
    ]
}

fn group_list_row(group: &scribe_core::group::Group, now: OffsetDateTime) -> Vec<Cell> {
    [
        group.id.clone(),
        one_line(&group.title),
        one_line(&group.kind),
        group.project.clone(),
        short_time_string(&group.opened, now),
        group
            .closed
            .as_deref()
            .map(|at| short_time_string(at, now))
            .unwrap_or_else(|| "-".into()),
        group.seats.len().to_string(),
    ]
    .into_iter()
    .map(Cell::plain)
    .collect()
}

/// One line per seat: its name and role, its sessions, and its
/// newest handoff.
fn seat_lines(group: &scribe_core::group::Group, shorts: Option<&ShortIds>) -> Vec<String> {
    group
        .seats
        .iter()
        .map(|seat| {
            let chain = seat
                .transcripts
                .iter()
                .map(|id| shown_id(id.as_str(), shorts))
                .collect::<Vec<_>>()
                .join(" -> ");
            format!(
                "{} ({}): {} [handoff: {}]",
                seat.name,
                one_line(&seat.role),
                chain,
                seat.newest_handoff.as_deref().unwrap_or("-")
            )
        })
        .collect()
}

/// A group's full field list; `shorts` prints each seat's sessions as short
/// ids, for a terminal.
fn group_row(group: &scribe_core::group::Group, shorts: Option<&ShortIds>) -> Vec<Cell> {
    let seats = seat_lines(group, shorts).join("; ");
    [
        group.id.clone(),
        one_line(&group.title),
        one_line(&group.kind),
        group.project.clone(),
        group.opened.clone(),
        group.closed.clone().unwrap_or_else(|| "-".into()),
        shown_id(&group.opener, shorts),
        or_dash(
            &group
                .related
                .iter()
                .map(|related| {
                    let cite = related.to_string();
                    shorts.map_or(cite.clone(), |ids| shown_cite(&cite, ids))
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
        .to_owned(),
        or_dash(&seats).to_owned(),
        group
            .summary
            .as_deref()
            .map_or_else(|| "-".into(), one_line),
        group
            .formation_handoff
            .as_ref()
            .map_or_else(|| "-".into(), ToString::to_string),
    ]
    .into_iter()
    .map(Cell::plain)
    .collect()
}
