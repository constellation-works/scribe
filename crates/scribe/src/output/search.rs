//! Payloads and rendering for `scribe search`.

use cw_cli::{Column, Mode, Role, wrap};
use scribe_core::app::message::Holders;
use scribe_core::{DateRange, ShortIds};
use serde::Serialize;
use std::fmt::{self, Write as _};
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::Sink;
use super::common::detail::{Detail, emit_wrapped_detail};
use super::common::record::{
    AuthorPayload, Envelope, Timestamp, WarningPayload, envelope, strings,
};
use super::common::replay::show_command;
use super::common::table::{Cell, Result, day, left, list_timestamp, one_line, shown_cite, table};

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
            as_of: hit.as_of.map(DateRange::day),
        }
    }
}

/// What `scribe search` prints.
pub(crate) struct Page<'a> {
    /// The hits, best first.
    pub(crate) items: &'a [HitPayload],
    /// How many matched before the limit.
    pub(crate) total: usize,
    /// Records skipped while reading.
    pub(crate) warnings: &'a [WarningPayload],
    /// Stored messages that match when no record does.
    pub(crate) message_matches: Option<usize>,
    /// `scribe` as the caller must run it to read the same store.
    pub(crate) program: &'a str,
    /// The sessions `message show` can open each message hit in.
    pub(crate) holders: &'a Holders,
}

/// Render a `scribe search` hit list: on a terminal each hit's id, title and
/// day over its matching words, then a command that opens each kind shown.
pub(crate) fn list<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    shorts: &ShortIds,
    now: OffsetDateTime,
    page: &Page<'_>,
) -> Result {
    let items = page.items;
    let json = Envelope {
        message_matches: page.message_matches,
        weak_match: Some(
            items
                .iter()
                .all(|item| item.term_coverage.as_f64().unwrap_or_default() < 0.5),
        ),
        ..envelope("hits", items, page.total, page.warnings)
    };
    let mode = sink.terminal().mode();
    if mode != Mode::Table || items.is_empty() {
        return sink.emit(&json, |_| {
            let rows = items
                .iter()
                .map(|payload| hit_row(payload, mode, now, shorts))
                .collect();
            table(mode, hit_columns(), rows)
        });
    }
    emit_wrapped_detail(sink, now, &json, |out, _| {
        for payload in items {
            hit(out, payload, shorts)?;
        }
        let mut opened = Vec::new();
        for payload in items {
            if opened.contains(&payload.kind) {
                continue;
            }
            if let Some(open) = open_command(payload, page, shorts) {
                let label = if opened.is_empty() { "Open one:" } else { "" };
                writeln!(out, "{label:<9} {open}")?;
                opened.push(payload.kind);
            }
        }
        Ok(())
    })
}

/// The command that opens a hit, when one can. Memory kept only as history
/// has no reader, and neither has a group's or an inactive session's turn.
fn open_command(payload: &HitPayload, page: &Page<'_>, shorts: &ShortIds) -> Option<String> {
    if payload.kind == "memory" && payload.status == "history" {
        return None;
    }
    let id = open_id(payload, shorts);
    let mut session = None;
    if payload.message.is_some() {
        let holders = page.holders.get(&id)?;
        // A message hit's own `id` is its session's.
        let own = holders.iter().find(|held| held.as_str() == payload.id)?;
        session = (holders.len() > 1).then_some(own.as_str());
    }
    show_command(page.program, payload.kind, session, 0, &id)
}

/// What `<kind> show` takes to open a hit.
fn open_id(payload: &HitPayload, shorts: &ShortIds) -> String {
    match &payload.message {
        Some(message) => message.clone(),
        None if payload.kind == "session" => shown_cite(&payload.cite, shorts),
        None => payload.id.clone(),
    }
}

fn hit(out: &mut Detail, payload: &HitPayload, shorts: &ShortIds) -> fmt::Result {
    let id = open_id(payload, shorts);
    let role = if is_hidden(payload) {
        Role::Muted
    } else {
        Role::Neutral
    };
    // An untitled record's title starts with an id, printed already.
    let title = one_line(&payload.title);
    let title = [id.as_str(), payload.id.as_str()]
        .iter()
        .find_map(|known| title.strip_prefix(known))
        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        .map_or(title.as_str(), str::trim_start);
    let mut words = day(payload.updated);
    if payload.message.is_some() {
        words.push_str(&format!("  {}", shown_cite(&payload.cite, shorts)));
    }
    words.push_str(&format!("  {title}"));
    if payload.kind == "session" && payload.other_matching_segments > 0 {
        words.push_str(&format!(
            " (+{} more parts match)",
            payload.other_matching_segments
        ));
    }
    // Ids are pasted, so an id is never broken. The words follow it on its
    // line while the wrapped heading keeps it whole; an id wider than the line
    // is written whole on a line of its own, and the words wrap under it.
    let word = id.replace(char::is_whitespace, "_");
    let heading = wrap(&format!("{word}  {words}"), out.width(), 2);
    out.styled(&id, role);
    if let Some(rest) = heading.strip_prefix(&word) {
        writeln!(out, "{rest}")?;
    } else {
        writeln!(out)?;
        writeln!(out, "  {}", wrap(&words, out.width(), 2))?;
    }
    let snippet = wrap(&one_line(&payload.snippet), out.width(), 2);
    writeln!(out, "  {snippet}\n")
}

/// Only entries and sessions carry a status that can hide them.
fn is_hidden(payload: &HitPayload) -> bool {
    match payload.kind {
        "entry" => payload.status != "active",
        "session" => payload.active == Some(false),
        _ => false,
    }
}

fn hit_columns() -> Vec<Column> {
    ["CITE", "KIND", "SCORE", "UPDATED", "TITLE", "SNIPPET"]
        .map(left)
        .into()
}

/// A hit's plain line. A session cite shows the session's display id
/// (`session:s-46#9`), which `session show` accepts.
fn hit_row(payload: &HitPayload, mode: Mode, now: OffsetDateTime, shorts: &ShortIds) -> Vec<Cell> {
    vec![
        Cell::plain(shown_cite(&payload.cite, shorts)),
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
