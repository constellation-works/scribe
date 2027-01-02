//! Evidence gate for record inspection.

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

/// One release after their removal, an older caller learns what replaces them.
#[test]
fn the_removed_command_and_filters_name_search() {
    let fixture = Fixture::new();
    for args in [
        &["context", "reserve", "--project", "p"][..],
        &["context", "rebuild", "--layer", "anchors"],
        &["context", "--stdin"],
        &["context"],
    ] {
        let out = Capture.observe(&mut fixture.cmd(args));
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let error = support::text(&out.stderr);
        assert!(error.contains("use 'scribe search <words>'"), "{error}");
    }
    for (flag, warning) in [
        ("--anchor", "anchor layer unavailable"),
        ("--subject", "subject layer unavailable"),
    ] {
        let out = Success.observe(&mut fixture.cmd(&["message", "list", flag, "value", "--json"]));
        let page: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(page["total"], 0);
        assert_eq!(page["warnings"], json!([warning]));
        let notice = support::text(&out.stderr);
        assert!(
            notice.contains(&format!("'{flag}' was removed in 0.9.0")),
            "{notice}"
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

    let old = Capture.observe(&mut fixture.cmd(&["message", "show", SESSION, "turn-1", "--json"]));
    assert_eq!(old.status.code(), Some(2));
    assert_eq!(support::text(&old.stdout), "");
    let old: Value = serde_json::from_slice(&old.stderr).unwrap();
    assert_eq!(old["code"], "usage_error");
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

    // A retained offset timestamp whose UTC instant overflows year 9999 renders
    // a `-` day label in table search without panicking, while plain and JSON
    // preserve the retained instant.
    let edge = "9999-12-31T23:00:00-01:00";
    sql(
        &fixture.root(),
        &format!("UPDATE messages SET at='{edge}' WHERE message='turn-0'"),
    );
    let table_search = Success.observe(&mut fixture.cmd(&[
        "search", "squash", "--kind", "message", "--limit", "1", "--format", "table",
    ]));
    let table_search = support::text(&table_search.stdout);
    assert!(
        table_search.contains("turn-0") && table_search.contains("  -  "),
        "{table_search}"
    );
    let json_search = read(
        &fixture,
        &["search", "squash", "--kind", "message", "--limit", "1"],
    );
    assert_eq!(json_search["hits"][0]["updated"], edge);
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

/// STD-05 R28: the output sink writes these characters as visible escapes, so
/// a printed command rebuilds a value holding one, or is left out.
#[test]
#[cfg(unix)]
fn printed_commands_never_hold_a_value_the_output_sink_rewrites() {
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
    for session in [SESSION, other] {
        put_session(
            &fixture,
            session,
            &[&format!("walrus\n{long}"), &format!("heron\n{long}")],
        );
    }
    let project = "right\u{200f}left\u{202e}";
    sql(
        &fixture.root(),
        &format!("UPDATE sessions SET project='{project}' WHERE provider_session='{SESSION}'"),
    );

    let args = [
        "message",
        "list",
        "--project",
        project,
        "--limit",
        "1",
        "--format",
        "table",
    ];
    let page = support::text(&Success.observe(&mut fixture.cmd(&args)).stdout);
    let next = page.lines().last().unwrap();
    let next = next
        .strip_prefix("page 1 of 2, 2 messages; next: ")
        .unwrap_or_else(|| panic!("{page}"));
    assert!(
        !next.contains(['\u{200f}', '\u{202e}']) && !next.contains(r"\u{"),
        "{next}"
    );
    let second = paste(&fixture, next);
    assert_eq!(second["total"], 2, "{next}");
    assert_eq!(second["messages"][0]["message"], "turn-1", "{next}");

    // An id no terminal line can hold gets no `message show` command.
    sql(
        &fixture.root(),
        "UPDATE messages SET message='turn\u{2028}' WHERE message='turn-0'",
    );
    let args = ["message", "list", "--session", other, "--format", "table"];
    let page = support::text(&Success.observe(&mut fixture.cmd(&args)).stdout);
    assert!(
        page.contains(" more lines]") && !page.contains("message show 'turn"),
        "{page}"
    );
    assert_eq!(open_command(&fixture, "walrus", "message"), None);
    let refused = Capture.observe(&mut fixture.cmd(&["message", "show", "turn\u{2028}"]));
    let refused = support::text(&refused.stderr);
    assert!(
        refused.contains("--session ") && !refused.contains("message show"),
        "{refused}"
    );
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

    // Mixed limit: cursor at offset 1 with limit 1, read with limit 2 gives
    // [1, 3) of 5. Do not suggest --page 2 (which starts at offset 2 and
    // repeats turn-2).
    let one = read(&fixture, &["message", "list", "--limit", "1"]);
    let unaligned = one["next_cursor"].as_str().unwrap();
    let args = [
        "message", "list", "--limit", "2", "--cursor", unaligned, "--format", "table",
    ];
    let mixed = Success.observe(&mut fixture.cmd(&args));
    let shown = support::text(&mixed.stdout);
    assert!(shown.ends_with("\nmessages 2 to 3 of 5\n"), "{shown}");
    assert!(!shown.contains("next:"), "{shown}");

    // Retained offset timestamp whose UTC instant overflows year 9999 renders
    // cleanly in table mode without panicking, while plain and JSON keep the
    // retained RFC 3339 offset.
    let edge = "9999-12-31T23:00:00-01:00";
    sql(
        &fixture.root(),
        &format!("UPDATE messages SET at='{edge}' WHERE message='turn-0'"),
    );
    let table_msg =
        Success.observe(&mut fixture.cmd(&["message", "show", "turn-0", "--format", "table"]));
    let table_msg = support::text(&table_msg.stdout);
    assert!(
        table_msg.contains("turn-0") && table_msg.contains(" -  user  turn-0"),
        "{table_msg}"
    );
    let json_msg = read(&fixture, &["message", "show", "turn-0"]);
    assert_eq!(json_msg["messages"][0]["at"], edge);
}
