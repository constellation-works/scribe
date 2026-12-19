//! Independent record routes and reciprocal rank fusion.

use scribe_tools::anchor::subject_id;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use super::evidence::{Discovery, Dossier, WORD_BUDGET, word_end};
use super::index::Index;
use crate::app::search::{self, Corpus, SearchQuery};
use crate::app::tag::ConfigReads;
use crate::{CommandError, Project, Snapshot};

const ROUTE_LIMIT: usize = 20;

pub(super) fn discover(
    read: Snapshot<'_>,
    terms: &str,
    about: Option<&Project>,
    index: &Index<'_>,
) -> Result<Discovery, CommandError> {
    // Feed unstemmed words to FTS5. The existing units use their own tokenizer.
    let tokens: Vec<_> = terms
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| {
            !word.is_empty()
                && (!scribe_tools::text::tokens(word).is_empty()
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
    let records = index.records;
    let ids: Vec<_> = records
        .iter()
        .map(|item| &item.session)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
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
        entries: index.entries,
        sessions: index.sessions,
        messages: &[],
        tags: &config.tags,
        user: &config.user,
    };
    let (exact, stemmed, units, keys, names) = std::thread::scope(|scope| {
        let exact = scope.spawn(|| read.messages().passage_hits(&tokens, &ids, false));
        let stemmed = scope.spawn(|| read.messages().passage_hits(&tokens, &ids, true));
        let keys = scope.spawn(|| index.matching_keys(terms));
        let names = scope.spawn(|| index.name_hits(terms));
        let units = search::search(&query, corpus);
        (
            exact.join(),
            stemmed.join(),
            units,
            keys.join(),
            names.join(),
        )
    });
    let mut result = Discovery::unavailable();
    let mut passages = BTreeMap::<usize, Dossier>::new();
    if index.generation.is_some() {
        result.layers.push("anchors");
    }
    let keys = keys.map_err(|_| CommandError::Usage("anchor route failed".into()))?;
    let anchors = index
        .sources
        .iter()
        .enumerate()
        .filter_map(|(pos, source)| {
            let mut hits = source
                .keys
                .iter()
                .filter(|(key, _)| keys.contains(*key))
                .map(|(_, start)| *start);
            hits.next().map(|start| (pos, start, 1 + hits.count()))
        })
        .collect();
    for (route, hits) in [
        (
            "name",
            names.map_err(|_| CommandError::Usage("name route failed".into()))?,
        ),
        ("anchor", anchors),
    ] {
        let mut ranked: Vec<_> = hits
            .into_iter()
            .map(|(pos, start, count)| {
                (
                    about.is_some() && index.sources[pos].project != about,
                    std::cmp::Reverse(count),
                    pos,
                    start,
                )
            })
            .collect();
        ranked.sort_unstable();
        for (rank, (_, _, pos, start)) in (1u32..).zip(ranked.into_iter().take(ROUTE_LIMIT)) {
            passages
                .entry(pos)
                .or_insert_with(|| index.dossier(pos, start))
                .routes
                .insert(route, rank);
        }
    }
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
                let preferred = about.is_some() && index.sources[position].project == about;
                ranked.push((!preferred, std::cmp::Reverse(count), position, start));
            }
        }
        ranked.sort_unstable();
        for (rank, (_, _, position, start)) in (1u32..).zip(ranked.into_iter().take(ROUTE_LIMIT)) {
            let hit = passages
                .entry(position)
                .or_insert_with(|| index.dossier(position, start));
            hit.routes.insert(route, rank);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(mut found) = units {
        found.hits.sort_by_key(|hit| Some(&hit.project) != about);
        let mut seen = BTreeSet::new();
        let distinct = found
            .hits
            .into_iter()
            .filter(|hit| seen.insert((hit.kind.as_str(), hit.id.clone())));
        for (rank, hit) in (1u32..).zip(distinct.take(ROUTE_LIMIT)) {
            if hit.kind.as_str() == "entry"
                && let Some(pos) = index
                    .entries
                    .iter()
                    .position(|entry| entry.id.to_string() == hit.cite)
            {
                let pos = pos + records.len();
                let item = passages.entry(pos).or_insert_with(|| {
                    let mut item = index.dossier(pos, 0);
                    item.text = hit.snippet;
                    item
                });
                item.routes.insert("units", rank);
                continue;
            }
            candidates.push(Dossier {
                subject_id: None,
                as_of: None,
                directory: None,
                tentative: None,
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
    let mut grouped = BTreeMap::new();
    let mut sources = Vec::new();
    for (pos, mut item) in passages {
        let source = &index.sources[pos];
        let key = source
            .keys
            .keys()
            .min_by_key(|candidate| (!keys.contains(*candidate), candidate.kind != "declared"));
        if let Some(key) = key {
            if item.passage.is_some() && keys.contains(key) {
                let excerpt = index.dossier(pos, source.keys[key]);
                item.text = excerpt.text;
                item.passage = excerpt.passage;
            }
            result.truncated |= item
                .passage
                .as_ref()
                .is_some_and(|span| span.start > 0 || span.end < source.text.len());
            let id = subject_id(key);
            item.subject_id = Some(id.clone());
            item.as_of = Some(source.date.clone());
            let current = grouped.entry(id).or_insert_with(|| item.clone());
            if score(&item) > score(current) {
                std::mem::swap(current, &mut item);
            }
            for (route, rank) in item.routes {
                current
                    .routes
                    .entry(route)
                    .and_modify(|old_rank| *old_rank = (*old_rank).min(rank))
                    .or_insert(rank);
            }
        } else {
            result.truncated |= item
                .passage
                .as_ref()
                .is_some_and(|span| span.start > 0 || span.end < source.text.len());
            if index.generation.is_some() {
                item.tentative = index.tentative(pos);
            }
            sources.push(item);
        }
    }
    sources.extend(grouped.into_values());
    sources.extend(candidates);
    finish(&mut result, sources, about, index)?;
    Ok(result)
}

fn score(item: &Dossier) -> f64 {
    item.routes
        .values()
        .map(|rank| 1.0 / (60.0 + f64::from(*rank)))
        .sum::<f64>()
}

fn finish(
    result: &mut Discovery,
    mut candidates: Vec<Dossier>,
    about: Option<&Project>,
    index: &Index<'_>,
) -> Result<(), CommandError> {
    candidates.sort_by(|left, right| {
        score(right)
            .total_cmp(&score(left))
            .then_with(|| (right.project.as_ref() == about).cmp(&(left.project.as_ref() == about)))
    });
    result.truncated |= candidates.len() > 5;
    for mut item in candidates.into_iter().take(5) {
        if result.dossiers.len() == 3 || result.words == WORD_BUDGET {
            result.truncated = true;
            break;
        }
        item.score = serde_json::Number::from_f64(score(&item)).unwrap_or_else(|| 0.into());
        // A message excerpt can have up to 20 words before its first hit.
        // Never output only the lead-in when the previous source used the budget.
        let mut left = WORD_BUDGET - result.words;
        if let Some(id) = &item.subject_id {
            let page = index.page(id, None, None, left.saturating_sub(40))?;
            left -= page.words;
            result.words += page.words;
            result.truncated |= page.next_cursor.is_some();
            item.directory = Some(page);
        }
        if let Some(label) = &item.tentative {
            let words = label.split_whitespace().count();
            if words + 21 > left {
                item.tentative = None;
            } else {
                left -= words;
                result.words += words;
            }
        }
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
    Ok(())
}
