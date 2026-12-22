//! `scribe search --kind memory`: the user's memory ranked for a few words
//! (2_design.md §15.5, "When the date passes"). It covers the `now` items
//! still in `now/` (open or closed), the milestones, and the settled items
//! whose text `memory_history` keeps. The profile is not searched: it is
//! one document the brief prints in full.
//!
//! Memory carries no tag, project or topic, and belongs to no group, so the
//! caller refuses those filters. No I/O (STD-02 R5).

use scribe_tools::text::tokens;
use std::collections::BTreeSet;
use time::{Date, OffsetDateTime};

use super::{Found, Hit, RecordKind, SearchError, SearchQuery, bm25_units, coverage, snippet};
use crate::Project;
use crate::store::repository::HistoryRow;
use crate::store::{Milestone, NowItem};

/// The memory a search ranks, loaded by the caller.
#[derive(Clone, Copy, Debug)]
pub struct MemoryCorpus<'a> {
    /// Every `now` item still in `now/`.
    pub now: &'a [NowItem],
    /// Every milestone.
    pub milestones: &'a [Milestone],
    /// The `now` items and milestones that left memory, with their text.
    pub history: &'a [HistoryRow],
}

/// One memory unit, ready to rank.
struct Unit {
    id: String,
    status: &'static str,
    label: &'static str,
    title: String,
    text: String,
    tokens: Vec<String>,
    date: Option<Date>,
    at: OffsetDateTime,
}

/// Rank `corpus` for `query`: every `now` item, milestone and history row
/// whose text scores above zero and whose date `query` keeps, best first, then
/// newest. The `dates` filter reads an item's own date; a history row's is
/// the one its stem starts with, else the day it left memory.
///
/// # Errors
///
/// [`SearchError::NoTerms`] when the terms hold no word ranking can use.
pub fn memory(query: &SearchQuery, corpus: MemoryCorpus<'_>) -> Result<Found, SearchError> {
    let wanted: BTreeSet<String> = tokens(&query.terms).into_iter().collect();
    if wanted.is_empty() {
        return Err(SearchError::NoTerms(query.terms.clone()));
    }
    let mut units: Vec<Unit> = Vec::new();
    for item in corpus.now {
        let (status, label) = match item.closed.as_ref().map(|closed| closed.outcome) {
            None => ("open", "now"),
            Some(outcome) => (outcome.as_str(), "now, closed"),
        };
        units.push(Unit {
            id: item.stem.to_string(),
            status,
            label,
            title: item.title.clone(),
            text: item.text.clone(),
            tokens: tokens(&format!(
                "{} {} {}",
                item.title,
                item.text,
                item.said.as_deref().unwrap_or_default()
            )),
            date: Some(item.date),
            at: item.updated,
        });
    }
    for item in corpus.milestones {
        units.push(Unit {
            id: item.stem.to_string(),
            status: "milestone",
            label: "milestone",
            title: item.title.clone(),
            text: item.text.clone(),
            tokens: tokens(&format!("{} {}", item.title, item.text)),
            date: Some(item.date),
            at: item.updated,
        });
    }
    for row in corpus.history {
        let stem_date = row
            .item
            .parse::<crate::store::Stem>()
            .ok()
            .and_then(|stem| stem.date());
        let (title, text) = row.text.split_once('\n').unwrap_or((row.text.as_str(), ""));
        units.push(Unit {
            id: row.item.clone(),
            status: "history",
            label: "history",
            title: title.to_owned(),
            text: text.to_owned(),
            tokens: tokens(&row.text),
            date: stem_date.or(Some(row.removed_at.date())),
            at: row.removed_at,
        });
    }
    units.retain(|unit| {
        unit.date
            .is_none_or(|date| query.dates.contains(date.midnight().assume_utc()))
    });
    let by_tokens: Vec<(&[String], f64)> =
        units.iter().map(|unit| (&unit.tokens[..], 1.0)).collect();
    let scores = bm25_units(&by_tokens, &wanted);
    let mut ranked: Vec<(f64, &Unit)> = scores
        .into_iter()
        .zip(&units)
        .filter(|(score, _)| *score > 0.0)
        .collect();
    ranked.sort_by(|(sa, left), (sb, right)| sb.total_cmp(sa).then_with(|| right.at.cmp(&left.at)));
    let total = ranked.len();
    let hits = ranked
        .into_iter()
        .take(query.limit.get())
        .map(|(score, unit)| Hit {
            kind: RecordKind::Memory,
            cite: unit.id.clone(),
            id: unit.id.clone(),
            segment: None,
            message: None,
            other_matching_segments: 0,
            score: (score * 1000.0).round() / 1000.0,
            term_coverage: coverage(&wanted, &unit.tokens, false),
            title: format!("{} ({}) · {}", unit.id, unit.label, unit.title),
            snippet: snippet(&format!("{}\n{}", unit.title, unit.text), &wanted),
            project: Project::sanitized(Project::GLOBAL),
            topics: Vec::new(),
            author: None,
            active: None,
            status: unit.status,
            updated: unit.at,
            evidence: None,
            as_of: None,
        })
        .collect();
    Ok(Found {
        hits,
        total,
        hidden_matches: 0,
    })
}
