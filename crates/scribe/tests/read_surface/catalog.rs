//! Evidence gate for record inspection, discovery and dry inventory.

use scribe_core::message::NewMessage;
use scribe_core::{Redactor, Speaker, Store};
use serde_json::{Value, json};
use time::macros::datetime;

use crate::support::command::Exit::{Capture, Success};
use crate::support::command::{Expectation, Json};
use crate::support::{self, Fixture, entry_text, seed_records, sql};

const SESSION: &str = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02";

const PROJECT: &str = "constellation-works/scribe";

const REBUILD: &[&str] = &["context", "rebuild", "--layer", "anchors"];

fn read(fixture: &Fixture, args: &[&str]) -> Value {
    Json.observe(fixture.cmd(args).arg("--json"))
}

fn put(fixture: &Fixture, lines: &[&str]) {
    put_session(fixture, SESSION, lines);
}

fn put_session(fixture: &Fixture, session: &str, lines: &[&str]) {
    let messages: Vec<_> = lines
        .iter()
        .enumerate()
        .map(|(index, line)| NewMessage {
            session: session.parse().unwrap(),
            message: format!("turn-{index}"),
            role: Speaker::User,
            at: datetime!(2026-01-02 03:04:05 UTC),
            source_order: Some(i64::try_from(index).unwrap()),
            text: (*line).to_owned(),
        })
        .collect();
    let redactor = Redactor::new([("SECRET".into(), "long-secret".into())]);
    Store::open(fixture.root())
        .write(|tx| tx.messages().put(&messages, &redactor))
        .unwrap();
}

#[test]
fn pages_preserve_repeated_turns_and_reject_changed_scope() {
    let fixture = Fixture::seeded();
    put(
        &fixture,
        &["first", "same sentence", "same sentence", "last"],
    );
    support::set_switch(&fixture.root(), SESSION, "due", "1");
    let first = read(&fixture, &["message", "list", "--limit", "2"]);
    assert_eq!(first["pending_indexing"], json!([SESSION]));
    assert_eq!(first["range"], json!([0, 2]));
    assert_eq!(first["remaining_pages"], 1);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = read(
        &fixture,
        &["message", "list", "--limit", "2", "--cursor", cursor],
    );
    let ids: Vec<_> = [&first, &second]
        .into_iter()
        .flat_map(|page| page["messages"].as_array().unwrap())
        .map(|turn| turn["message"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["turn-0", "turn-1", "turn-2", "turn-3"]);
    assert_eq!(second["next_cursor"], Value::Null);
    let around = read(&fixture, &["message", "show", "turn-1", "--around", "1"]);
    assert_eq!(around["messages"][0]["context"], true);
    assert_eq!(around["messages"][1]["context"], false);
    assert_eq!(around["messages"][2]["context"], true);
    let stale = |extra: &[&str]| {
        let mut command = fixture.cmd(&["message", "list", "--cursor", cursor, "--json"]);
        let out = Capture.observe(command.args(extra));
        assert!(!out.status.success());
        assert!(support::text(&out.stderr).contains("message_cursor"));
    };
    stale(&["--speaker", "user"]);
    stale(&["--project", PROJECT]);
    sql(
        &fixture.root(),
        &format!("UPDATE sessions SET active=0 WHERE provider_session='{SESSION}'"),
    );
    stale(&[]);
    assert_eq!(read(&fixture, &["message", "list"])["total"], 0);
    assert_eq!(read(&fixture, &["context", "inventory"])["total"], 0);
}

fn cited(number: usize, content: &str, topic: &str, source: &str) -> String {
    entry_text(number, content)
        .replace(
            "session: s-1, message: null",
            &format!("session: {SESSION}, message: {source}"),
        )
        .replace("project: scribe", &format!("project: {PROJECT}"))
        .replace("topics: []", &format!("topics: [{topic}]"))
}

#[test]
fn citations_select_utf8_passages_without_session_or_neighbor_expansion() {
    let fixture = Fixture::seeded();
    let first = cited(41, "café", "beans", "turn-0");
    let second = cited(42, "写真", "photos", "turn-0");
    let absent = cited(43, "missing", "beans", "absent");
    seed_records(&fixture.root(), &[&first, &second, &absent]);
    put(
        &fixture,
        &[
            "long-secret 🦀 #scribe preferences: café\n#scribe preferences: 写真",
            "unrelated",
        ],
    );
    let list = || {
        read(
            &fixture,
            &[
                "message",
                "list",
                "--session",
                SESSION,
                "--tag",
                "preferences",
            ],
        )
    };
    let page = list();
    assert_eq!(page["total"], 1, "{page}");
    assert_eq!(page["gaps"], json!(["preferences-43"]));
    let turn = &page["messages"][0];
    assert_eq!(turn["fidelity"], "masked");
    let text = turn["text"].as_str().unwrap();
    assert!(!text.contains("long-secret"));
    let ranges = turn["passages"].as_array().unwrap();
    assert_eq!(ranges.len(), 2);
    for (evidence, expected) in ranges.iter().zip(["café", "写真"]) {
        let span = &evidence["passage"];
        let start: usize = serde_json::from_value(span["start"].clone()).unwrap();
        let end: usize = serde_json::from_value(span["end"].clone()).unwrap();
        assert_eq!(&text[start..end], expected);
    }
    let photos = read(
        &fixture,
        &[
            "message",
            "list",
            "--topic",
            "photos",
            "--tag",
            "preferences",
        ],
    );
    assert_eq!(
        photos["messages"][0]["passages"].as_array().unwrap().len(),
        1
    );
    assert_eq!(photos["gaps"], json!([]));
    assert_eq!(
        read(&fixture, &["message", "list", "--topic", "merge-policy"])["total"],
        0
    );
    sql(
        &fixture.root(),
        &format!("INSERT INTO forgotten_messages VALUES ('{SESSION}','absent')"),
    );
    assert_eq!(list()["gaps"], json!([]));
    sql(
        &fixture.root(),
        &format!("UPDATE sessions SET active=0 WHERE provider_session='{SESSION}'"),
    );
    assert_eq!(list()["gaps"], json!([]));
    assert_eq!(list()["total"], 0);
}

#[test]
fn direct_hits_survive_stemming_and_inventory_is_read_only() {
    let fixture = Fixture::seeded();
    put(
        &fixture,
        &[
            "Council owns reservations.",
            "go with the second one",
            "Who handles requests?",
        ],
    );
    let before = support::snapshot(&fixture.root());
    let result = Success.stdin(b"reserve").observe(&mut fixture.cmd(&[
        "context",
        "--about",
        "elsewhere",
        "--stdin",
        "--json",
    ]));
    let found: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(found["layers"], json!(["record"]));
    assert_eq!(found["status"], "complete", "{found}");
    assert_eq!(found["dossiers"][0]["routes"], json!({"stemmed":1}));
    assert_eq!(found["dossiers"][0]["passage"]["message"], "turn-0");
    let both = read(&fixture, &["context", "reservations", "--project", PROJECT]);
    assert_eq!(both["dossiers"][0]["score"], json!(2.0 / 61.0));
    assert_eq!(
        read(&fixture, &["context", "reserve", "--project", "other"])["status"],
        "no_match"
    );
    let inventory = read(&fixture, &["context", "inventory"]);
    assert_eq!(inventory["total"], 3);
    assert_eq!(inventory["self_contained"], 1);
    assert_eq!(inventory["by_kind"]["dependent_reply"]["share"], 0.0);
    assert_eq!(inventory["assistant_coverage"], "cited_only");
    assert_eq!(support::snapshot(&fixture.root()), before);
}

#[test]
fn unavailable_layers_are_explicit() {
    let fixture = Fixture::new();
    assert_eq!(
        read(&fixture, &["context", "reserve"])["status"],
        "unavailable"
    );
    for flag in ["--anchor", "--subject"] {
        let page = read(&fixture, &["message", "list", flag, "value"]);
        assert_eq!(page["total"], 0);
        assert!(
            page["warnings"][0]
                .as_str()
                .unwrap()
                .contains("unavailable")
        );
    }
    assert!(!fixture.root().exists());
}

#[test]
fn assistant_passage_is_separate_from_instruction_and_approval() {
    let fixture = Fixture::seeded();
    let approval = format!(
        "\ninstruction: {{session: {SESSION}, message: turn-2, \
         at: 2026-01-02T03:04:05Z, quote: approve}}"
    );
    let entry = cited(45, "Café closes early", "hours", "turn-1")
        .replace(
            "kind: instruction",
            "kind: message, role: assistant, message: turn-0, \
            at: 2026-01-02T03:04:05Z",
        )
        .replace(
            "#scribe preferences: Café closes early",
            "#scribe preferences: record that",
        )
        .replace(
            "approved_by: null",
            "approved_by: {kind: agent, name: codex}",
        )
        .replace("\ninstruction: null", &approval);
    seed_records(&fixture.root(), &[&entry]);
    put(
        &fixture,
        &[
            "Café closes early.",
            "#scribe preferences: record that",
            "approve",
        ],
    );
    let list = || {
        read(
            &fixture,
            &[
                "message",
                "list",
                "--speaker",
                "assistant",
                "--topic",
                "hours",
            ],
        )
    };
    assert_eq!(list()["gaps"], json!(["preferences-45"]));
    sql(
        &fixture.root(),
        "UPDATE messages SET role='assistant' WHERE message='turn-0'",
    );
    let page = list();
    assert_eq!(page["total"], 1, "{page}");
    let evidence = &page["messages"][0]["passages"][0];
    assert_eq!(evidence["passage"]["message"], "turn-0");
    assert_eq!(evidence["instruction"]["message"], "turn-1");
    assert_eq!(evidence["approval"]["message"], "turn-2");
    sql(
        &fixture.root(),
        "UPDATE messages SET group_only=1 WHERE message='turn-0'",
    );
    assert_eq!(list()["total"], 0);
    assert_eq!(list()["gaps"], json!([]));
    assert_eq!(
        read(&fixture, &["context", "closes"])["dossiers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "message")
            .count(),
        0
    );
}

#[test]
fn long_direct_hits_keep_the_match_inside_the_cited_budget() {
    let fixture = Fixture::seeded();
    let long = format!("{}needle {}", "日本語 ".repeat(1300), "café ".repeat(1400));
    put(&fixture, &[&long]);
    let found = read(&fixture, &["context", "needle"]);
    assert_eq!(found["words"], 1200);
    assert_eq!(found["truncated"], true);
    let item = &found["dossiers"][0];
    let start: usize = serde_json::from_value(item["passage"]["start"].clone()).unwrap();
    let end: usize = serde_json::from_value(item["passage"]["end"].clone()).unwrap();
    assert!(long[start..end].contains("needle"));
    assert_eq!(item["text"], &long[start..end]);
}

#[test]
fn forgotten_turn_is_neither_a_match_a_neighbor_nor_a_gap() {
    let fixture = Fixture::seeded();
    let entry = cited(51, "marigold", "gardens", "turn-1");
    seed_records(&fixture.root(), &[&entry]);
    put(
        &fixture,
        &["before", "#scribe preferences: marigold", "after"],
    );
    let page = read(&fixture, &["message", "list", "--limit", "1"]);
    let cursor = page["next_cursor"].as_str().unwrap();
    assert_eq!(
        read(&fixture, &["message", "list", "--topic", "gardens"])["total"],
        1
    );
    sql(
        &fixture.root(),
        &format!(
            "INSERT INTO forgotten_messages VALUES ('{SESSION}', 'turn-1');
         DELETE FROM messages WHERE session='{SESSION}' AND message='turn-1';"
        ),
    );
    let fresh = read(&fixture, &["message", "list", "--topic", "gardens"]);
    assert_eq!(fresh["total"], 0);
    assert_eq!(fresh["gaps"], json!([]));
    let around = read(&fixture, &["message", "show", "turn-0", "--around", "1"]);
    assert_eq!(around["messages"][1]["message"], "turn-2");
    let stale =
        Capture.observe(&mut fixture.cmd(&["message", "list", "--cursor", cursor, "--json"]));
    assert!(!stale.status.success());
    assert!(support::text(&stale.stderr).contains("message_cursor"));
    assert_eq!(read(&fixture, &["context", "inventory"])["total"], 2);
}

fn manifest(fixture: &Fixture, entities: Value) -> String {
    let path = fixture.root().join("anchors.json");
    std::fs::write(&path, json!({"version":1,"entities":entities}).to_string()).unwrap();
    support::make_private(&path);
    path.to_str().unwrap().to_owned()
}

#[test]
fn rebuild_keeps_a_stage_after_publication_failure_and_audits_both_outcomes() {
    let fixture = Fixture::seeded();
    put(&fixture, &["ORB-42"]);
    let path = manifest(&fixture, json!([]));
    let mut args = REBUILD.to_vec();
    args.extend(["--manifest", &path]);
    sql(
        &fixture.root(),
        "CREATE TRIGGER interrupt_publication BEFORE UPDATE OF visible ON catalog_generations
         BEGIN SELECT RAISE(ABORT, 'interrupted'); END;",
    );
    let failed = Capture.observe(fixture.cmd(&args).arg("--json"));
    assert!(!failed.status.success());
    sql(&fixture.root(), "DROP TRIGGER interrupt_publication;");
    let resumed = read(&fixture, &args);
    assert_eq!(resumed["resumed"], true, "{resumed}");
    let audit: Vec<_> = support::audit_lines(&fixture.root())
        .into_iter()
        .filter(|line| line["command"] == "context rebuild")
        .collect();
    assert_eq!(audit.len(), 2, "{audit:?}");
    assert_eq!(audit[0]["status"], "failure");
    assert_eq!(audit[1]["status"], "success");
}

#[test]
fn discovery_cites_the_selected_anchor_when_routes_hit_distant_offsets() {
    let fixture = Fixture::seeded();
    let text = format!("🦀 ORB-99 {} ORB-7", "filler ".repeat(1250));
    put(&fixture, &[&text]);
    read(&fixture, REBUILD);

    let found = read(&fixture, &["context", "ORB-7"]);
    let dossier = &found["dossiers"][0];
    let start: usize = serde_json::from_value(dossier["passage"]["start"].clone()).unwrap();
    let end: usize = serde_json::from_value(dossier["passage"]["end"].clone()).unwrap();
    assert_eq!(dossier["text"], &text[start..end]);
    assert!(text[start..end].contains("ORB-7"), "{found}");
    assert_eq!(dossier["routes"]["name"], 1);
    assert_eq!(dossier["routes"]["anchor"], 1);
    let id = dossier["subject_id"].as_str().unwrap();
    let expanded = read(&fixture, &["context", "--expand", id]);
    assert_eq!(
        expanded["dossiers"][0]["directory"]["subject"]["value"],
        "ORB-7"
    );
    assert!(
        expanded["dossiers"][0]["text"]
            .as_str()
            .unwrap()
            .contains("ORB-7")
    );
}

#[test]
fn discovery_keeps_lexical_hit_excerpt_when_only_an_unrelated_anchor_exists() {
    let fixture = Fixture::seeded();
    let text = format!("ORB-99 {} marigold", "filler ".repeat(1250));
    put(&fixture, &[&text]);
    read(&fixture, REBUILD);

    let found = read(&fixture, &["context", "marigold"]);
    let dossier = &found["dossiers"][0];
    let start: usize = serde_json::from_value(dossier["passage"]["start"].clone()).unwrap();
    let end: usize = serde_json::from_value(dossier["passage"]["end"].clone()).unwrap();
    assert_eq!(dossier["text"], &text[start..end]);
    assert!(text[start..end].contains("marigold"), "{found}");
    assert_eq!(dossier["routes"]["exact"], 1);
    assert_eq!(dossier["routes"]["stemmed"], 1);
}

#[test]
fn exact_spans_and_tentative_names_survive_manifest_removal() {
    let fixture = Fixture::seeded();
    put(
        &fixture,
        &[
            "Lantern represents the Northside network.",
            "Northside network chose the council.",
            "🦀 ORB-007 ORB-7",
            "ORB-77",
            "ORB-7",
        ],
    );
    let path = manifest(
        &fixture,
        json!([{"scope":PROJECT,"id":"network","names":["Northside network"],
        "facts":[
            {"slot":"disputes","value":"council","as_of":"2025-01-01"}
        ]}]),
    );
    let mut args = REBUILD.to_vec();
    args.extend(["--manifest", &path]);
    read(&fixture, &args);
    let listed = read(&fixture, &["message", "list", "--anchor", "task:ORB-7"]);
    assert_eq!(listed["total"], 2, "{listed}");
    assert_eq!(listed["messages"][0]["passages"][0]["passage"]["start"], 5);
    assert_eq!(listed["messages"][0]["passages"][1]["passage"]["end"], 18);
    let declared = || {
        read(
            &fixture,
            &["message", "list", "--anchor", "declared:network"],
        )
    };
    assert_eq!(declared()["total"], 2);
    let discover = || read(&fixture, &["context", "Lantern"]);
    let anchored = discover();
    assert_eq!(
        anchored["dossiers"][0]["directory"]["lines"][0]["value"], "council",
        "{anchored}"
    );
    read(&fixture, REBUILD);
    assert_eq!(declared()["total"], 0);
    let tentative = discover();
    assert_eq!(
        tentative["dossiers"][0]["tentative"],
        "possibly the same Northside network"
    );
    assert!(tentative["dossiers"][0].get("directory").is_none());
    assert!(!tentative.to_string().contains("council"));
    let generic = Fixture::seeded();
    put(
        &generic,
        &[
            "Lantern represents the workshops.",
            "The workshops chose the council.",
        ],
    );
    read(&generic, REBUILD);
    assert!(
        read(&generic, &["context", "Lantern"])["dossiers"][0]
            .get("tentative")
            .is_none()
    );
}

#[test]
fn hub_pages_follow_dates_and_reject_replaced_generations() {
    let fixture = Fixture::seeded();
    put(&fixture, &["Northside network", "Ask the council later."]);
    let mut facts: Vec<_> = (0..30)
        .map(|num| {
            let date = if num == 29 {
                "2025-12-01"
            } else {
                "2025-02-01"
            };
            json!({"slot":format!("role-{num:02}"),"value":"steward","as_of":date})
        })
        .collect();
    facts.push(json!({"slot":"z-disputes","value":"council","as_of":"2025-01-01"}));
    let path = manifest(
        &fixture,
        json!([{"scope":PROJECT,"id":"network","names":["Northside network"],"facts":facts}]),
    );
    fixture.config(&format!("[catalog]\nmanifest = {path:?}\n"));
    read(&fixture, REBUILD);
    let found = read(
        &fixture,
        &["context", "Northside network", "--project", PROJECT],
    );
    let item = &found["dossiers"][0];
    let id = item["subject_id"].as_str().unwrap();
    let page = &item["directory"];
    assert_eq!(page["shown"], 12, "{found}");
    assert_eq!(page["total"], 31);
    assert_eq!(page["lines"][0]["slot"], "role-29");
    let cursor = page["next_cursor"].as_str().unwrap();
    let next = |token: &str| {
        read(
            &fixture,
            &[
                "context",
                "--project",
                PROJECT,
                "--expand",
                id,
                "--cursor",
                token,
            ],
        )
    };
    let second = next(cursor);
    let last = next(
        second["dossiers"][0]["directory"]["next_cursor"]
            .as_str()
            .unwrap(),
    );
    let target = &last["dossiers"][0]["directory"]["lines"][6];
    assert_eq!(target["value"], "council");
    assert_eq!(target["later_mentions"]["count"], 2);
    assert!(target["cite"].as_str().unwrap().starts_with(&path));
    let exact = read(
        &fixture,
        &["context", "--expand", id, "--slot", "z-disputes"],
    );
    assert_eq!(exact["dossiers"][0]["directory"]["lines"][0], *target);
    read(&fixture, REBUILD);
    let stale = Capture.observe(&mut fixture.cmd(&[
        "context",
        "--project",
        PROJECT,
        "--expand",
        id,
        "--cursor",
        cursor,
        "--json",
    ]));
    assert!(!stale.status.success());
}

#[test]
fn oversized_declared_value_is_paged_within_the_evidence_budget() {
    let fixture = Fixture::seeded();
    put(&fixture, &["Northside network", "Ask the council later."]);
    let words: Vec<String> = (0..2_500).map(|num| format!("w{num}")).collect();
    let value = words.join(" ");
    let path = manifest(
        &fixture,
        json!([{"scope":PROJECT,"id":"network","names":["Northside network"],"facts":[
            {"slot":"charter","value":value,"as_of":"2025-02-01"},
            {"slot":"tools","value":"steward","as_of":"2025-01-01"}
        ]}]),
    );
    fixture.config(&format!("[catalog]\nmanifest = {path:?}\n"));
    read(&fixture, REBUILD);
    let found = read(
        &fixture,
        &["context", "Northside network", "--project", PROJECT],
    );
    let id = found["dossiers"][0]["subject_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut cursor: Option<String> = None;
    let mut rebuilt = Vec::new();
    let mut tools = 0;
    for _ in 0..8 {
        let mut args = vec!["context", "--project", PROJECT, "--expand", &id];
        if let Some(token) = &cursor {
            args.extend(["--cursor", token]);
        }
        let page = read(&fixture, &args);
        assert!(page["words"].as_u64().unwrap() <= 1200, "{page}");
        let directory = &page["dossiers"][0]["directory"];
        for line in directory["lines"].as_array().unwrap() {
            if line["slot"] == "charter" {
                let from = usize::try_from(line["value_from"].as_u64().unwrap_or(0)).unwrap();
                assert_eq!(from, rebuilt.len(), "{line}");
                rebuilt.extend(
                    line["value"]
                        .as_str()
                        .unwrap()
                        .split(' ')
                        .map(str::to_owned),
                );
                let more = line["value_truncated"].as_bool().unwrap_or(false);
                assert_eq!(
                    more,
                    directory["next_cursor"]
                        .as_str()
                        .is_some_and(|token| token.contains(':'))
                );
            } else if line["slot"] == "tools" {
                tools += 1;
            }
        }
        match directory["next_cursor"].as_str() {
            Some(next) => {
                assert_ne!(cursor.as_deref(), Some(next));
                assert_eq!(page["truncated"], true);
                cursor = Some(next.to_owned());
            }
            None => break,
        }
    }
    assert_eq!(rebuilt, words);
    assert_eq!(tools, 1);
    assert!(cursor.is_some());
    let forged = read_fail(&fixture, &id, "0:99999.00");
    assert!(forged.contains("directory cursor"), "{forged}");
}

fn read_fail(fixture: &Fixture, id: &str, cursor: &str) -> String {
    let out = Capture.observe(&mut fixture.cmd(&[
        "context",
        "--project",
        PROJECT,
        "--expand",
        id,
        "--cursor",
        cursor,
        "--json",
    ]));
    assert!(!out.status.success());
    support::text(&out.stderr)
}

#[test]
fn two_expansions_follow_only_visible_links_even_with_cycles_and_busy_namesakes() {
    let fixture = Fixture::seeded();
    put(&fixture, &["Lantern is the public site."]);
    let network = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b03";
    let other = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b04";
    for (session, project) in [(network, "network"), (other, "lighting")] {
        crate::subject::copy_session(&fixture, session);
        sql(
            &fixture.root(),
            &format!("UPDATE sessions SET project='{project}' WHERE provider_session='{session}'"),
        );
    }
    put_session(
        &fixture,
        network,
        &[
            "Northside network",
            "Workshop committee",
            "Ask the council.",
        ],
    );
    put_session(&fixture, other, &["Lantern Lantern Lantern"; 25]);
    let path = manifest(
        &fixture,
        json!([
            {"scope":PROJECT,"id":"site","names":["Lantern"],
                "facts":[
                    {"slot":"represents","value":"Northside network","as_of":"2025-04-01"}
                ]},
            {"scope":"network","id":"network","names":["Northside network"],
                "facts":[
                    {"slot":"governance","value":"Workshop committee","as_of":"2025-03-01"}
                ]},
            {"scope":"network","id":"committee","names":["Workshop committee"],
                "facts":[
                    {"slot":"disputes","value":"council","as_of":"2025-02-01"},
                    {"slot":"cycle","value":"Northside network","as_of":"2025-01-01"}
                ]}
        ]),
    );
    fixture.config(&format!("[catalog]\nmanifest = {path:?}\n"));
    read(&fixture, REBUILD);
    let discover = || {
        let result = Success
            .stdin(b"Design Lantern")
            .observe(&mut fixture.cmd(&["context", "--about", PROJECT, "--stdin", "--json"]));
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let found = discover();
    assert_eq!(found["layers"], json!(["record", "anchors"]));
    assert_eq!(found["dossiers"][0]["project"], PROJECT, "{found}");
    assert_eq!(found["dossiers"][0]["routes"]["anchor"], 1);
    assert_eq!(found["dossiers"][0]["routes"]["name"], 1);
    assert!(found["words"].as_u64().unwrap() <= 1200);
    assert!(!found.to_string().contains("committee"));
    let link = |page: &Value| {
        page["dossiers"][0]["directory"]["lines"][0]["subject_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let network_id = link(&found);
    let before = support::snapshot(&fixture.root());
    let first = read(&fixture, &["context", "--expand", &network_id]);
    assert!(!first.to_string().contains("council"));
    let second = read(&fixture, &["context", "--expand", &link(&first)]);
    let lines = &second["dossiers"][0]["directory"]["lines"];
    assert_eq!(lines[0]["value"], "council");
    assert_eq!(lines[1]["subject_id"], network_id);
    assert_eq!(support::snapshot(&fixture.root()), before);
    let site = read(
        &fixture,
        &[
            "context",
            "Lantern",
            "--about",
            PROJECT,
            "--project",
            PROJECT,
        ],
    );
    assert_eq!(site["dossiers"][0]["directory"]["total"], 0);
    sql(
        &fixture.root(),
        &format!("UPDATE sessions SET active=0 WHERE provider_session='{network}'"),
    );
    let hidden = discover();
    assert_eq!(hidden["dossiers"][0]["directory"]["total"], 0);
    assert!(!hidden.to_string().contains("Northside"));
    assert!(
        !Capture
            .observe(&mut fixture.cmd(&["context", "--expand", &network_id, "--json"]))
            .status
            .success()
    );
}

#[test]
fn a_message_id_alone_names_its_session_unless_several_hold_it() {
    const OTHER: &str = "8d3c0e25-9f60-4b4c-a2d7-300f9e8b7c13";
    let fixture = Fixture::seeded();
    put(&fixture, &["first", "only here"]);
    put_session(&fixture, OTHER, &["other first"]);

    let named = ["message", "show", "turn-1", "--session", SESSION];
    let alone = read(&fixture, &["message", "show", "turn-1"]);
    assert_eq!(alone["messages"][0]["text"], "only here");
    assert_eq!(alone, read(&fixture, &named));

    let old = Success.observe(&mut fixture.cmd(&["message", "show", SESSION, "turn-1", "--json"]));
    assert_eq!(serde_json::from_slice::<Value>(&old.stdout).unwrap(), alone);
    assert!(support::text(&old.stderr).contains("--session <session-id>"));
    let quiet = Success.observe(fixture.cmd(&named).arg("--json"));
    assert_eq!(support::text(&quiet.stderr), "");

    let refused = Capture.observe(&mut fixture.cmd(&["message", "show", "turn-0"]));
    assert_eq!(refused.status.code(), Some(2));
    let offered: Vec<_> = support::text(&refused.stderr)
        .lines()
        .filter_map(|line| line.trim().strip_prefix("scribe ").map(str::to_owned))
        .collect();
    assert_eq!(offered.len(), 2, "{offered:?}");
    let texts: Vec<_> = offered
        .iter()
        .map(|line| {
            let args: Vec<_> = line.split(' ').collect();
            read(&fixture, &args)["messages"][0]["text"].clone()
        })
        .collect();
    assert_eq!(texts, ["first", "other first"]);
    let code = |id: &str| {
        let out = Capture.observe(&mut fixture.cmd(&["message", "show", id, "--json"]));
        serde_json::from_slice::<Value>(&out.stderr).unwrap()["code"].clone()
    };
    assert_eq!(code("turn-0"), "id_ambiguous");
    assert_eq!(code("absent"), "usage_error");
    let twice = ["message", "show", SESSION, "turn-1", "--session", SESSION];
    let twice = Capture.observe(&mut fixture.cmd(&twice));
    assert_eq!(twice.status.code(), Some(2));
}

#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn a_terminal_listing_groups_turns_and_keeps_both_ends_of_a_long_one() {
    let fixture = Fixture::seeded();
    let attachments = "/tmp/attachment.png\n".repeat(20);
    let long = format!("Files:\n{attachments}what do you think of long-secret");
    put(
        &fixture,
        &["one two three four five six seven eight", &long],
    );
    let args = "message list --limit 2 --speaker user";
    let command = format!(r#""$SCRIBE_TEST_BIN" {args}"#);
    let mut script = std::process::Command::new("script");
    if cfg!(target_os = "macos") {
        script.args(["-q", "/dev/null", "/bin/sh", "-c", &command]);
    } else {
        script.args(["-q", "-e", "-c", &command, "/dev/null"]);
    }
    let out = Success.observe(
        script
            .env_clear()
            .env("HOME", fixture.home())
            .env("SCRIBE_ROOT", fixture.root())
            .env("SCRIBE_TEST_BIN", support::BIN)
            .env("COLUMNS", "34")
            .env("PATH", "/usr/bin:/bin")
            .env("SHELL", "/bin/sh")
            .stdin(std::process::Stdio::null()),
    );
    let shown = support::text(&out.stdout).replace('\r', "");
    let body = shown.split_once("  03:04").unwrap().1;
    assert_eq!(
        format!("  03:04{body}"),
        "  03:04  user  turn-0
      one two three four five six
      seven eight
  03:04  user  turn-1  (secrets masked)
      Files:
      /tmp/attachment.png
      /tmp/attachment.png
      [17 more lines: scribe message show turn-1]
      /tmp/attachment.png
      what do you think of
      [redacted:SECRET]

2 messages
"
    );
    assert!(shown.contains("2 Jan 2026"), "{shown}");
    assert_eq!(shown.matches(&SESSION[..8]).count(), 1, "{shown}");

    let first = fixture.cmd(&["message", "list", "--limit", "1", "--format", "table"]);
    let page = Success.observe(&mut { first });
    let page = support::text(&page.stdout);
    let last = page.lines().last().unwrap();
    let next = last
        .strip_prefix("page 1 of 2, 2 messages; next: scribe ")
        .unwrap_or_else(|| panic!("{page}"));
    let next: Vec<_> = next.split(' ').collect();
    assert_eq!(read(&fixture, &next)["messages"][0]["message"], "turn-1");
    // A pipe keeps the full record.
    let plain = Success.observe(&mut fixture.cmd(&["message", "list", "--limit", "1"]));
    assert!(
        support::text(&plain.stdout).starts_with(&format!("{SESSION} turn-0  user  2026-01-02 "))
    );
}

/// Run a command scribe printed as a person would paste it into a shell.
fn paste(fixture: &Fixture, command: &str) -> Value {
    let bin = std::path::Path::new(support::BIN).parent().unwrap();
    let out = Success.observe(
        std::process::Command::new("/bin/sh")
            .args(["-c", command])
            .env_clear()
            .env("HOME", fixture.home())
            .env("SCRIBE_ROOT", fixture.root())
            .env("SCRIBE_FORMAT", "json")
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display())),
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn open_command(fixture: &Fixture, words: &str, kind: &str) -> Option<String> {
    let args = [
        "search", words, "--kind", kind, "--limit", "1", "--format", "table",
    ];
    let out = Success.observe(&mut fixture.cmd(&args));
    let page = support::text(&out.stdout);
    assert!(page.contains("2026"), "{}", support::text(&out.stderr));
    page.lines()
        .find_map(|line| line.strip_prefix("Open one: ").map(str::to_owned))
}

#[test]
fn search_prints_a_command_that_opens_each_kind_of_hit() {
    let fixture = Fixture::seeded();
    put(&fixture, &["please squash the release"]);
    let opened = |kind| paste(&fixture, &open_command(&fixture, "squash", kind).unwrap());
    assert_eq!(opened("entry")["id"], "decisions-2");
    assert!(opened("session")["id"].is_string());
    let message = opened("message");
    assert_eq!(message["messages"][0]["text"], "please squash the release");

    sql(
        &fixture.root(),
        "INSERT INTO memory_history (item, kind, text, sources, removed_at)
         VALUES ('2026-01-02-zeppelin', 'now', 'Zeppelin ride', '[]', '2026-01-03T00:00:00Z');",
    );
    assert_eq!(open_command(&fixture, "zeppelin", "memory"), None);
}

#[test]
fn search_prints_no_command_for_a_turn_that_show_cannot_open() {
    const GROUPED: &str = "0d3c0e25-9f60-4b4c-a2d7-300f9e8b7c13";
    let fixture = Fixture::seeded();
    let sessions = read(&fixture, &["session", "list"]);
    let inactive = sessions["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|session| session["id"].as_str().unwrap())
        .find(|session| *session != SESSION)
        .unwrap();
    // Every session's first turn has the same id.
    put(&fixture, &["walrus seen"]);
    put_session(&fixture, GROUPED, &["ostrich seen", "heron seen"]);
    put_session(&fixture, inactive, &["badger seen"]);
    sql(
        &fixture.root(),
        &format!(
            "UPDATE messages SET group_only=1 WHERE session='{GROUPED}';
             INSERT INTO groups (id, title, kind, project, opened, opener, related)
             VALUES (1, 'Review', 'review', 'scribe', '2026-01-02T00:00:00Z', '{GROUPED}', '[]');
             INSERT INTO group_seats VALUES (1, 'lead', 'lead');
             INSERT INTO group_members (group_id, seat, session, author)
             VALUES (1, 'lead', '{GROUPED}', 'user');
             UPDATE sessions SET active=0 WHERE provider_session='{inactive}';"
        ),
    );
    let page = |words: &str| {
        let args = ["search", words, "--kind", "message", "--include-hidden"];
        let mut command = fixture.cmd(&[&args[..], &["--format", "table"]].concat());
        support::text(&Success.observe(&mut command).stdout)
    };
    for (word, id) in [
        ("ostrich", "turn-0"),
        ("heron", "turn-1"),
        ("badger", "turn-0"),
    ] {
        let page = page(word);
        assert!(page.contains(id) && !page.contains("Open one"), "{page}");
    }
    // A hit that opens is offered, wherever it ranks.
    let page = page("seen");
    let open = page.split_once("Open one: ").unwrap().1.trim_end();
    assert_eq!(paste(&fixture, open)["messages"][0]["text"], "walrus seen");
}

#[test]
fn printed_commands_open_the_exact_turn_from_a_shell() {
    for id in ["turn", "-notes", "it's a $(turn)"] {
        let fixture = Fixture::seeded();
        let sessions = read(&fixture, &["session", "list"]);
        let other = sessions["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|session| session["id"].as_str().unwrap())
            .find(|session| *session != SESSION)
            .unwrap();
        let long = "filler\n".repeat(20);
        for (session, word) in [(SESSION, "walrus"), (other, "ostrich")] {
            put_session(&fixture, session, &[&format!("{word}\n{long}")]);
        }
        sql(
            &fixture.root(),
            &format!("UPDATE messages SET message='{}'", id.replace('\'', "''")),
        );
        let text = |page: Value| page["messages"][0]["text"].as_str().unwrap().to_owned();
        for word in ["walrus", "ostrich"] {
            let open = open_command(&fixture, word, "message").unwrap();
            assert!(text(paste(&fixture, &open)).starts_with(word), "{open}");
        }

        let args = ["message", "list", "--session", other, "--format", "table"];
        let page = support::text(&Success.observe(&mut fixture.cmd(&args)).stdout);
        let note = page.split_once(" more lines: ").unwrap().1;
        let note = note.split_once("]\n").unwrap().0;
        assert!(text(paste(&fixture, note)).starts_with("ostrich"), "{note}");

        let args = ["message", "show", "--", id];
        let refused = Capture.observe(&mut fixture.cmd(&args));
        let refused = support::text(&refused.stderr);
        let offered: Vec<_> = refused.lines().skip(1).map(str::trim).collect();
        assert_eq!(offered.len(), 2, "{refused}");
        let mut texts: Vec<_> = offered
            .iter()
            .map(|command| text(paste(&fixture, command)))
            .collect();
        texts.sort_unstable();
        assert!(texts[0].starts_with("ostrich") && texts[1].starts_with("walrus"));
    }
}

#[test]
fn newest_orders_by_time_across_sessions_with_its_own_cursor() {
    const OTHER: &str = "0d3c0e25-9f60-4b4c-a2d7-300f9e8b7c13";
    let fixture = Fixture::seeded();
    put(&fixture, &["early", "late"]);
    put_session(&fixture, OTHER, &["middle"]);
    sql(
        &fixture.root(),
        "UPDATE messages SET at='2026-01-02T03:04:07Z' WHERE text='late';
         UPDATE messages SET at='2026-01-02T03:04:06Z' WHERE text='middle';",
    );
    let texts = |page: &Value| -> Vec<String> {
        let turns = page["messages"].as_array().unwrap();
        turns
            .iter()
            .map(|turn| turn["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let first = read(&fixture, &["message", "list", "--newest", "--limit", "2"]);
    assert_eq!(texts(&first), ["late", "middle"]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let args = [
        "message", "list", "--newest", "--limit", "2", "--cursor", cursor,
    ];
    assert_eq!(texts(&read(&fixture, &args)), ["early"]);
    let mixed = ["message", "list", "--limit", "2", "--cursor", cursor];
    let mixed = Capture.observe(fixture.cmd(&mixed).arg("--json"));
    assert!(support::text(&mixed.stderr).contains("message_cursor"));
    let usual = read(&fixture, &["message", "list"]);
    assert_eq!(texts(&usual), ["middle", "early", "late"]);
}

#[test]
fn show_marks_the_asked_turn_among_its_neighbours() {
    let fixture = Fixture::seeded();
    let long = "one line\n".repeat(9);
    put(&fixture, &["before", &long, "after"]);
    let args = ["message", "show", "turn-1", "--format", "table"];
    let around = [&args[..], &["--around", "1"]].concat();
    let page = support::text(&Success.observe(&mut fixture.cmd(&around)).stdout);
    let body = page.split_once('\n').unwrap().1;
    let words = "      one line\n".repeat(9);
    assert_eq!(
        body,
        format!(
            "  03:04  user  turn-0\n      before\n> 03:04  user  turn-1\n{words}  \
             03:04  user  turn-2\n      after\n"
        )
    );
    let alone = support::text(&Success.observe(&mut fixture.cmd(&args)).stdout);
    assert!(
        alone.ends_with(&format!("\n  03:04  user  turn-1\n{words}")),
        "{alone}"
    );
}

#[test]
fn pages_match_the_cursor_chain_and_refuse_a_page_past_the_end() {
    let fixture = Fixture::seeded();
    put(&fixture, &["one", "two", "three", "four", "five"]);
    for order in [&[][..], &["--newest"]] {
        let base = [
            &["message", "list", "--speaker", "user", "--limit", "2"],
            order,
        ]
        .concat();
        let mut chained = read(&fixture, &base);
        for page in ["1", "2", "3"] {
            let args = [&base[..], &["--page", page]].concat();
            assert_eq!(read(&fixture, &args), chained, "page {page} {order:?}");
            if let Some(cursor) = chained["next_cursor"].as_str().map(str::to_owned) {
                chained = read(&fixture, &[&base[..], &["--cursor", &cursor]].concat());
            }
        }
    }

    let run = |args: &[&str]| {
        let args = [&["message", "list", "--limit", "2"], args].concat();
        let out = Capture.observe(&mut fixture.cmd(&args));
        (out.status.code(), support::text(&out.stderr))
    };
    let (code, past) = run(&["--page", "4"]);
    assert_eq!(code, Some(2));
    assert!(past.contains("the listing has 3 at --limit 2"), "{past}");
    assert_eq!(run(&["--page", "0"]).0, Some(2));
    assert_eq!(run(&["--page", "2", "--cursor", "2.x"]).0, Some(2));

    let args = [
        "message", "list", "--limit", "2", "--page", "3", "--format", "table",
    ];
    let last = support::text(&Success.observe(&mut fixture.cmd(&args)).stdout);
    assert!(last.ends_with("\npage 3 of 3, 5 messages\n"), "{last}");

    // A cursor from a smaller limit starts inside the only page there is.
    let first = read(&fixture, &["message", "list", "--limit", "2"]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let args = ["message", "list", "--cursor", cursor, "--format", "table"];
    let rest = Success.observe(&mut fixture.cmd(&args));
    let shown = support::text(&rest.stdout);
    assert!(shown.ends_with("\nmessages 3 to 5 of 5\n"), "{shown}");
    assert!(support::text(&rest.stderr).contains("'--cursor' is deprecated"));
}
