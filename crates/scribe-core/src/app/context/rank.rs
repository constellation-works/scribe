//! Independent record routes and reciprocal rank fusion.

use scribe_store::{MessageFidelity, MessageRecord, PassageSpan};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use crate::app::message::span;
use crate::app::tag::ConfigReads;
use crate::search::{self, Corpus, SearchQuery};
use crate::{CommandError, EntryFilter, EntryStatus, Project, SessionRecord, Snapshot, Speaker};

const ROUTE_LIMIT: usize = 20;

const WORD_BUDGET: usize = 1200;

/// One source, with each contributing route counted once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Dossier {
    /// Record family.
    pub kind: &'static str,
    /// Entry or session cite. Message identity is in the passage.
    pub cite: String,
    /// Known project, if any.
    pub project: Option<Project>,
    /// Exact retained slice or record navigation snippet.
    pub text: String,
    /// Source key and UTF-8 byte offsets for a message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passage: Option<PassageSpan>,
    /// Message author.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<Speaker>,
    /// Fidelity of the retained bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fidelity: Option<MessageFidelity>,
    /// One-based ranks explaining selection.
    pub routes: BTreeMap<&'static str, u32>,
    /// Sum of reciprocal ranks.
    pub score: serde_json::Number,
}

/// Layer-one results contain no synthesized statements.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Discovery {
    /// Completeness within this index and range.
    pub status: &'static str,
    /// Active catalog layers.
    pub layers: [&'static str; 1],
    /// In descending reciprocal rank order.
    pub dossiers: Vec<Dossier>,
    /// Whether the display limits omitted evidence.
    pub truncated: bool,
    /// Route failures.
    pub warnings: Vec<&'static str>,
    /// Returned evidence words.
    pub words: usize,
}

impl Discovery {
    pub(super) fn unavailable() -> Self {
        Self {
            status: "unavailable",
            layers: ["record"],
            dossiers: Vec::new(),
            truncated: false,
            warnings: Vec::new(),
            words: 0,
        }
    }
}

pub(super) fn discover(
    read: Snapshot<'_>,
    terms: &str,
    about: Option<&Project>,
    project: Option<Project>,
    sessions: &[SessionRecord],
    records: &[MessageRecord],
) -> Result<Discovery, CommandError> {
    // Feed unstemmed words to FTS5. The existing units use their own tokenizer.
    let tokens: Vec<_> = terms
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| {
            !word.is_empty()
                && (!crate::text::tokens(word).is_empty()
                    || word.chars().any(char::is_numeric)
                    || word.chars().all(char::is_uppercase))
        })
        .map(str::to_lowercase)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if tokens.is_empty() || tokens.len() > 256 {
        return Err(CommandError::Usage(
            "give 1 to 256 searchable words on --stdin".into(),
        ));
    }
    let ids: Vec<_> = records
        .iter()
        .map(|item| &item.session)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let entries = read.entries().list(&EntryFilter {
        status: Some(EntryStatus::Active),
        project,
        ..EntryFilter::default()
    })?;
    let config = read.tags().config()?;
    let query = SearchQuery {
        terms: terms.to_owned(),
        kind: None,
        tag: None,
        project: None,
        topics: Vec::new(),
        dates: Default::default(),
        include_hidden: false,
        limit: NonZeroUsize::MAX,
    };
    let corpus = Corpus {
        entries: &entries.listing.items,
        sessions,
        messages: &[],
        tags: &config.tags,
        user: &config.user,
    };
    let (exact, stemmed, units) = std::thread::scope(|scope| {
        let exact = scope.spawn(|| read.messages().passage_hits(&tokens, &ids, false));
        let stemmed = scope.spawn(|| read.messages().passage_hits(&tokens, &ids, true));
        let units = search::search(&query, corpus);
        (exact.join(), stemmed.join(), units)
    });
    let mut result = Discovery::unavailable();
    let projects: BTreeMap<_, _> = sessions
        .iter()
        .map(|item| (&item.id, &item.project))
        .collect();
    let mut passages = BTreeMap::new();
    for (route, response) in [("exact", exact), ("stemmed", stemmed)] {
        let Ok(Ok(hits)) = response else {
            result.warnings.push(route);
            continue;
        };
        let mut ranked = Vec::new();
        for (position, item) in records.iter().enumerate() {
            if let Some(&(start, count)) =
                hits.get(&(item.session.to_string(), item.message.clone()))
            {
                if !item.text.is_char_boundary(start) || start == item.text.len() {
                    return Err(crate::Error::MessageCursor.into());
                }
                let preferred = about.is_some() && projects.get(&item.session).copied() == about;
                ranked.push((!preferred, std::cmp::Reverse(count), position, start));
            }
        }
        ranked.sort_unstable();
        for (rank, (_, _, position, start)) in (1u32..).zip(ranked.into_iter().take(ROUTE_LIMIT)) {
            let item = &records[position];
            let hit = passages.entry(position).or_insert_with(|| {
                let passage = excerpt(item, start, WORD_BUDGET);
                result.truncated |= passage.start > 0 || passage.end < item.text.len();
                Dossier {
                    kind: "message",
                    cite: format!("session:{}", item.session),
                    project: projects.get(&item.session).copied().cloned(),
                    text: item.passage(&passage).unwrap_or_default().to_owned(),
                    passage: Some(passage),
                    speaker: Some(item.role),
                    fidelity: Some(item.fidelity),
                    routes: BTreeMap::new(),
                    score: 0.into(),
                }
            });
            hit.routes.insert(route, rank);
        }
    }
    let mut candidates: Vec<_> = passages.into_values().collect();
    if let Ok(mut found) = units {
        found.hits.sort_by_key(|hit| Some(&hit.project) != about);
        let mut seen = BTreeSet::new();
        let distinct = found
            .hits
            .into_iter()
            .filter(|hit| seen.insert((hit.kind.as_str(), hit.id.clone())));
        for (rank, hit) in (1u32..).zip(distinct.take(ROUTE_LIMIT)) {
            candidates.push(Dossier {
                kind: hit.kind.as_str(),
                cite: hit.cite,
                project: Some(hit.project),
                text: hit.snippet,
                passage: None,
                speaker: None,
                fidelity: None,
                routes: BTreeMap::from([("units", rank)]),
                score: 0.into(),
            });
        }
    }
    finish(&mut result, candidates, about);
    Ok(result)
}

fn finish(result: &mut Discovery, mut candidates: Vec<Dossier>, about: Option<&Project>) {
    let score = |item: &Dossier| {
        item.routes
            .values()
            .map(|rank| 1.0 / (60.0 + f64::from(*rank)))
            .sum::<f64>()
    };
    candidates.sort_by(|left, right| {
        score(right)
            .total_cmp(&score(left))
            .then_with(|| (right.project.as_ref() == about).cmp(&(left.project.as_ref() == about)))
    });
    for mut item in candidates {
        if result.dossiers.len() == 3 || result.words == WORD_BUDGET {
            result.truncated = true;
            break;
        }
        item.score = serde_json::Number::from_f64(score(&item)).unwrap_or_else(|| 0.into());
        // A message excerpt can have up to 20 words before its first hit.
        // Never output only the lead-in when the previous source used the budget.
        let left = WORD_BUDGET - result.words;
        if item.passage.is_some() && left <= 20 && item.text.split_whitespace().count() > left {
            result.truncated = true;
            break;
        }
        let end = word_end(&item.text, left);
        if end < item.text.len() {
            item.text.truncate(end);
            if let Some(passage) = &mut item.passage {
                passage.end = passage.start + end;
            }
            result.truncated = true;
        }
        result.words += item.text.split_whitespace().count();
        result.dossiers.push(item);
    }
    result.status = if !result.warnings.is_empty() {
        "partial"
    } else if result.dossiers.is_empty() {
        "no_match"
    } else {
        "complete"
    };
}

fn word_end(text: &str, words: usize) -> usize {
    let mut inside = false;
    let mut count = 0;
    for (index, letter) in text.char_indices() {
        if !letter.is_whitespace() && !inside {
            if count == words {
                return index;
            }
            count += 1;
        }
        inside = !letter.is_whitespace();
    }
    text.len()
}

fn excerpt(item: &MessageRecord, hit: usize, words: usize) -> PassageSpan {
    let start = item.text[..hit]
        .char_indices()
        .rev()
        .filter(|(_, letter)| letter.is_whitespace())
        .nth(20)
        .map_or(0, |(index, letter)| index + letter.len_utf8());
    span(item, start, start + word_end(&item.text[start..], words))
}
