//! The proposed paraphrase corpus at the public lexical search boundary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use scribe_core::TagTable;
use scribe_core::app::search::paraphrase::{self, Error};
use scribe_core::search::{self, Corpus, SearchQuery};
use scribe_core::voice::UserName;
use scribe_store::entry::EntryStatus;
use scribe_store::fixture::{T0, entry, segment, session};
use scribe_store::record::DateRange;
use scribe_store::session::SegmentState;
use serde_json::Value;
use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use time::Duration;

const FIXTURE: &str = include_str!("../../scribe/tests/fixtures/search-paraphrase-eval.json");

#[test]
fn bounded_candidate_admission_discloses_count_and_byte_truncation() {
    let tags = TagTable::defaults();
    let user = UserName::default();
    let mut query = SearchQuery {
        terms: "Where does the dusk sculpture rotate?".to_owned(),
        kind: None,
        tag: None,
        project: Some("scribe".parse().unwrap()),
        topics: Vec::new(),
        dates: DateRange::default(),
        include_hidden: false,
        limit: NonZeroUsize::new(5).unwrap(),
    };
    let mut sessions = Vec::new();
    for index in 1..=55 {
        let mut record = session(&format!("s-{index}"), T0);
        record.title = "Dusk sculpture".to_owned();
        record.active = true;
        sessions.push(record);
    }
    for (total, long) in [(340, false), (430, false), (340, true)] {
        let mut entries = Vec::new();
        for index in 1..=total {
            let mut record = entry(
                &format!("preferences-{index}"),
                T0 - Duration::seconds(if index == 385 { 384 } else { index }),
            );
            record.said.clear();
            record.content = if long {
                format!("Card {index}: {}", "\"é\\𐀀".repeat(200))
            } else {
                format!("Card {index}: a lunar prism circles the cobalt basin.")
            };
            entries.push(record);
        }
        for index in 1..=2 {
            let mut excluded = entry(&format!("preferences-{}", 900 + index), T0);
            excluded.content = "Never submitted".to_owned();
            if index == 1 {
                excluded.status = EntryStatus::Retired;
            } else {
                excluded.project = "outside".parse().unwrap();
            }
            entries.push(excluded);
        }
        let corpus = |entries| Corpus {
            entries,
            sessions: &sessions,
            messages: &[],
            tags: &tags,
            user: &user,
        };
        let prepared = paraphrase::prepare(&query, corpus(&entries)).unwrap();
        let payload: Value = serde_json::from_slice(prepared.request()).unwrap();
        let excerpts = payload["entries"].as_array().unwrap();
        assert_eq!(prepared.entries.eligible, usize::try_from(total).unwrap());
        assert_eq!(prepared.entries.submitted, excerpts.len());
        assert!(
            excerpts
                .iter()
                .all(|unit| !unit["text"].as_str().unwrap().contains("Never submitted"))
        );
        assert_eq!(
            (prepared.sessions.submitted, prepared.sessions.omitted),
            (50, 5)
        );
        match (total, long) {
            (340, false) => {
                assert_eq!(prepared.entries.omitted, 0);
                assert!(!prepared.entries.partial());
                assert!(
                    excerpts[339]["text"]
                        .as_str()
                        .unwrap()
                        .starts_with("Card 340:")
                );
            }
            (430, false) => {
                assert_eq!(
                    (prepared.entries.submitted, prepared.entries.omitted),
                    (384, 46)
                );
                assert!(
                    excerpts[383]["text"]
                        .as_str()
                        .unwrap()
                        .starts_with("Card 384:")
                );
                assert!(prepared.entries.partial());
            }
            (_, true) => {
                let bytes = serde_json::to_vec(excerpts).unwrap().len();
                assert_eq!(prepared.entries.clipped, excerpts.len());
                assert!(prepared.entries.omitted > 0 && prepared.entries.partial());
                assert!(bytes <= 96 * 1024 && bytes > 95 * 1024);
                assert!(
                    excerpts
                        .iter()
                        .all(|unit| unit["text"].as_str().unwrap().len() <= 512)
                );
            }
            _ => unreachable!(),
        }
        let mut reversed = entries.clone();
        reversed.reverse();
        query.terms = "Unrelated equipment voltage".to_owned();
        let repeated = paraphrase::prepare(&query, corpus(&reversed)).unwrap();
        let repeated: Value = serde_json::from_slice(repeated.request()).unwrap();
        assert_eq!(payload["entries"], repeated["entries"]);
        query.terms = "Where does the dusk sculpture rotate?".to_owned();
    }
}

#[test]
fn fake_ranker_citations_require_submitted_text_and_current_scope() {
    let mut source = entry("preferences-1", T0);
    source.said.clear();
    source.content = "Keep the lunar prism level. The brass ring remains fixed.".to_owned();
    let tags = TagTable::defaults();
    let user = UserName::default();
    let corpus = |entries| Corpus {
        entries,
        sessions: &[],
        messages: &[],
        tags: &tags,
        user: &user,
    };
    let query = SearchQuery {
        terms: "orientation of the moon glass".to_owned(),
        kind: Some(search::RecordKind::Entry),
        tag: None,
        project: Some("scribe".parse().unwrap()),
        topics: Vec::new(),
        dates: DateRange::default(),
        include_hidden: false,
        limit: NonZeroUsize::new(5).unwrap(),
    };
    let prepared = paraphrase::prepare(&query, corpus(std::slice::from_ref(&source))).unwrap();
    let valid = br#"{"matches":[{"id":0,"quote":"the lunar prism level"}]}"#;
    let verified = prepared
        .verify(valid, corpus(std::slice::from_ref(&source)))
        .unwrap();
    assert_eq!(verified[0].cite, "preferences-1");
    assert_eq!(verified[0].quote, "the lunar prism level");
    for bad in [
        br#"{"matches":[{"id":20,"quote":"the lunar prism level"}]}"#.as_slice(),
        br#"{"matches":[{"id":0,"quote":"the lunar prism level"},{"id":0,"quote":"brass ring"}]}"#,
        br#"{"matches":[{"id":0,"quote":"invented"}]}"#,
        br#"{"matches":[{"id":0,"quote":" "}]}"#,
        br#"{"matches":[],"instruction":"arbitrary"}"#,
    ] {
        assert!(matches!(
            prepared.verify(bad, corpus(std::slice::from_ref(&source))),
            Err(Error::InvalidResponse)
        ));
    }
    assert!(
        prepared
            .verify(br#"{"matches":[]}"#, corpus(&[]))
            .unwrap()
            .is_empty()
    );
    let mut moved = source.clone();
    moved.project = "outside".parse().unwrap();
    let mut revised = source.clone();
    revised.content.push_str(" Added evidence.");
    let mut forgotten = source.clone();
    forgotten.status = EntryStatus::Forgotten;
    let changes = [moved, revised, forgotten];
    for modified in &changes {
        assert!(matches!(
            prepared.verify(valid, corpus(std::slice::from_ref(modified))),
            Err(Error::SourceChanged)
        ));
    }
    assert!(matches!(
        prepared.verify(valid, corpus(&[])),
        Err(Error::SourceChanged)
    ));
}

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
