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

fn read(fixture: &Fixture, args: &[&str]) -> Value {
    Json.observe(fixture.cmd(args).arg("--json"))
}

fn put(fixture: &Fixture, lines: &[&str]) {
    let messages: Vec<_> = lines
        .iter()
        .enumerate()
        .map(|(index, line)| NewMessage {
            session: SESSION.parse().unwrap(),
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
    let around = read(
        &fixture,
        &["message", "show", SESSION, "turn-1", "--around", "1"],
    );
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
    let around = read(
        &fixture,
        &["message", "show", SESSION, "turn-0", "--around", "1"],
    );
    assert_eq!(around["messages"][1]["message"], "turn-2");
    let stale =
        Capture.observe(&mut fixture.cmd(&["message", "list", "--cursor", cursor, "--json"]));
    assert!(!stale.status.success());
    assert!(support::text(&stale.stderr).contains("message_cursor"));
    assert_eq!(read(&fixture, &["context", "inventory"])["total"], 2);
}
