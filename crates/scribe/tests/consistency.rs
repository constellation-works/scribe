//! End-to-end tests of S6 through the built binary
//! (docs/design/0-scribe/2_design.md §3, §7, §10 S6): `scribe consistency scan`
//! with a fake `claude` opening one `supersedes` proposal for a pair the
//! model labels and one `stale` proposal per entry due for review, never
//! proposing a settled pair again and re-applying an interrupted approval;
//! `#scribe approve|reject|retire|forget` settling them from a typed
//! prompt; the `SessionStart` hook reporting the open count; and the two
//! routine tools of `scribe plugin call`.
//!
//! Every run is the built binary with a temp `HOME` and data root; nothing
//! touches the real home.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/consistency.rs"]
mod subject;
mod support;

use serde_json::{Value, json};
use std::path::Path;

use crate::support::command::Input::Cli;
use crate::support::command::Text;
use subject::*;
use support::{Fixture, make_private, text};

#[test]
fn scan_report_keeps_the_retired_counters_as_neutral_values() {
    let report = Setup::new().scan();
    for key in RETIRED_COUNTERS {
        assert!(report.get(key).is_some(), "{key} missing: {report}");
    }
    for key in RETIRED_COUNTERS
        .into_iter()
        .filter(|key| key.ends_with("batches"))
    {
        assert_eq!(report[key], json!([]), "{key}: {report}");
    }
    for key in RETIRED_COUNTERS
        .into_iter()
        .filter(|key| !key.ends_with("batches"))
    {
        assert_eq!(report[key], 0, "{key}: {report}");
    }
}

#[test]
fn the_routine_schema_names_every_retired_counter_the_report_keeps() {
    let schema: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../plugin/.orbit-plugin/schemas/routine.output.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let branch = schema["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|body| body["title"] == "consistency scan")
        .expect("a consistency scan branch");
    let report = Setup::new().scan();
    for key in RETIRED_COUNTERS {
        assert!(
            branch["required"].as_array().unwrap().contains(&json!(key)),
            "{key} is not required by the routine schema"
        );
        assert!(
            branch["properties"].get(key).is_some(),
            "{key} has no property in the routine schema"
        );
        assert!(report.get(key).is_some(), "{key} missing: {report}");
    }
}

#[test]
fn a_scan_proposes_a_stale_entry_once() {
    let setup = Setup::new();
    let report = setup.scan();
    assert_eq!(ids(&report["opened"]), ["p-1"], "{report}");
    assert_eq!(report["stale_entries"], 1);
    assert_eq!(setup.calls(), 0, "the scan calls no model");

    let p1 = setup.proposal("p-1");
    assert_eq!(
        (&p1["kind"], &p1["older"], &p1["newer"]),
        (&json!("stale"), &json!("rituals-1"), &json!(null))
    );
    assert_eq!(p1["state"], "open");

    // The scan changes no entry.
    assert_eq!(setup.entry_json("preferences-1")["status"], "active");
    assert_eq!(setup.entry_json("rituals-1")["status"], "active");

    // One audit line per proposal opened.
    let audit = setup.audit();
    let targets: Vec<&str> = audit
        .iter()
        .map(|line| line["target"].as_str().unwrap())
        .collect();
    assert_eq!(targets, ["p-1"]);
    assert!(
        audit
            .iter()
            .all(|line| line["command"] == "consistency scan" && line["status"] == "success")
    );

    // Again: nothing to offer, no audit line.
    let out = setup.run(&["consistency", "scan"], b"");
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty(), "{}", text(&out.stdout));
    assert!(
        text(&out.stderr).contains("nothing to propose"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(setup.calls(), 0);
    assert_eq!(setup.audit().len(), 1);
}

#[test]
fn a_numeric_prefixed_table_selector_forgets_its_session_from_a_typed_prompt() {
    let setup = Setup::new();
    setup.session(&SessionFile {
        id: "s-100000-tail",
        days_ago: 2,
        updated_ago: 2,
        title: "numeric provider id",
        topics: "numeric-prefix",
        keep_active: false,
        segment: "A numeric-prefixed provider session.",
    });

    let listed = setup.run(&["session", "list", "--format", "table"], b"");
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    let table = text(&listed.stdout);
    assert!(table.contains("s-100000-"), "{table}");

    let reply = setup.type_prompt("#scribe forget s-100000-");
    assert!(reply.contains("forgot s-1 (s-100000-tail)"), "{reply}");
}

#[test]
fn dotted_table_selector_keeps_the_shorter_session_and_its_sources() {
    let setup = Setup::new();
    for (id, title) in [("s-1234x", "shorter"), ("s-1234x.tail", "longer")] {
        setup.session(&SessionFile {
            id,
            days_ago: 2,
            updated_ago: 2,
            title,
            topics: "dots",
            keep_active: false,
            segment: "source segment",
        });
    }
    support::sql(
        &setup.fx.root(),
        "INSERT INTO messages (session, message, role, at, text, sha256) VALUES ('s-1234x', 'm1', 'user', '2026-01-01T00:00:00Z', 'shorter source', printf('%064d', 0)), ('s-1234x.tail', 'm1', 'user', '2026-01-01T00:00:00Z', 'longer source', printf('%064d', 0))",
    );
    let listed = setup.run(&["session", "list", "--format", "table"], b"");
    assert!(listed.status.success(), "{}", text(&listed.stderr));
    let table = text(&listed.stdout);
    let selector = table
        .lines()
        .find(|line| line.contains("longer"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    assert_eq!(selector, "s-1234x.");
    let reply = setup.type_prompt(&format!("#scribe forget {selector}"));
    assert!(reply.contains("s-1234x.tail"), "{reply}");
    assert_eq!(setup.session_json("s-1234x")["title"], "shorter");
    let db = rusqlite::Connection::open(setup.fx.root().join("scribe.db")).unwrap();
    let sources: Vec<(String, String)> = db
        .prepare("SELECT session, text FROM messages ORDER BY session")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        sources,
        [("s-1234x".to_owned(), "shorter source".to_owned())]
    );
}

#[test]
fn dotted_session_selectors_refuse_ambiguity_and_allow_sentence_stops() {
    let setup = Setup::new();
    for id in [
        "s-1234x",
        "s-1234x.one",
        "s-1234x.two",
        "s-5678x.",
        "s-9999x",
    ] {
        setup.session(&SessionFile {
            id,
            days_ago: 2,
            updated_ago: 2,
            title: id,
            topics: "dots",
            keep_active: false,
            segment: "source segment",
        });
    }
    let reply = setup.type_prompt("#scribe forget s-1234x.");
    assert!(reply.contains("ambiguous"), "{reply}");
    for id in ["s-1234x", "s-1234x.one", "s-1234x.two"] {
        assert_eq!(setup.session_json(id)["title"], id);
    }
    assert!(
        setup
            .type_prompt("#scribe forget s-5678x.")
            .contains("s-5678x.")
    );
    assert!(
        setup
            .type_prompt("#scribe forget s-9999x.")
            .contains("s-9999x")
    );
}

#[test]
fn dotted_session_selector_wins_over_punctuated_entry_shape() {
    let setup = Setup::new();
    setup.entry(
        "s-100-1",
        "2026-01-02T03:04:05Z",
        "keep this entry",
        "active",
        None,
    );
    setup.entry(
        "s-200-1",
        "2026-01-02T03:04:05Z",
        "forget this entry",
        "active",
        None,
    );
    setup.session(&SessionFile {
        id: "s-100-1.tail",
        days_ago: 2,
        updated_ago: 2,
        title: "dotted entry shape",
        topics: "dots",
        keep_active: false,
        segment: "source segment",
    });
    let reply = setup.type_prompt("#scribe forget s-100-1.");
    assert!(reply.contains("s-100-1.tail"), "{reply}");
    assert_eq!(setup.entry_json("s-100-1")["content"], "keep this entry");
    let reply = setup.type_prompt("#scribe forget s-200-1.");
    assert!(reply.contains("forgot"), "{reply}");
    assert_eq!(setup.entry_json("s-200-1")["content"], "");
}

#[test]
fn settling_from_a_prompt_approves_rejects_retires_and_forgets() {
    let setup = Setup::new();
    // A supersession opened before the scan stopped judging pairs.
    setup.write_proposals(&json!([{
        "id": "p-1", "kind": "supersedes", "older": "preferences-1", "newer": "preferences-2",
        "reason": "The newer decision replaces squash merges with rebase merges.",
        "quotes": [{"entry": "preferences-1", "text": "squash-merge agent PRs"},
                   {"entry": "preferences-2", "text": "rebase-merge agent PRs"}],
        "state": "open", "opened_at": "2026-10-12T06:00:00Z",
        "settled_at": null, "settled_by": null
    }]));
    setup.scan();
    assert_eq!(
        setup.session_start(),
        "{\"systemMessage\":\"scribe: 2 proposals to review — scribe proposal list\"}\n"
    );

    let echo = setup.type_prompt("Settling.\n#scribe approve p-1\n#scribe reject p-2");
    assert!(
        echo.contains("approved p-1 — preferences-1 is superseded by preferences-2"),
        "{echo}"
    );
    assert!(echo.contains("rejected p-2"), "{echo}");
    let older = setup.entry_json("preferences-1");
    assert_eq!(older["status"], "superseded");
    assert_eq!(older["superseded_by"], "preferences-2");
    let p1 = setup.proposal("p-1");
    assert_eq!(p1["state"], "approved");
    assert_eq!(p1["settled_by"]["session"], SESSION);
    assert_eq!(p1["settled_by"]["line"], 2);
    assert_eq!(setup.proposal("p-2")["state"], "rejected");
    assert_eq!(
        setup.entry_json("rituals-1")["status"],
        "active",
        "reject changes no entry"
    );
    assert_eq!(setup.session_start(), "", "nothing open: no message");

    // A settled pair or stale entry is never proposed again.
    let calls = setup.calls();
    assert_eq!(setup.scan()["opened"], json!([]));
    assert_eq!(setup.calls(), calls);

    // Replayed: nothing changes and nothing is audited.
    let lines = setup.audit().len();
    let echo = setup.type_prompt("#scribe approve p-1");
    assert!(
        echo.contains("already approved — nothing changed"),
        "{echo}"
    );
    assert_eq!(setup.audit().len(), lines);

    // Approving a rejected proposal is refused, with its code audited.
    let echo = setup.type_prompt("#scribe approve p-2");
    assert!(echo.contains("refused"), "{echo}");
    let last = setup.audit().pop().unwrap();
    assert_eq!(last["error_code"], "proposal_settled");

    let echo = setup.type_prompt("#scribe retire preferences-2");
    assert!(echo.contains("retired preferences-2"), "{echo}");
    let retired = setup.entry_json("preferences-2");
    assert_eq!(retired["status"], "retired");
    assert_eq!(retired["content"], NEWER, "retire keeps the text");

    let echo = setup.type_prompt("#scribe forget rituals-1");
    assert!(echo.contains("forgot rituals-1"), "{echo}");
    let forgotten = setup.entry_json("rituals-1");
    assert_eq!(forgotten["status"], "forgotten");
    assert_eq!(
        (&forgotten["said"], &forgotten["content"]),
        (&json!(""), &json!(""))
    );
    let p2 = setup.proposal("p-2");
    assert_eq!(p2["reason"], "");
    assert_eq!(p2["quotes"][0]["text"], "");
    let store = support::exported(&setup.fx.root(), "proposals.json").unwrap()
        + &support::exported(&setup.fx.root(), "entries/rituals/rituals-1.md").unwrap();
    assert!(
        !store.contains(RITUAL),
        "the forgotten words left the store"
    );

    let echo = setup.type_prompt("#scribe retire rituals-1");
    assert!(echo.contains("refused"), "{echo}");
    assert_eq!(
        setup.audit().pop().unwrap()["error_code"],
        "entry_not_active"
    );
    let echo = setup.type_prompt("#scribe approve preferences-1");
    assert!(echo.contains("takes a proposal id"), "{echo}");
}

#[test]
fn a_scan_reapplies_an_approval_whose_entry_is_still_active() {
    let setup = Setup::new();
    setup.write_proposals(&json!([{
        "id": "p-1", "kind": "supersedes", "older": "preferences-1", "newer": "preferences-2",
        "reason": "replaced", "quotes": [], "state": "approved",
        "opened_at": "2026-10-12T06:00:00Z", "settled_at": "2026-10-13T08:00:00Z",
        "settled_by": {"session": SESSION, "message": null, "at": "2026-10-13T08:00:00Z",
                       "prompt_sha256": "0".repeat(64), "line": 1, "cwd": "/work"}
    }]));
    let report = setup.scan();
    assert_eq!(
        report["reapplied"],
        json!([{"proposal": "p-1", "entry": "preferences-1", "status": "superseded"}])
    );
    assert_eq!(
        ids(&report["opened"]),
        ["p-2"],
        "the pair is settled; the ritual is stale"
    );
    let older = setup.entry_json("preferences-1");
    assert_eq!(older["status"], "superseded");
    assert_eq!(older["superseded_by"], "preferences-2");
    assert_eq!(setup.calls(), 0, "the only pair is settled: no model call");
    let targets: Vec<String> = setup
        .audit()
        .iter()
        .map(|line| line["target"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(targets, ["preferences-1", "p-2"]);
    assert!(
        setup.scan()["reapplied"].as_array().unwrap().is_empty(),
        "once"
    );
}

#[test]
fn the_routine_tools_run_the_commands_against_the_configured_store() {
    let setup = Setup::new();
    let root = setup.fx.root();
    let transcripts = setup.fx.home().join(".claude/projects");
    let config = json!({"root": root, "transcripts": transcripts, "task_workspaces": []});

    let reply = plugin(&setup, "scribe.consistency-scan", &config);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(ids(&reply["output"]["opened"]), ["p-1"]);
    assert_eq!(setup.proposal("p-1")["state"], "open");
    let audit = setup.audit();
    assert_eq!(audit.len(), 1);
    assert!(
        audit
            .iter()
            .all(|line| line["command"] == "consistency scan")
    );

    let reply = plugin(&setup, "scribe.session-pass-prepare", &config);
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["output"]["done"], true);
    assert_eq!(reply["output"]["settled"], json!([]));
    assert_eq!(setup.audit().len(), 1, "nothing due: no audit line");

    // Unset settings, including the manifest's defaults, are refused.
    for (tool, config) in [
        (
            "scribe.session-pass-prepare",
            json!({"root": root, "transcripts": ""}),
        ),
        (
            "scribe.session-pass-prepare",
            json!({"root": "/var/tmp", "transcripts": transcripts}),
        ),
        ("scribe.consistency-scan", json!({"root": "/var/tmp"})),
        ("scribe.consistency-scan", json!({"root": "relative/path"})),
    ] {
        let reply = plugin(&setup, tool, &config);
        assert_eq!(
            reply["error"]["code"], "not_configured",
            "{tool} {config}: {reply}"
        );
    }
}

// S10: the scan deactivates sessions by age.

#[test]
fn a_scan_deactivates_old_sessions_but_never_a_pinned_one() {
    let setup = Setup::new();
    for file in &session_files() {
        setup.session(file);
    }

    let report = setup.scan();

    let deactivated = report["deactivated"].as_array().unwrap();
    assert_eq!(deactivated.len(), 1, "{report}");
    assert_eq!(deactivated[0]["session"], "s-quiet");
    assert_eq!(deactivated[0]["route"], "age");
    assert_eq!(deactivated[0]["cite"], Value::Null);
    assert!(
        deactivated[0]["reason"]
            .as_str()
            .unwrap()
            .ends_with("(limit 120 days)"),
        "{report}"
    );

    let quiet = setup.session_json("s-quiet");
    assert_eq!(quiet["active"], false);
    assert_eq!(quiet["active_change"]["route"], "age");
    assert_eq!(quiet["active_change"]["by"]["kind"], "scribe");
    assert_eq!(quiet["active_change"]["by"]["name"], "consistency");
    for id in ["s-pinned", "s-a-digest", "s-b-digest", "s-later"] {
        let record = setup.session_json(id);
        assert_eq!(record["active"], true, "{id}");
        assert_eq!(record["active_change"], Value::Null, "{id}");
    }

    let targets: Vec<String> = setup
        .audit()
        .iter()
        .filter_map(|line| line["target"].as_str())
        .filter(|target| target.starts_with("session:"))
        .map(str::to_owned)
        .collect();
    assert_eq!(targets, ["session:s-quiet"]);

    // The next scan never deactivates a session already inactive.
    let out = setup.run(&["consistency", "scan", "--format", "auto"], b"");
    assert_eq!(out.status.code(), Some(0));
    assert!(
        !text(&out.stdout)
            .lines()
            .any(|line| line.starts_with("deactivated")),
        "{}",
        text(&out.stdout)
    );
}

#[test]
fn deactivated_rows_print_in_plain_output() {
    let setup = Setup::new();
    setup.session(&session_files()[0]);
    let out = setup.run(&["consistency", "scan", "--format", "auto"], b"");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let rows = text(&out.stdout);
    assert!(
        rows.lines()
            .any(|line| line == "deactivated\ts-1\tage\t-\t-"),
        "{rows}"
    );
}

#[test]
fn a_shorter_configured_limit_deactivates_sooner() {
    let setup = Setup::new();
    let [_, _, digest, ..] = session_files();
    let file = SessionFile {
        days_ago: 40,
        updated_ago: 40,
        ..digest
    };
    setup.session(&file);
    std::fs::write(
        setup.fx.root().join("config.toml"),
        "[sessions]\ninactive_after_days = 30\n",
    )
    .unwrap();
    make_private(&setup.fx.root().join("config.toml"));
    let report = setup.scan();
    assert_eq!(report["deactivated"][0]["session"], "s-a-digest");
    assert_eq!(report["deactivated"][0]["route"], "age");

    std::fs::write(
        setup.fx.root().join("config.toml"),
        "[sessions]\ninactive_after_days = 0\n",
    )
    .unwrap();
    let out = setup.run(&["consistency", "scan", "--json"], b"");
    assert_eq!(out.status.code(), Some(1));
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["code"], "config_invalid");
}

include!("consistency/claim_reconciliation.rs");
