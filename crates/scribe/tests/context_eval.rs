//! Reproducible, offline comparison of the record and anchor catalog layers.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::print_stderr)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "evaluation uses an isolated store and public CLI"
)]

#[allow(dead_code)]
#[path = "support/read_surface.rs"]
mod subject;
mod support;

use scribe_core::message::NewMessage;
use scribe_core::{Redactor, Speaker, Store};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;
use time::macros::datetime;

use support::Fixture;
use support::command::{Expectation, Json};

const BASE: &str = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02";

const WORDS: usize = 1200;

// Distinct sessions prevent actual shared session from becoming an invented link.
// Labels and requests are frozen before retrieval. No assistant turns are invented.
const CORPUS: &[(&str, &str, &str)] = &[
    ("r1", "repair", "What if someone has already booked it?"),
    (
        "r2",
        "followup",
        "We put a sign on the door. Sam was already on the bus.",
    ),
    (
        "r3",
        "review",
        "Keep the booking until we've spoken to the borrower.",
    ),
    ("r4", "review", "Who contacts the borrower?"),
    (
        "alerts",
        "alerts",
        "The message should reach volunteers when a machine is unavailable.",
    ),
    (
        "network",
        "network",
        "Workshops in the Northside network kept sending borrowers back and forth. The council now has responsibility for disputes between them.",
    ),
    (
        "site",
        "site",
        "Lantern will be the public site for the Northside network.",
    ),
    ("namesake", "lighting", "We call our stage light Lantern."),
    (
        "transfer",
        "network",
        "East-side disputes go to Maya from now on.",
    ),
    (
        "reply",
        "network",
        "Go with the second one, the council is too slow.",
    ),
    (
        "generic",
        "other",
        "The workshops chose a different schedule.",
    ),
    (
        "design",
        "observatory",
        "The observatory's rotating roof needs a manual latch for winter.",
    ),
    (
        "debug",
        "kiln",
        "The kiln controller resets whenever the thermocouple cable moves.",
    ),
    (
        "review",
        "seeds",
        "Check whether the seed library ledger records returned envelopes.",
    ),
    (
        "distractor",
        "library",
        "The roof of the library needs a new coat of paint.",
    ),
    ("unicode", "other", "Café volunteers check the 🦀 exhibit."),
    ("repeat1", "other", "Yes, that one."),
    ("repeat2", "other", "Yes, that one."),
];

const CASES: &[Case] = &[
    Case {
        name: "reservations",
        query: "Design a public directory where members can reserve shared machines",
        useful: &["r1", "r2", "r3", "r4"],
        distractors: &["distractor"],
    },
    Case {
        name: "alerts",
        query: "Notify helpers when equipment breaks down",
        useful: &["alerts"],
        distractors: &["distractor"],
    },
    Case {
        name: "site",
        query: "Design Lantern",
        useful: &["site", "network"],
        distractors: &["namesake"],
    },
    Case {
        name: "design",
        query: "observatory winter roof latch",
        useful: &["design"],
        distractors: &["distractor"],
    },
    Case {
        name: "debugging",
        query: "kiln controller cable resets",
        useful: &["debug"],
        distractors: &["distractor"],
    },
    Case {
        name: "review",
        query: "seed library returned envelopes",
        useful: &["review"],
        distractors: &["distractor"],
    },
    Case {
        name: "unicode",
        query: "Café volunteers exhibit",
        useful: &["unicode"],
        distractors: &["distractor"],
    },
    Case {
        name: "absent_conversation",
        query: "submarine ballast corrosion",
        useful: &["unretained"],
        distractors: &[],
    },
    Case {
        name: "empty",
        query: "submarine ballast corrosion",
        useful: &[],
        distractors: &["distractor"],
    },
];

struct Case {
    name: &'static str,
    query: &'static str,
    useful: &'static [&'static str],
    distractors: &'static [&'static str],
}

#[derive(Default)]
struct Observation {
    ids: Vec<String>,
    calls: usize,
    words: usize,
    invalid_cites: usize,
    unqualified: usize,
    elapsed_us: u128,
    units: usize,
    citations: usize,
    false_joins: usize,
    // Every labeled source the caller was shown, including units past the
    // three it scores; this separates a low-ranked link from a wrong one.
    seen: BTreeSet<String>,
    exhausted: bool,
}

impl Observation {
    // The caller may not make another call once the shared budget is spent.
    fn spent(&self) -> bool {
        self.exhausted || self.units >= 3 || self.words >= WORDS
    }

    fn add(&mut self, id: &str) {
        if self.ids.len() < 3 && !self.ids.iter().any(|value| value == id) {
            self.ids.push(id.into());
        }
    }

    // Charges a response against the shared word budget before any of it is
    // consumed. A response that would overrun the budget spends the rest of it
    // and is refused whole, so no unit from it can be scored.
    fn admit(&mut self, value: &Value) -> bool {
        let words = response_words(value);
        if self.words + words > WORDS {
            self.words = WORDS;
            self.exhausted = true;
            return false;
        }
        self.words += words;
        let text = value.to_string();
        for (id, _, _) in CORPUS {
            if text.contains(&format!("\"message\":\"{id}\"")) || text.contains(&format!("#{id}@"))
            {
                self.seen.insert((*id).to_owned());
            }
        }
        true
    }
}

// Stage of a miss (design §6): the conversation is not retained, the right
// source reached the caller or the passage index but ranked below the three
// scored units, the arm filled its units with other sources, or nothing linked
// the request to any source.
fn attribute(
    retained: bool,
    seen: bool,
    rank: Option<usize>,
    returned_other: bool,
) -> &'static str {
    match (retained, seen, rank, returned_other) {
        (false, ..) => "missing_conversation",
        (true, true, ..) => "low_ranked_link",
        (true, false, Some(rank), _) if rank > 3 => "low_ranked_link",
        (true, false, _, true) => "wrong_link",
        (true, false, _, false) => "no_link",
    }
}

fn session(index: usize) -> String {
    format!(
        "7c2b9d14-8e5f-4a3b-b1c6-{:012x}",
        0x2f9e8d7a6b02_u64 + index as u64
    )
}

fn read(fixture: &Fixture, args: &[&str]) -> Value {
    Json.observe(fixture.cmd(args).arg("--json"))
}

fn corpus() -> Fixture {
    let fixture = Fixture::seeded();
    for (index, (id, project, text)) in CORPUS.iter().enumerate() {
        let sid = session(index);
        if index > 0 {
            subject::copy_session(&fixture, &sid);
        }
        support::sql(
            &fixture.root(),
            &format!("UPDATE sessions SET project='{project}' WHERE provider_session='{sid}'"),
        );
        let message = NewMessage {
            session: sid.parse().unwrap(),
            message: (*id).into(),
            role: Speaker::User,
            at: datetime!(2026-01-02 03:04:05 UTC),
            source_order: Some(0),
            text: (*text).into(),
        };
        Store::open(fixture.root())
            .write(|tx| tx.messages().put(&[message], &Redactor::new([])))
            .unwrap();
    }
    fixture
}

fn manifest(fixture: &Fixture) -> String {
    let path = fixture.elsewhere("manifest.json");
    let entities = json!([
        {"scope":"site","id":"site","names":["Lantern"],
         "facts":[{"slot":"represents","value":"Northside network","as_of":"2025-04-01"}]},
        {"scope":"network","id":"network","names":["Northside network"],
         "facts":[{"slot":"disputes","value":"council","as_of":"2025-03-01"}]}
    ]);
    std::fs::write(&path, json!({"version":1,"entities":entities}).to_string()).unwrap();
    support::make_private(&path);
    path.to_str().unwrap().to_owned()
}

fn span_check(dossier: &Value, obs: &mut Observation, manifest_cite: &str) {
    if let Some(span) = dossier.get("passage") {
        let id = span["message"].as_str().unwrap();
        let source = CORPUS.iter().enumerate().find(|(_, item)| item.0 == id);
        let valid = source.is_some_and(|(index, (_, _, text))| {
            let start = usize::try_from(span["start"].as_u64().unwrap()).unwrap();
            let end = usize::try_from(span["end"].as_u64().unwrap()).unwrap();
            start < end
                && text.get(start..end) == dossier["text"].as_str()
                && span["revision"].as_i64() == Some(1)
                && span["session"].as_str() == Some(session(index).as_str())
        });
        obs.citations += 1;
        obs.invalid_cites += usize::from(!valid);
        obs.add(id);
    }
    if let Some(directory) = dossier.get("directory") {
        if let Some(manifest) = directory["manifest"].as_str() {
            obs.citations += 1;
            obs.invalid_cites += usize::from(manifest != manifest_cite);
        }
        for citation in directory["citations"].as_array().unwrap() {
            let citation = citation.as_str().unwrap();
            obs.citations += 1;
            obs.invalid_cites +=
                usize::from(!CORPUS.iter().enumerate().any(|(index, (id, _, _))| {
                    citation == format!("2026-01-02 session:{}#{id}@1", session(index))
                }));
        }
    }
    if let Some(lines) = dossier["directory"]["lines"].as_array() {
        for line in lines {
            obs.citations += 1;
            let cite = line["cite"].as_str().unwrap();
            let valid = if line["state"] == "declared" {
                cite == manifest_cite
            } else {
                CORPUS
                    .iter()
                    .enumerate()
                    .any(|(index, (id, _, _))| cite == format!("session:{}#{id}@1", session(index)))
            };
            obs.invalid_cites += usize::from(!valid);
            if let Some(mentions) = line["later_mentions"]["citations"].as_array() {
                for citation in mentions {
                    obs.citations += 1;
                    obs.invalid_cites +=
                        usize::from(!CORPUS.iter().enumerate().any(|(index, (id, _, _))| {
                            citation.as_str()
                                == Some(
                                    format!("2026-01-02 session:{}#{id}@1", session(index))
                                        .as_str(),
                                )
                        }));
                }
            }
            if line["state"] == "declared" {
                obs.unqualified += usize::from(
                    line["as_of"].as_str().is_none()
                        || line["later_mentions"].is_null()
                        || line["cite"].as_str().is_none(),
                );
            }
        }
    }
}

#[test]
fn passage_citations_require_exact_revision_and_nonempty_unicode_span() {
    let message = "unicode";
    let (index, (_, _, message_text)) = CORPUS
        .iter()
        .enumerate()
        .find(|(_, item)| item.0 == message)
        .unwrap();
    let passage_text = "Café";
    let end = passage_text.len();
    let exact = json!({
        "passage": {
            "message": message,
            "start": 0,
            "end": end,
            "revision": 1,
            "session": session(index),
        },
        "text": passage_text,
    });
    assert_eq!(message_text.get(0..end), Some(passage_text));

    let mut outcome = Observation::default();
    span_check(&exact, &mut outcome, "");
    assert_eq!(outcome.invalid_cites, 0, "exact Unicode passage: {exact}");

    let mut stale = exact.clone();
    stale["passage"]["revision"] = json!(2);
    let mut outcome = Observation::default();
    span_check(&stale, &mut outcome, "");
    assert_eq!(outcome.invalid_cites, 1, "stale revision: {stale}");

    let mut empty = exact;
    empty["passage"]["end"] = json!(0);
    empty["text"] = json!("");
    let mut outcome = Observation::default();
    span_check(&empty, &mut outcome, "");
    assert_eq!(outcome.invalid_cites, 1, "empty span: {empty}");
}

// Count all string values actually returned, including metadata, snippets and
// directory lines. Calls are charged even when the result is empty.
fn response_words(value: &Value) -> usize {
    match value {
        Value::String(text) => text.split_whitespace().count(),
        Value::Array(items) => items.iter().map(response_words).sum(),
        Value::Object(items) => items.values().map(response_words).sum(),
        Value::Null | Value::Bool(_) | Value::Number(_) => 0,
    }
}

// Diagnostic index rank is not included in caller costs.
fn passage_rank(fixture: &Fixture, query: &str, id: &str) -> Option<usize> {
    let ids: Vec<scribe_core::SessionId> = (0..CORPUS.len())
        .map(|index| session(index).parse().unwrap())
        .collect();
    let refs: Vec<_> = ids.iter().collect();
    let tokens: Vec<String> = query
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| {
            !word.is_empty()
                && (!scribe_core::text::tokens(word).is_empty()
                    || word.chars().any(char::is_numeric)
                    || word.chars().all(char::is_uppercase))
        })
        .map(str::to_lowercase)
        .collect();
    let store = Store::open(fixture.root());
    let snapshot = store.read();
    let mut ranks = BTreeMap::new();
    for stem in [false, true] {
        for (key, (_, count)) in snapshot
            .messages()
            .passage_hits(&tokens, &refs, stem)
            .unwrap()
        {
            *ranks.entry(key).or_insert(0) += count;
        }
    }
    let mut hits: Vec<_> = ranks.into_iter().collect();
    hits.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    hits.iter()
        .position(|((_, candidate), _)| candidate == id)
        .map(|rank| rank + 1)
}

// Arms 1 and 3 call `search`; arm 3 also reads the first hit of each round to
// form the next query. `call` runs one CLI command, so a test can script the
// responses and count the calls the loop makes.
fn search_arm(
    first_query: &str,
    iterative: bool,
    call: &mut dyn FnMut(&[&str]) -> Value,
) -> Observation {
    let mut outcome = Observation::default();
    let mut query = first_query.to_string();
    for round in 0..if iterative { 3 } else { 1 } {
        if outcome.spent() {
            break;
        }
        let limit = (3 - outcome.units).to_string();
        let hits = if iterative {
            call(&["search", &query, "--limit", &limit, "--kind", "message"])
        } else {
            call(&["search", &query, "--limit", &limit])
        };
        outcome.calls += 1;
        if !outcome.admit(&hits) {
            break;
        }
        let mut next = None;
        for hit in hits["hits"].as_array().unwrap() {
            if outcome.units >= 3 {
                break;
            }
            outcome.units += 1;
            if let Some(id) = hit["message"].as_str() {
                outcome.add(id);
                // The shared budget forbids a read whose query no round can use.
                if iterative
                    && round < 2
                    && next.is_none()
                    && !outcome.spent()
                    && let Some(index) = CORPUS.iter().position(|item| item.0 == id)
                {
                    let full = call(&["message", "show", &session(index), id]);
                    outcome.calls += 1;
                    if outcome.admit(&full) {
                        let text = full["messages"][0]["text"].as_str().unwrap();
                        next = Some(
                            text.split_whitespace()
                                .take(8)
                                .collect::<Vec<_>>()
                                .join(" "),
                        );
                    }
                }
            }
        }
        if let Some(next_query) =
            next.filter(|candidate| !candidate.is_empty() && *candidate != query)
        {
            query = next_query;
        } else {
            break;
        }
    }
    outcome
}

fn run(fixture: &Fixture, case: &Case, arm: usize, manifest_cite: &str) -> Observation {
    let start = Instant::now();
    let mut outcome = Observation::default();
    if arm == 4 {
        let found = read(fixture, &["context", case.query]);
        outcome.calls += 1;
        let dossiers = if outcome.admit(&found) {
            found["dossiers"].as_array().unwrap().as_slice()
        } else {
            &[]
        };
        let mut next = None;
        for dossier in dossiers.iter().take(3) {
            outcome.units += 1;
            span_check(dossier, &mut outcome, manifest_cite);
            if case.name == "site"
                && dossier["project"] == "lighting"
                && dossier.get("directory").is_some()
            {
                let directory = &dossier["directory"];
                outcome.false_joins +=
                    usize::from(directory.to_string().contains("Northside network"));
            }
            // The fixed caller chooses the named network line, never an automatic walk.
            if case.name == "site" {
                next = dossier["directory"]["lines"]
                    .as_array()
                    .and_then(|lines| {
                        lines
                            .iter()
                            .find(|line| line["value"] == "Northside network")
                    })
                    .and_then(|line| line["subject_id"].as_str())
                    .map(str::to_owned)
                    .or(next);
            }
        }
        if let Some(id) = next.filter(|_| !outcome.spent()) {
            let page = read(fixture, &["context", "--expand", &id]);
            outcome.calls += 1;
            let dossiers = if outcome.admit(&page) {
                page["dossiers"].as_array().unwrap().as_slice()
            } else {
                &[]
            };
            for dossier in dossiers.iter().take(3 - outcome.units.min(3)) {
                outcome.units += 1;
                span_check(dossier, &mut outcome, manifest_cite);
            }
        }
    } else if arm == 2 {
        // Direct Layer-1 passage indexes, independent of discovery'value units/anchors.
        let ids: Vec<scribe_core::SessionId> = (0..CORPUS.len())
            .map(|index| session(index).parse().unwrap())
            .collect();
        let refs: Vec<_> = ids.iter().collect();
        let tokens: Vec<String> = case
            .query
            .split(|character: char| !character.is_alphanumeric())
            .filter(|value| {
                !value.is_empty()
                    && (!scribe_core::text::tokens(value).is_empty()
                        || value.chars().any(char::is_numeric)
                        || value.chars().all(char::is_uppercase))
            })
            .map(str::to_lowercase)
            .collect();
        let store = Store::open(fixture.root());
        let snapshot = store.read();
        let mut ranks = BTreeMap::new();
        for stem in [false, true] {
            for (key, (_, count)) in snapshot
                .messages()
                .passage_hits(&tokens, &refs, stem)
                .unwrap()
            {
                *ranks.entry(key).or_insert(0) += count;
            }
        }
        outcome.calls += 1;
        let mut hits: Vec<_> = ranks.into_iter().collect();
        hits.sort_by(|actual, right| right.1.cmp(&actual.1).then(actual.0.cmp(&right.0)));
        for ((_, id), _) in hits.iter().take(3) {
            let text = CORPUS.iter().find(|item| item.0 == id).unwrap().2;
            let index = CORPUS.iter().position(|item| item.0 == id).unwrap();
            if !outcome.admit(&json!({
                "session": session(index), "message": id, "text": text
            })) {
                break;
            }
            outcome.units += 1;
            outcome.add(id);
        }
    } else {
        outcome = search_arm(case.query, arm == 3, &mut |args| read(fixture, args));
    }
    outcome.elapsed_us = start.elapsed().as_micros();
    outcome
}

#[test]
fn evaluation_and_gate_zero() {
    let fixture = corpus();
    let before = support::snapshot(&fixture.root());
    let inventory = read(&fixture, &["context", "inventory"]);
    assert_eq!(inventory["total"], CORPUS.len());
    assert_eq!(inventory["assistant_coverage"], "cited_only");
    assert_eq!(inventory["self_contained"], 5);
    assert_eq!(inventory["by_kind"]["dependent_reply"]["total"], 3);
    assert_eq!(inventory["by_kind"]["question"]["total"], 2);
    let mut ids = BTreeSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut args = vec!["message", "list", "--limit", "3"];
        if let Some(ref token) = cursor {
            args.extend(["--cursor", token]);
        }
        let page = read(&fixture, &args);
        for row in page["messages"].as_array().unwrap() {
            let id = row["message"].as_str().unwrap();
            let index = CORPUS.iter().position(|item| item.0 == id).unwrap();
            assert!(ids.insert(id.to_owned()));
            assert_eq!(row["text"], CORPUS[index].2);
            assert_eq!(row["session"], session(index));
        }
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(ids.len(), CORPUS.len());
    assert_eq!(before, support::snapshot(&fixture.root()));
    eprintln!("gate0={inventory}");
    let path = manifest(&fixture);
    let bytes = std::fs::read(&path).unwrap();
    let manifest_cite = format!(
        "{}@{}",
        path,
        Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let db = fixture.root().join("scribe.db");
    let size_before = std::fs::metadata(&db).unwrap().len();
    let indexing = Instant::now();
    read(
        &fixture,
        &[
            "context",
            "rebuild",
            "--layer",
            "anchors",
            "--manifest",
            &path,
        ],
    );
    let indexing_us = indexing.elapsed().as_micros();
    let size_after = std::fs::metadata(&db).unwrap().len();
    let stable = support::snapshot(&fixture.root());
    eprintln!(
        "indexing_us={indexing_us} db_bytes_before={size_before} db_bytes_after={size_after}"
    );
    let mut totals = [(0_usize, 0_usize, 0_usize, 0_usize); 4];
    let mut stages = BTreeMap::new();
    let mut covered = BTreeSet::new();
    for case in CASES {
        for arm in 1..=4 {
            let outcome = run(&fixture, case, arm, &manifest_cite);
            let found = case
                .useful
                .iter()
                .filter(|id| outcome.ids.iter().any(|actual| actual == **id))
                .count();
            let distractors = case
                .distractors
                .iter()
                .filter(|id| outcome.ids.iter().any(|actual| actual == **id))
                .count();
            covered.extend(outcome.ids.iter().cloned());
            // Held-out comparison excludes the authored overview examples.
            if ["design", "debugging", "review", "empty"].contains(&case.name) {
                totals[arm - 1].0 += found;
                totals[arm - 1].1 += case.useful.len();
                totals[arm - 1].2 += outcome.calls;
                totals[arm - 1].3 += outcome.words;
            }
            let missing = case
                .useful
                .iter()
                .filter(|id| !outcome.ids.iter().any(|actual| actual == **id))
                .collect::<Vec<_>>();
            for id in &missing {
                let retained = CORPUS.iter().any(|entry| entry.0 == **id);
                let rank = retained
                    .then(|| passage_rank(&fixture, case.query, id))
                    .flatten();
                let stage = attribute(
                    retained,
                    outcome.seen.contains(**id),
                    rank,
                    !outcome.ids.is_empty(),
                );
                *stages.entry((arm, stage)).or_insert(0_usize) += 1;
                eprintln!(
                    "miss case={} arm={} source={} stage={} passage_rank={:?} returned={:?}",
                    case.name, arm, id, stage, rank, outcome.ids
                );
            }
            eprintln!(
                "case={} arm={} recall={}/{} calls={} words={} empty_returns={} distractors={} invalid_citations={}/{} unqualified={} false_joins={} units={} latency_us={} missing={:?}",
                case.name,
                arm,
                found,
                case.useful.len(),
                outcome.calls,
                outcome.words,
                if case.useful.is_empty() {
                    outcome.units
                } else {
                    0
                },
                distractors,
                outcome.invalid_cites,
                outcome.citations,
                outcome.unqualified,
                outcome.false_joins,
                outcome.units,
                outcome.elapsed_us,
                missing
            );
            assert_eq!(outcome.invalid_cites, 0);
            assert_eq!(outcome.unqualified, 0);
            assert_eq!(outcome.false_joins, 0);
            assert!(outcome.words <= WORDS);
            assert!(outcome.units <= 3);
        }
    }
    eprintln!("miss_stages={stages:?}");
    eprintln!(
        "coverage unique_message_sources={}/{}",
        covered.len(),
        CORPUS.len()
    );
    eprintln!(
        "held_out arm3={:?} arm4={:?} (found, relevant, calls, returned_words); word counts include returned string metadata; latency and storage are measurements, not stable thresholds",
        totals[2], totals[3]
    );
    assert_eq!(stable, support::snapshot(&fixture.root()));
    assert_eq!(BASE, session(0));
}

// Interpretation is explicitly outside Stage 2: these turns test that the
// anchor layer exposes evidence without promoting it to a current route.
#[test]
fn currency_variations_do_not_invent_interpretations() {
    for (name, initial, later) in [
        (
            "stated_transfer",
            "The Northside network sends disputes to the council.",
            "The local coordinators handle disputes now, not the council.",
        ),
        (
            "silent_transfer",
            "The Northside network sends disputes to the council.",
            "The local coordinators handle disputes now.",
        ),
        (
            "missing_referent",
            "The Northside network sends disputes to the council.",
            "Go with the second one, the council is too slow.",
        ),
        (
            "proposed_only",
            "Maybe the council should take disputes for the Northside network.",
            "The meeting ended without a decision.",
        ),
        (
            "retired",
            "The Northside network sends disputes to the council.",
            "The council was dissolved in May.",
        ),
    ] {
        let fixture = Fixture::seeded();
        let messages: Vec<_> = [initial, later]
            .iter()
            .enumerate()
            .map(|(index, text)| NewMessage {
                session: BASE.parse().unwrap(),
                message: format!("{name}-{index}"),
                role: Speaker::User,
                at: datetime!(2026-01-02 03:04:05 UTC),
                source_order: Some(i64::try_from(index).unwrap()),
                text: (*text).into(),
            })
            .collect();
        Store::open(fixture.root())
            .write(|tx| tx.messages().put(&messages, &Redactor::new([])))
            .unwrap();
        support::sql(
            &fixture.root(),
            &format!("UPDATE sessions SET project='site' WHERE provider_session='{BASE}'"),
        );
        let path = fixture.elsewhere("currency.json");
        let entities =
            json!([{"scope":"site","id":"network","names":["Northside network"],"facts":[]}]);
        std::fs::write(&path, json!({"version":1,"entities":entities}).to_string()).unwrap();
        support::make_private(&path);
        read(
            &fixture,
            &[
                "context",
                "rebuild",
                "--layer",
                "anchors",
                "--manifest",
                path.to_str().unwrap(),
            ],
        );
        let result = read(&fixture, &["context", "Northside network"]);
        let lines = result["dossiers"][0]["directory"]["lines"]
            .as_array()
            .unwrap();
        assert!(
            lines.iter().all(|line| line["state"] != "stated"
                && line["state"] != "proposed"
                && line["state"] != "retired"),
            "{name}: {result}"
        );
        assert!(
            lines.iter().all(|line| line["slot"] != "disputes"),
            "{name}: {result}"
        );
        eprintln!("currency={name} interpretation=not_available evidence_only");
    }
}

// The corpus also probes each name-only variation independently. Stage 2 has
// no interpretation layer: it must not invent stated/proposed/retired states.
#[test]
fn name_only_variations_remain_bounded_and_scoped() {
    let fixture = corpus();
    let path = manifest(&fixture);
    read(
        &fixture,
        &[
            "context",
            "rebuild",
            "--layer",
            "anchors",
            "--manifest",
            &path,
        ],
    );
    let site = read(&fixture, &["context", "Design Lantern", "--about", "site"]);
    let site_dossier = &site["dossiers"][0];
    let link = site_dossier["directory"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["value"] == "Northside network")
        .unwrap();
    let network = link["subject_id"].as_str().unwrap();
    let restricted = read(
        &fixture,
        &[
            "context",
            "Design Lantern",
            "--about",
            "site",
            "--project",
            "site",
        ],
    );
    assert!(!restricted.to_string().contains("council"));
    assert!(!restricted.to_string().contains(&session(5)));
    assert!(!restricted.to_string().contains("#network@"));
    assert!(!restricted.to_string().contains("Northside network\""));
    assert_eq!(restricted["dossiers"][0]["directory"]["total"], 0);
    let expanded = read(&fixture, &["context", "--expand", network]);
    assert_eq!(
        expanded["dossiers"][0]["directory"]["lines"][0]["value"],
        "council"
    );

    let busy: Vec<_> = (0..32)
        .map(|index| NewMessage {
            session: session(7).parse().unwrap(),
            message: format!("lighting-{index}"),
            role: Speaker::User,
            at: datetime!(2026-01-02 03:04:05 UTC),
            source_order: Some(i64::from(index) + 1),
            text: format!("Lantern stage light rehearsal number {index}."),
        })
        .collect();
    Store::open(fixture.root())
        .write(|tx| tx.messages().put(&busy, &Redactor::new([])))
        .unwrap();
    read(
        &fixture,
        &[
            "context",
            "rebuild",
            "--layer",
            "anchors",
            "--manifest",
            &path,
        ],
    );
    let busy_site = read(&fixture, &["context", "Design Lantern", "--about", "site"]);
    assert_eq!(busy_site["dossiers"][0]["project"], "site");
    for dossier in busy_site["dossiers"].as_array().unwrap() {
        if dossier["project"] == "lighting" {
            assert!(
                !dossier["directory"]
                    .to_string()
                    .contains("Northside network")
            );
        }
    }

    read(&fixture, &["context", "rebuild", "--layer", "anchors"]);
    let unanchored = read(&fixture, &["context", "Design Lantern", "--about", "site"]);
    assert!(!unanchored.to_string().contains("council"));
    assert!(
        unanchored["dossiers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|dossier| {
                dossier["tentative"]
                    .as_str()
                    .is_some_and(|text| text.contains("Northside"))
            })
    );
    let generic = Fixture::seeded();
    let turns = [
        "Lantern represents the workshops.",
        "The workshops chose the council.",
    ];
    let messages: Vec<_> = turns
        .iter()
        .enumerate()
        .map(|(index, text)| NewMessage {
            session: BASE.parse().unwrap(),
            message: format!("generic-{index}"),
            role: Speaker::User,
            at: datetime!(2026-01-02 03:04:05 UTC),
            source_order: Some(i64::try_from(index).unwrap()),
            text: (*text).into(),
        })
        .collect();
    Store::open(generic.root())
        .write(|tx| tx.messages().put(&messages, &Redactor::new([])))
        .unwrap();
    read(&generic, &["context", "rebuild", "--layer", "anchors"]);
    let generic_result = read(&generic, &["context", "Lantern"]);
    assert!(generic_result["dossiers"][0].get("tentative").is_none());
    assert!(!generic_result.to_string().contains("council"));

    let facts: Vec<_> = (0..30)
        .map(|index| {
            json!({"slot":format!("role-{index:02}"),"value":"steward","as_of":"2025-02-01"})
        })
        .chain(std::iter::once(
            json!({"slot":"disputes","value":"council","as_of":"2025-01-01"}),
        ))
        .collect();
    let entities = json!([
        {"scope":"site","id":"site","names":["Lantern"],
         "facts":[{"slot":"represents","value":"Northside network","as_of":"2025-04-01"}]},
        {"scope":"network","id":"network","names":["Northside network"],
         "facts":[{"slot":"governance","value":"Workshop committee","as_of":"2025-03-01"}]},
        {"scope":"network","id":"committee","names":["Workshop committee"],
         "facts":[{"slot":"cycle","value":"Northside network","as_of":"2025-01-01"}]}
    ]);
    // Add actual source for the third subject; declared identities require visible evidence.
    let committee = NewMessage {
        session: session(5).parse().unwrap(),
        message: "committee".into(),
        role: Speaker::User,
        at: datetime!(2026-01-02 03:04:05 UTC),
        source_order: Some(1),
        text: "Workshop committee meets monthly.".into(),
    };
    Store::open(fixture.root())
        .write(|tx| tx.messages().put(&[committee], &Redactor::new([])))
        .unwrap();
    std::fs::write(&path, json!({"version":1,"entities":entities}).to_string()).unwrap();
    read(
        &fixture,
        &[
            "context",
            "rebuild",
            "--layer",
            "anchors",
            "--manifest",
            &path,
        ],
    );
    let start = read(&fixture, &["context", "Design Lantern", "--about", "site"]);
    assert!(!start.to_string().contains("Workshop committee"));
    let next = start["dossiers"][0]["directory"]["lines"][0]["subject_id"]
        .as_str()
        .unwrap();
    let middle = read(&fixture, &["context", "--expand", next]);
    let third = middle["dossiers"][0]["directory"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["value"] == "Workshop committee")
        .unwrap()["subject_id"]
        .as_str()
        .unwrap();
    let last = read(&fixture, &["context", "--expand", third]);
    assert_eq!(
        last["dossiers"][0]["directory"]["lines"][0]["subject_id"],
        next
    );
    let hub =
        json!([{"scope":"network","id":"network","names":["Northside network"],"facts":facts}]);
    std::fs::write(&path, json!({"version":1,"entities":hub}).to_string()).unwrap();
    read(
        &fixture,
        &[
            "context",
            "rebuild",
            "--layer",
            "anchors",
            "--manifest",
            &path,
        ],
    );
    let result = read(
        &fixture,
        &["context", "Northside network", "--project", "network"],
    );
    let directory = &result["dossiers"][0]["directory"];
    assert_eq!(directory["shown"], 12);
    assert_eq!(directory["total"], 31);
    let id = result["dossiers"][0]["subject_id"].as_str().unwrap();
    let exact = read(&fixture, &["context", "--expand", id, "--slot", "disputes"]);
    assert_eq!(
        exact["dossiers"][0]["directory"]["lines"][0]["value"],
        "council"
    );
    eprintln!(
        "variations: no_manifest=tentative generic=no_join hub=31 three_step=caller_expands scope=isolated cycle=bounded; transfer/proposed/retired=not interpreted by layer 2"
    );
}

// The harness's own scoring rules: the report's budget and miss stages are
// only as trustworthy as these, and no CLI response can force each branch.
#[test]
fn budget_refuses_overrun_and_misses_are_attributed_by_stage() {
    let mut outcome = Observation {
        words: WORDS - 1,
        ..Observation::default()
    };
    assert!(!outcome.spent());
    assert!(!outcome.admit(&json!({"message": "r1", "text": "two words"})));
    assert!(outcome.spent());
    assert_eq!(outcome.words, WORDS);
    assert!(outcome.seen.is_empty());
    let mut fresh = Observation::default();
    assert!(fresh.admit(&json!({"cite": "session:x#network@1"})));
    assert!(fresh.seen.contains("network"));
    for (retained, seen, rank, other, stage) in [
        (false, false, None, true, "missing_conversation"),
        (true, true, Some(1), true, "low_ranked_link"),
        (true, false, Some(4), true, "low_ranked_link"),
        (true, false, Some(2), true, "wrong_link"),
        (true, false, None, true, "wrong_link"),
        (true, false, None, false, "no_link"),
    ] {
        assert_eq!(attribute(retained, seen, rank, other), stage);
    }
}

// Two hits in round one and one in round two fill the three units. The third
// hit may not trigger a read for a round that cannot run, and the reported
// calls and words equal what was actually issued.
#[test]
fn iterative_search_stops_reading_once_the_third_unit_is_spent() {
    let mut issued: Vec<String> = Vec::new();
    let mut searches = 0;
    let mut charged = 0;
    let mut call = |args: &[&str]| {
        issued.push(args[..2].join(" "));
        let value = if args[0] == "search" {
            searches += 1;
            if searches == 1 {
                assert_eq!(args[2..], ["--limit", "3", "--kind", "message"]);
                json!({"hits": [{"message": "r1"}, {"message": "r3"}]})
            } else {
                assert_eq!(args[2..], ["--limit", "1", "--kind", "message"]);
                json!({"hits": [{"message": "r4"}]})
            }
        } else {
            let id = args[3];
            let text = CORPUS.iter().find(|item| item.0 == id).unwrap().2;
            json!({"messages": [{"text": text}]})
        };
        charged += response_words(&value);
        value
    };
    let outcome = search_arm("booked", true, &mut call);
    assert_eq!(
        issued
            .iter()
            .filter(|entry| entry.starts_with("search"))
            .count(),
        2
    );
    assert_eq!(
        issued
            .iter()
            .filter(|entry| *entry == "message show")
            .count(),
        1,
        "no read after unit three: {issued:?}"
    );
    assert_eq!(issued.len(), 3, "{issued:?}");
    assert_eq!(
        issued.last().map(String::as_str),
        Some("search What if someone has already booked it?")
    );
    assert_eq!(outcome.calls, issued.len());
    assert_eq!(outcome.words, charged);
    assert_eq!(outcome.units, 3);
    assert_eq!(outcome.ids, ["r1", "r3", "r4"]);
}
