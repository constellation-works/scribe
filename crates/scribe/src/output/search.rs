//! Payloads and rendering for `scribe search`.

use cw_cli::{Column, Mode, Role};
use scribe_core::ShortIds;
use serde::Serialize;
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::Sink;
use super::common::record::{
    AuthorPayload, Envelope, Timestamp, WarningPayload, date, envelope, strings,
};
use super::common::table::{
    Cell, Result, cut, left, list_timestamp, one_line, right, shown_cite, table,
};

/// One `scribe search` hit (docs/design/0-scribe/specs/output-contract.md).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct HitPayload {
    /// `entry`, `session` or `message`.
    pub(crate) kind: &'static str,
    /// What `ask` would cite: an entry id, `session:<id>` or `session:<id>#<n>`
    /// (a message cites its session).
    pub(crate) cite: String,
    /// The entry's or the session's id.
    pub(crate) id: String,
    /// The segment's number, or `null` for an entry or a session header.
    pub(crate) segment: Option<u32>,
    /// A stored message's provider id; `null` for any other kind.
    pub(crate) message: Option<String>,
    /// Other matching segments in the same session.
    pub(crate) other_matching_segments: usize,
    /// The BM25 score times the unit's weight, to three decimals.
    pub(crate) score: serde_json::Number,
    /// Share of distinct searchable query tokens covered by this unit.
    pub(crate) term_coverage: serde_json::Number,
    pub(crate) title: String,
    /// Up to 240 characters around the first matching word, on one line.
    pub(crate) snippet: String,
    pub(crate) project: String,
    pub(crate) topics: Vec<String>,
    /// An entry's author; `null` for a session.
    pub(crate) author: Option<AuthorPayload>,
    /// Whether the session is active; `null` for an entry.
    pub(crate) active: Option<bool>,
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) updated: Timestamp,
    /// The entry's status (`active`, `superseded`, `retired`) or the
    /// session's (`open`, `final`); added beside the designed fields.
    pub(crate) status: &'static str,
    /// A finding entry's evidence pointer; `null` otherwise.
    pub(crate) evidence: Option<String>,
    /// The date a finding's result was true, `YYYY-MM-DD`; `null` otherwise.
    pub(crate) as_of: Option<String>,
}

impl From<&scribe_core::search::Hit> for HitPayload {
    fn from(hit: &scribe_core::search::Hit) -> Self {
        Self {
            kind: hit.kind.as_str(),
            cite: hit.cite.clone(),
            id: hit.id.clone(),
            segment: hit.segment,
            message: hit.message.clone(),
            other_matching_segments: hit.other_matching_segments,
            score: serde_json::Number::from_f64(hit.score)
                .unwrap_or_else(|| serde_json::Number::from(0)),
            term_coverage: serde_json::Number::from_f64(hit.term_coverage)
                .unwrap_or_else(|| serde_json::Number::from(0)),
            title: hit.title.clone(),
            snippet: hit.snippet.clone(),
            project: hit.project.to_string(),
            topics: strings(&hit.topics),
            author: hit.author.as_ref().map(AuthorPayload::from),
            active: hit.active,
            updated: hit.updated,
            status: hit.status,
            evidence: hit.evidence.clone(),
            as_of: hit.as_of.map(date),
        }
    }
}

/// Render a `scribe search` hit list.
pub(crate) fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    items: &[HitPayload],
    total: usize,
    warnings: &[WarningPayload],
    message_matches: Option<usize>,
) -> Result {
    let json = Envelope {
        message_matches,
        weak_match: Some(
            items
                .iter()
                .all(|item| item.term_coverage.as_f64().unwrap_or_default() < 0.5),
        ),
        ..envelope("hits", items, total, warnings)
    };
    let mode = sink.terminal().mode();
    sink.emit(&json, |_| {
        let rows = items
            .iter()
            .map(|payload| hit_row(payload, mode, now, shorts))
            .collect();
        table(mode, hit_columns(), rows)
    })
}

fn hit_columns() -> Vec<Column> {
    vec![
        left("CITE"),
        left("KIND").optional(1),
        right("SCORE").optional(0),
        left("UPDATED").optional(2),
        cut("TITLE"),
        cut("SNIPPET"),
    ]
}

/// A hit's row, the same in the table and the plain line. A session cite
/// shows the session's display id (`session:s-46#9`), which `session show`
/// accepts. A hidden record's cite is muted in the table.
fn hit_row(payload: &HitPayload, mode: Mode, now: OffsetDateTime, shorts: &ShortIds) -> Vec<Cell> {
    let hidden =
        payload.active == Some(false) || !matches!(payload.status, "active" | "open" | "final");
    vec![
        Cell {
            text: shown_cite(&payload.cite, shorts),
            role: if hidden { Role::Muted } else { Role::Neutral },
        },
        Cell::plain(payload.kind),
        Cell::plain(format!("{:.3}", payload.score.as_f64().unwrap_or_default())),
        Cell::plain(list_timestamp(payload.updated, mode, now)),
        Cell::plain(if payload.kind == "session" {
            format!(
                "{} (+{} matching segments)",
                one_line(&payload.title),
                payload.other_matching_segments
            )
        } else {
            one_line(&payload.title)
        }),
        Cell::plain(one_line(&payload.snippet)),
    ]
}
