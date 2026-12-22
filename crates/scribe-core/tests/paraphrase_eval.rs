//! The proposed paraphrase corpus at the public lexical search boundary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use scribe_core::TagTable;
use scribe_core::search::{self, Corpus, SearchQuery};
use scribe_core::voice::UserName;
use scribe_store::entry::EntryStatus;
use scribe_store::fixture::{T0, entry, segment, session};
use scribe_store::record::DateRange;
use scribe_store::session::SegmentState;
use serde_json::Value;
use std::collections::BTreeSet;
use std::num::NonZeroUsize;

const FIXTURE: &str = include_str!("../../scribe/tests/fixtures/search-paraphrase-eval.json");

#[test]
fn fixed_benchmark_has_complete_targets_and_isolated_queries() {
    let data: Value = serde_json::from_str(FIXTURE).unwrap();
    let entries = data["entries"].as_array().unwrap();
    let sessions = data["sessions"].as_array().unwrap();
    let queries = data["queries"].as_array().unwrap();
    assert_eq!(data["version"], 1);
    assert_eq!(data["timestamp"], "2026-11-01T10:00:00Z");
    assert_eq!(data["project"], "scribe");
    assert_eq!(entries.len(), 28);
    assert_eq!(sessions.len(), 22);
    assert_eq!(queries.len(), 42);
    let mut targets = BTreeSet::new();
    let mut search_entries = Vec::new();
    for row in entries {
        let id = row["id"].as_str().unwrap();
        let mut record = entry(id, T0);
        record.content = row["content"].as_str().unwrap().into();
        record.said.clear();
        record.status = match row["status"].as_str().unwrap() {
            "active" => EntryStatus::Active,
            "superseded" => EntryStatus::Superseded,
            "retired" => EntryStatus::Retired,
            "forgotten" => EntryStatus::Forgotten,
            other => panic!("unknown entry status {other}"),
        };
        if record.status == EntryStatus::Active {
            assert!(!record.content.is_empty());
            assert!(targets.insert(id.to_owned()), "duplicate entry {id}");
        }
        search_entries.push(record);
    }
    let mut search_sessions = Vec::new();
    let mut segment_count = 0;
    for row in sessions {
        let id = row["id"].as_str().unwrap();
        let mut record = session(id, T0);
        record.active = row["active"].as_bool().unwrap();
        record.title = row["title"].as_str().unwrap().into();
        record.summary = row["summary"].as_str().unwrap().into();
        record.goals = row["goals"].as_str().unwrap().into();
        record.next = row["next"].as_str().unwrap().into();
        record.log.clear();
        for unit in row["segments"].as_array().unwrap() {
            let number = u32::try_from(unit["number"].as_u64().unwrap()).unwrap();
            let mut part = segment(
                number,
                SegmentState::Sealed,
                T0,
                unit["text"].as_str().unwrap(),
            );
            part.heading = unit["heading"].as_str().unwrap().into();
            assert!(!part.text.is_empty());
            if record.active {
                assert!(targets.insert(format!("session:{id}#{number}")));
                segment_count += 1;
            }
            record.log.push(part);
        }
        search_sessions.push(record);
    }
    assert_eq!(targets.len(), 225);
    assert_eq!(segment_count, 200);
    assert_eq!(
        search_sessions
            .iter()
            .filter(|record| record.active)
            .count(),
        20
    );
    let tags = TagTable::defaults();
    let user = UserName::default();
    let mut ids = BTreeSet::new();
    let mut inputs = BTreeSet::new();
    let mut calibration_targets = BTreeSet::new();
    let mut acceptance_targets = BTreeSet::new();
    let mut partial_ranks = Vec::new();
    for row in queries {
        let id = row["id"].as_str().unwrap();
        let query = row["query"].as_str().unwrap();
        assert!(ids.insert(id), "duplicate query id {id}");
        assert!(
            inputs.insert(query.to_lowercase()),
            "overlapping query {id}"
        );
        let expected = row["target"].as_str();
        let calibration = id.starts_with('c');
        assert_eq!(
            row["split"],
            if calibration {
                "calibration"
            } else {
                "acceptance"
            }
        );
        assert_eq!(
            expected.is_none(),
            id.starts_with('n') || matches!(id, "c05" | "c06" | "c07" | "c08" | "c09" | "c10")
        );
        if let Some(target) = expected {
            assert!(
                targets.contains(target),
                "{id}: missing active target {target}"
            );
            match row["split"].as_str().unwrap() {
                "calibration" => {
                    calibration_targets.insert(target);
                }
                "acceptance" => {
                    acceptance_targets.insert(target);
                }
                other => panic!("unknown split {other}"),
            }
        }
        let found = search::search(
            &SearchQuery {
                terms: query.into(),
                kind: None,
                tag: None,
                project: None,
                topics: Vec::new(),
                dates: DateRange::default(),
                include_hidden: false,
                limit: NonZeroUsize::new(5).unwrap(),
            },
            Corpus {
                entries: &search_entries,
                sessions: &search_sessions,
                messages: &[],
                tags: &tags,
                user: &user,
            },
        )
        .unwrap();
        let rank = expected.and_then(|target| found.hits.iter().position(|hit| hit.cite == target));
        if id.starts_with('p') {
            partial_ranks.push(rank);
        }
        if id.starts_with('q') {
            assert!(rank.is_none(), "{id}: unexpected lexical hit");
        }
        if id.starts_with('x') {
            assert_eq!(rank, Some(0), "{id}: lexical target not first");
            if id == "x08" {
                // Keep the acceptance ranking at limit 5; inspect all collapsed hits
                // separately so the s-11 matching-segment count is observable.
                let expanded = search::search(
                    &SearchQuery {
                        terms: query.into(),
                        kind: None,
                        tag: None,
                        project: None,
                        topics: Vec::new(),
                        dates: DateRange::default(),
                        include_hidden: false,
                        limit: NonZeroUsize::new(search_entries.len() + search_sessions.len())
                            .unwrap(),
                    },
                    Corpus {
                        entries: &search_entries,
                        sessions: &search_sessions,
                        messages: &[],
                        tags: &tags,
                        user: &user,
                    },
                )
                .unwrap();
                let s11_hits = expanded
                    .hits
                    .iter()
                    .filter(|hit| hit.id == "s-11")
                    .collect::<Vec<_>>();
                assert_eq!(s11_hits.len(), 1, "x08: s-11 should collapse to one hit");
                let s11 = s11_hits[0];
                assert_eq!(
                    usize::from(s11.segment.is_some()) + s11.other_matching_segments,
                    10,
                    "x08: s-11 matching-segment count should be preserved"
                );
            }
        }
    }
    assert_eq!(
        partial_ranks,
        [Some(2), Some(0), Some(3), Some(3), Some(2), Some(0)]
    );
    assert!(calibration_targets.is_disjoint(&acceptance_targets));
    for (prefix, count) in [('q', 12), ('p', 6), ('x', 8), ('n', 6), ('c', 10)] {
        assert_eq!(
            ids.iter().filter(|id| id.starts_with(prefix)).count(),
            count
        );
    }
}
