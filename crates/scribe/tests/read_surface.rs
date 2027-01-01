//! End-to-end tests of S11's read surface through the built binary
//! (docs/design/0-scribe/2_design.md §1.1, §6.8, §10 S11): `scribe search`
//! ranks without a model or an Orbit call and hides hidden records unless
//! asked; `entry list`, `session list` and `proposal list` take the new
//! filters, and a bad date is a usage error; every command taking an id
//! takes a unique prefix, an exact id wins, and an ambiguous prefix exits 2
//! with `id_ambiguous` and the candidates.
//!
//! Every run is the built binary with a temp `HOME` and data root, and an
//! empty `PATH`, so a model or Orbit call could not even start.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "read_surface/brief_handoffs.rs"]
mod brief_handoffs;
#[path = "read_surface/catalog.rs"]
mod catalog;
#[path = "support/read_surface.rs"]
mod subject;
mod support;

use serde_json::Value;

use crate::support::command::Exit::{Capture, Success};
use crate::support::command::Input::Cli;
use subject::*;
use support::command::with_env;
use support::{Fixture, snapshot, text};

#[test]
fn public_lists_order_by_timestamp_before_limits_and_keep_cursor_batches() {
    let fx = Fixture::seeded();
    fx.check(Cli(&["entry", "list", "--json"]), Success);
    support::sql(
        &fx.root(),
        "UPDATE entries SET created = CASE id
             WHEN 'decisions-1' THEN '2026-12-03T00:00:00Z'
             WHEN 'decisions-2' THEN '2026-12-01T00:00:00Z'
             WHEN 'preferences-1' THEN '2026-12-03T00:00:00Z'
             ELSE '2026-12-02T00:00:00Z' END;
         UPDATE claims SET opened_at = CASE n WHEN 1 THEN '2026-12-03T00:00:00Z'
             ELSE '2026-12-01T00:00:00Z' END;
         CREATE TEMP TABLE copy_claim AS SELECT * FROM claims WHERE n = 2;
         UPDATE copy_claim SET n = 3, opened_at = '2026-12-03T00:00:00Z';
         INSERT INTO claims SELECT * FROM copy_claim;
         INSERT INTO marks VALUES
             (0, 'session-a', 'u-2', 'bb', 1, 'pending', NULL, NULL, 1, '2026-12-03T00:00:00Z'),
             (1, 'session-a', 'u-1', 'aa', 1, 'pending', NULL, NULL, 1, '2026-12-03T00:00:00Z');",
    );
    let entries = ok_json(&fx, &["entry", "list", "--after", "2026-11-30T00:00:00Z"]);
    assert_eq!(
        ids(&entries, "entries", "id"),
        ["decisions-1", "preferences-1", "rituals-1", "decisions-2"]
    );
    let limited = ok_json(
        &fx,
        &[
            "entry",
            "list",
            "--after",
            "2026-11-30T00:00:00Z",
            "--limit",
            "2",
        ],
    );
    assert_eq!(
        ids(&limited, "entries", "id"),
        ["decisions-1", "preferences-1"]
    );
    assert_eq!(limited["total"], 4);
    assert_eq!(limited["truncated"], true);
    let next = ok_json(&fx, &["entry", "list", "--after", "2026-12-02T00:00:00Z"]);
    assert_eq!(
        ids(&next, "entries", "id"),
        ["decisions-1", "preferences-1"]
    );
    let proposals = ok_json(&fx, &["proposal", "list"]);
    assert_eq!(ids(&proposals, "proposals", "id"), ["p-1", "p-3", "p-2"]);
    let marks = ok_json(&fx, &["entry", "mark"]);
    assert_eq!(ids(&marks, "marks", "message"), ["u-1", "u-2"]);
}

#[test]
fn brief_reads_only_and_calls_no_model() {
    let fx = Fixture::seeded();
    let called = fx.elsewhere("claude-called");
    let path = fx.fake_program(
        "claude",
        &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", called.display()),
    );
    // Prime the WAL with an ordinary reader. Session reads leave sidecars absent.
    fx.check(Cli(&["entry", "tag", "list"]), Success);
    assert!(fx.root().join("scribe.db-wal").is_file());
    let before = snapshot(&fx.root());
    let out = fx.check(
        with_env(
            &["brief", "--project", "constellation-works/scribe", "--json"],
            "PATH",
            &path,
        ),
        Success,
    );
    assert_eq!(snapshot(&fx.root()), before, "brief wrote to the store");
    assert!(support::audit_lines(&fx.root()).is_empty());
    assert!(!called.exists(), "brief ran the model CLI");
    let brief = json(&out.stdout);
    let sessions = brief["sessions"].as_array().unwrap();
    // The fixture's inactive session is left out.
    let ids: Vec<&str> = sessions
        .iter()
        .map(|session| session["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [SESSION, LEGACY]);
    assert!(!ids.contains(&INACTIVE));
    let at: Vec<&str> = sessions
        .iter()
        .map(|session| session["at"].as_str().unwrap())
        .collect();
    assert!(
        at.windows(2).all(|items| items[0] >= items[1]),
        "not newest first: {at:?}"
    );
    // Only the open proposal is a claim; the rejected one is not.
    assert_eq!(brief["claim_count"], 1);
    assert_eq!(brief["claims"][0]["tag"], "decisions");
    assert_eq!(brief["claims"][0]["claims"][0]["id"], "p-1");
    assert_eq!(brief["claims"][0]["claims"][0]["kind"], "supersedes");
    assert_eq!(
        brief["claims"][0]["claims"][0]["quote"],
        "merge agent PRs with a merge commit"
    );
}

#[test]
fn startup_preferences_survive_a_brief_memory_error() {
    use std::os::unix::fs::PermissionsExt;

    let fx = Fixture::seeded();
    fx.check(Cli(&["entry", "list"]), Success);
    support::sql(
        &fx.root(),
        "UPDATE entries SET project = 'chosen' WHERE id = 'preferences-1';
        CREATE TEMP TABLE preference_copy AS SELECT * FROM entries WHERE id = 'preferences-1';
        UPDATE preference_copy SET id = 'preferences-2', n = 2, project = 'global';
        INSERT INTO entries SELECT * FROM preference_copy;",
    );
    let cwd = fx.elsewhere("work/repo");
    std::fs::create_dir_all(cwd.join(".git")).unwrap();
    std::fs::write(
        cwd.join(".git/config"),
        concat!(
            "[remote \"z-last\"]\n url = https://example.com/chosen.git\n",
            "[remote \"a-first\"]\n url = https://example.com/wrong.git\n",
        ),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let mut cmd = fx.cmd(args);
        cmd.current_dir(&cwd);
        fx.check(support::command::Input::Prepared(&mut cmd), Capture)
    };
    let healthy = run(&["brief", "--json"]);
    assert!(healthy.status.success(), "{}", text(&healthy.stderr));
    assert_eq!(json(&healthy.stdout)["project"], "chosen");
    let memory = fx.root().join("memory");
    fx.create_private_dir_all(&memory);
    let profile = memory.join("profile.md");
    std::fs::write(&profile, "profile").unwrap();
    std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o644)).unwrap();
    let failed = run(&["brief", "--json"]);
    assert!(!failed.status.success());
    assert!(text(&failed.stderr).contains("store_permissions"));
    for (scope, expected) in [
        ("--current-project", "preferences-1"),
        ("--project=global", "preferences-2"),
    ] {
        let out = run(&[
            "entry",
            "list",
            "--tag",
            "preferences",
            "--status",
            "active",
            scope,
            "--json",
        ]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(ids(&json(&out.stdout), "entries", "id"), [expected]);
    }
    let conflict = run(&[
        "entry",
        "list",
        "--current-project",
        "--project=global",
        "--json",
    ]);
    assert_eq!(conflict.status.code(), Some(2));
}

#[test]
fn startup_brief_excludes_the_caller_before_selecting_five_sessions() {
    let fx = Fixture::seeded();
    let caller = "caller-session";
    let older = [
        "previous-1",
        "previous-2",
        "previous-3",
        "previous-4",
        "previous-5",
    ];
    for id in older.iter().chain([&caller]) {
        copy_session(&fx, id);
    }
    for (index, id) in older.iter().chain([&caller]).enumerate() {
        let date = format!("2026-12-{:02}T00:00:00Z", index + 1);
        support::sql(
            &fx.root(),
            &format!(
                "UPDATE sessions SET project = 'scribe', updated = '{date}'
             WHERE provider_session = '{id}';
             UPDATE segments SET \"to\" = '{date}' WHERE session =
                 (SELECT id FROM sessions WHERE provider_session = '{id}');"
            ),
        );
    }
    let args = [
        "--provider",
        "codex",
        "brief",
        "--project",
        "scribe",
        "--json",
    ];
    let brief = json(
        &fx.check(with_env(&args, "CODEX_THREAD_ID", caller), Success)
            .stdout,
    );
    assert_eq!(
        ids(&brief, "sessions", "id"),
        older
            .iter()
            .rev()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
    );
    // A Codex process can inherit a Claude Code caller ID. Explicitly select
    // the running host so that the inherited ID does not hide prior work.
    let mut mixed = fx.cmd(&args);
    mixed
        .env("CODEX_THREAD_ID", caller)
        .env("CLAUDE_CODE_SESSION_ID", "previous-5");
    let mixed_brief = json(&fx.check(&mut mixed, Success).stdout);
    assert_eq!(
        ids(&mixed_brief, "sessions", "id"),
        ids(&brief, "sessions", "id")
    );

    let mut inferred = fx.cmd(&["brief", "--project", "scribe", "--json"]);
    inferred
        .env("CODEX_THREAD_ID", caller)
        .env("CLAUDE_CODE_SESSION_ID", "previous-5");
    let inferred_brief = json(&fx.check(&mut inferred, Success).stdout);
    let inferred_ids = ids(&inferred_brief, "sessions", "id");
    assert!(inferred_ids.contains(&caller.to_string()));
    assert!(!inferred_ids.contains(&"previous-5".to_string()));
    let first = brief["sessions"][0]["id"].as_str().unwrap();
    let previous = json(
        &fx.check(
            with_env(
                &["--provider", "codex", "session", "show", first, "--json"],
                "CODEX_THREAD_ID",
                caller,
            ),
            Success,
        )
        .stdout,
    );
    assert_eq!(previous["id"], "previous-5");
    let own = json(
        &fx.check(
            with_env(
                &["--provider", "codex", "session", "show", caller, "--json"],
                "CODEX_THREAD_ID",
                caller,
            ),
            Success,
        )
        .stdout,
    );
    assert_eq!(own["id"], caller);
}

#[test]
fn brief_sessions_out_of_range_is_a_usage_error() {
    let fx = Fixture::new();
    let error = usage_error(&fx, &["brief", "--sessions", "21"]);
    assert_eq!(error["code"], "usage_error");
}

#[test]
fn search_ranks_the_store_reads_only_and_calls_nothing() {
    let fx = Fixture::seeded();
    // Prime the WAL with an ordinary reader. Session reads leave sidecars absent.
    fx.check(Cli(&["entry", "tag", "list"]), Success);
    assert!(fx.root().join("scribe.db-wal").is_file());
    let before = snapshot(&fx.root());
    let found = ok_json(&fx, &["search", "merge agent PRs"]);
    assert_eq!(snapshot(&fx.root()), before, "search wrote to the store");
    assert!(support::audit_lines(&fx.root()).is_empty());
    let hits = found["hits"].as_array().unwrap();
    assert!(!hits.is_empty());
    let scores: Vec<f64> = hits
        .iter()
        .map(|hit| hit["score"].as_f64().unwrap())
        .collect();
    assert!(
        scores.windows(2).all(|pair| pair[0] >= pair[1]),
        "not best first: {scores:?}"
    );
    // The user's active entry outranks the session units saying the same.
    assert_eq!(hits[0]["cite"], "decisions-2");
    assert_eq!(hits[0]["kind"], "entry");
    assert_eq!(hits[0]["author"]["kind"], "user");
    assert_eq!(hits[0]["segment"], Value::Null);
    for key in [
        "kind", "cite", "id", "segment", "score", "title", "snippet", "project", "topics",
        "author", "active", "updated", "status",
    ] {
        assert!(hits[0].get(key).is_some(), "hit lacks {key}");
    }
    let segment = hits
        .iter()
        .find(|hit| hit["segment"].is_number())
        .expect("a segment hit");
    assert_eq!(
        segment["cite"],
        format!(
            "session:{}#{}",
            segment["id"].as_str().unwrap(),
            segment["segment"]
        )
    );
    assert_eq!(found["total"], hits.len());
    assert_eq!(found["truncated"], false);
    assert!(found["warnings"].as_array().unwrap().is_empty());
}

#[test]
fn search_collapses_sessions_before_the_limit_and_reports_segment_count() {
    let fx = Fixture::seeded();
    support::sql(
        &fx.root(),
        &format!(
            r#"
        UPDATE sessions SET title = 'quartz', summary = 'quartz', goals = '', next = ''
          WHERE provider_session = '{SESSION}';
        UPDATE segments SET heading = 'quartz', text = 'quartz quartz quartz'
          WHERE session = (SELECT id FROM sessions WHERE provider_session = '{SESSION}');
    "#
        ),
    );
    let found = ok_json(
        &fx,
        &["search", "quartz", "--kind", "session", "--limit", "1"],
    );
    assert_eq!(found["total"], 1, "{found}");
    let hit = &found["hits"][0];
    assert!(
        hit["other_matching_segments"].as_u64().unwrap() >= 1,
        "{found}"
    );
    let out = fx.check(&["search", "quartz", "--kind", "session"], Success);
    assert!(text(&out.stdout).contains("matching segments"));
}

#[test]
fn search_reports_query_coverage_and_weak_matches() {
    let fx = Fixture::seeded();
    for (terms, weak, coverage) in [
        ("merge kubernetes migration threshold", true, 0.25),
        ("merge agent kubernetes migration", false, 0.5),
        ("merge merge agent", false, 1.0),
    ] {
        let out = fx.check(&["search", terms, "--json"], Success);
        let found = json(&out.stdout);
        assert_eq!(found["weak_match"], weak, "{terms}");
        assert_eq!(found["hits"][0]["term_coverage"], coverage, "{terms}");
        assert_eq!(text(&out.stderr).contains("weak match:"), weak, "{terms}");
    }
    let out = fx.check(&["search", "unfindableword", "--json"], Success);
    assert_eq!(json(&out.stdout)["weak_match"], true);
    assert!(text(&out.stderr).contains("weak match:"));
}

#[test]
fn hidden_entries_and_inactive_sessions_appear_only_on_request() {
    let fx = Fixture::seeded();
    let out = fx.check(&["search", "merge commit", "--json"], Success);
    let cites = ids(&json(&out.stdout), "hits", "cite");
    assert!(!cites.contains(&String::from("decisions-1")), "{cites:?}");
    assert!(
        !cites.iter().any(|cite| cite.contains(INACTIVE)),
        "{cites:?}"
    );
    assert!(text(&out.stderr).contains("--include-hidden"));
    let all = ok_json(&fx, &["search", "merge commit", "--include-hidden"]);
    let hidden: Vec<&Value> = all["hits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hook| hook["cite"] == "decisions-1" || hook["id"] == INACTIVE)
        .collect();
    assert!(hidden.len() >= 2, "{all}");
    let entry = hidden.iter().find(|hook| hook["kind"] == "entry").unwrap();
    assert_eq!(entry["status"], "superseded");
    assert_eq!(entry["active"], Value::Null);
    let session = hidden
        .iter()
        .find(|hook| hook["kind"] == "session")
        .unwrap();
    assert_eq!(session["active"], false);
}

#[test]
fn search_filters_narrow_and_the_limit_cuts() {
    let fx = Fixture::seeded();
    let kinds = |args: &[&str]| -> Vec<String> { ids(&ok_json(&fx, args), "hits", "kind") };
    let entries = kinds(&["search", "merge", "--kind", "entry"]);
    assert!(!entries.is_empty() && entries.iter().all(|key| key == "entry"));
    let sessions = kinds(&["search", "merge", "--kind", "session"]);
    assert!(!sessions.is_empty() && sessions.iter().all(|key| key == "session"));
    // The store-layout session ran in October.
    let october = ok_json(&fx, &["search", "store layout"]);
    assert!(ids(&october, "hits", "id").contains(&String::from(LEGACY)));
    let november = ok_json(&fx, &["search", "store layout", "--since", "2026-11-01"]);
    assert!(!ids(&november, "hits", "id").contains(&String::from(LEGACY)));
    let topic = ok_json(
        &fx,
        &[
            "search",
            "merge",
            "--topic",
            "merge-policy",
            "--topic",
            "release",
        ],
    );
    assert_eq!(ids(&topic, "hits", "cite")[0], "decisions-2");
    let none = fx.check(&["search", "merge", "--project", "orbit"], Success);
    assert!(none.stdout.is_empty());
    assert!(text(&none.stderr).contains("no records match"));
    let cut = ok_json(&fx, &["search", "merge", "--limit", "1"]);
    assert_eq!(cut["hits"].as_array().unwrap().len(), 1);
    assert_eq!(cut["truncated"], true);
    assert!(cut["total"].as_u64().unwrap() > 1);
}

#[test]
fn search_tag_keeps_one_tags_entries_combined_with_the_other_filters() {
    let fx = Fixture::seeded();
    // `rituals` is an unknown legacy tag, so its literal value continues to
    // filter the stored entry. The entry is retired and appears only when
    // hidden records are requested.
    let visible = fx.check(&["search", "full gate", "--tag", "rituals"], Success);
    assert!(visible.stdout.is_empty());
    assert!(text(&visible.stderr).contains("--include-hidden"));
    let tagged = ok_json(
        &fx,
        &[
            "search",
            "full gate",
            "--tag",
            "rituals",
            "--include-hidden",
        ],
    );
    assert_eq!(ids(&tagged, "hits", "cite"), ["rituals-1"]);
    assert_eq!(tagged["hits"][0]["kind"], "entry");
    assert_eq!(tagged["total"], 1);
    // The date and project filters still apply under the tag.
    let before = ok_json(
        &fx,
        &[
            "search",
            "full gate",
            "--tag",
            "rituals",
            "--until",
            "2026-09-14",
            "--include-hidden",
        ],
    );
    assert!(ids(&before, "hits", "cite").is_empty());
    let other_project = fx.check(
        &[
            "search",
            "full gate",
            "--tag",
            "rituals",
            "--project",
            "constellation-works/scribe",
            "--include-hidden",
        ],
        Success,
    );
    assert!(other_project.stdout.is_empty());
    // The echoed criteria name the tag, and no message count is offered for
    // a tag: messages carry none.
    let none = fx.check(&["search", "full gate", "--tag", "unknown-tag"], Success);
    assert!(none.stdout.is_empty());
    let notice = text(&none.stderr);
    assert!(
        notice.contains("no records match \"full gate\" --tag unknown-tag"),
        "{notice}"
    );
    assert!(!notice.contains("stored message"), "{notice}");
}

#[test]
fn search_tag_alias_selects_its_configured_tag() {
    let fx = Fixture::seeded();
    let canonical = ok_json(&fx, &["search", "commit", "--tag", "preferences"]);
    let alias = ok_json(&fx, &["search", "commit", "--tag", "pref"]);
    assert_eq!(ids(&canonical, "hits", "cite"), ["preferences-1"]);
    assert_eq!(ids(&alias, "hits", "cite"), ["preferences-1"]);
    assert_eq!(alias["total"], 1);
}

#[test]
fn search_tag_refuses_a_session_or_message_kind_in_one_line() {
    let fx = Fixture::seeded();
    for kind in ["session", "message"] {
        let args = ["search", "merge", "--tag", "decisions", "--kind", kind];
        let error = usage_error(&fx, &args);
        assert_eq!(error["code"], "usage_error", "{kind}: {error}");
        let message = error["error"].as_str().unwrap();
        assert!(
            message.starts_with("--tag filters entries only"),
            "{message}"
        );
        // The same refusal in text mode is one line on stderr, nothing on stdout.
        let out = fx.check(&args, Capture);
        assert_eq!(out.status.code(), Some(2), "{kind}: {}", text(&out.stderr));
        assert!(out.stdout.is_empty());
        let line = text(&out.stderr);
        assert_eq!(line.trim_end().lines().count(), 1, "{line}");
    }
}

#[test]
fn search_refuses_terms_with_no_searchable_word_and_bad_dates() {
    let fx = Fixture::seeded();
    assert_eq!(
        usage_error(&fx, &["search", "the of"])["code"],
        "usage_error"
    );
    for args in [
        &["search", "merge", "--since", "2026-13-01"][..],
        &["search", "merge", "--until", "yesterday"],
        &["entry", "list", "--since", "2026/11/01"],
        &["session", "list", "--until", "11-01-2026"],
        &["proposal", "list", "--since", "soon"],
        &[
            "entry",
            "list",
            "--since",
            "2026-11-05",
            "--until",
            "2026-11-01",
        ],
    ] {
        assert_eq!(usage_error(&fx, args)["code"], "usage_error", "{args:?}");
    }
}

#[test]
fn entry_list_filters_by_topics_related_dates_and_author() {
    let fx = Fixture::seeded();
    let list = |args: &[&str]| ids(&ok_json(&fx, args), "entries", "id");
    assert_eq!(
        list(&[
            "entry",
            "list",
            "--topic",
            "merge-policy",
            "--topic",
            "release"
        ]),
        ["decisions-2"]
    );
    assert_eq!(
        list(&[
            "entry",
            "list",
            "--related",
            "repo:constellation-works/scribe",
            "--related",
            "pr:constellation-works/scribe#7",
        ]),
        ["decisions-2", "decisions-1"]
    );
    assert_eq!(
        list(&[
            "entry",
            "list",
            "--since",
            "2026-10-01",
            "--until",
            "2026-10-20"
        ]),
        ["decisions-1", "preferences-1"]
    );
    assert_eq!(list(&["entry", "list", "--author", "user"]).len(), 4);
    // The name before format 23 still selects the user's entries.
    assert_eq!(list(&["entry", "list", "--author", "daniel"]).len(), 4);
    assert_eq!(list(&["entry", "list", "--author-kind", "user"]).len(), 4);
    let legacy = usage_error(&fx, &["entry", "list", "--author-kind", "daniel"]);
    assert_eq!(legacy["code"], "usage_error");
    assert!(list(&["entry", "list", "--author-kind", "agent"]).is_empty());
    fx.check(
        &[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            "agent note on merges",
        ],
        Success,
    );
    let agent = list(&["entry", "list", "--author-kind", "agent"]);
    assert_eq!(agent.len(), 1);
    assert_eq!(list(&["entry", "list", "--author", "opus"]), agent);
    // An agent note is no user preference: --user-backed keeps the user's
    // own preferences and leaves the note out.
    let preferences = list(&["entry", "list", "--tag", "preferences"]);
    let backed = list(&["entry", "list", "--tag", "preferences", "--user-backed"]);
    assert!(preferences.contains(&agent[0]), "{preferences:?}");
    assert!(!backed.contains(&agent[0]), "{backed:?}");
    assert_eq!(
        backed,
        list(&[
            "entry",
            "list",
            "--tag",
            "preferences",
            "--author-kind",
            "user"
        ])
    );
    assert!(!backed.is_empty());
    let future = (time::OffsetDateTime::now_utc().date() + time::Duration::days(2)).to_string();
    let empty = fx.check(
        &["entry", "list", "--status", "active", "--since", &future],
        Success,
    );
    assert!(text(&empty.stderr).contains(&format!("--since {future}")));
}

#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn entry_list_preserves_ids_except_when_the_terminal_is_too_narrow() {
    let fx = Fixture::seeded();
    let terminal = |width: &str| {
        let command = r#""$SCRIBE_TEST_BIN" entry list --tag preferences"#;
        let mut script = std::process::Command::new("script");
        if cfg!(target_os = "macos") {
            script.args(["-q", "/dev/null", "/bin/sh", "-c", command]);
        } else {
            script.args(["-q", "-e", "-c", command, "/dev/null"]);
        }
        let out = fx.check(
            script
                .env_clear()
                .env("HOME", fx.home())
                .env("SCRIBE_ROOT", fx.root())
                .env("SCRIBE_TEST_BIN", support::BIN)
                .env("COLUMNS", width)
                .env("PATH", "/usr/bin:/bin")
                .env("SHELL", "/bin/sh")
                .stdin(std::process::Stdio::null()),
            Success,
        );
        text(&out.stdout).replace('\r', "")
    };
    let narrow = terminal("10");
    assert_eq!(narrow.lines().nth(1), Some("preferenc…"), "{narrow}");
    let exact = terminal("13");
    assert_eq!(exact.lines().nth(1), Some("preferences-1"), "{exact}");

    let plain = fx.check(&["entry", "list", "--tag", "preferences"], Success);
    assert_eq!(
        text(&plain.stdout).split('\t').next(),
        Some("preferences-1")
    );
    let json = ok_json(&fx, &["entry", "list", "--tag", "preferences"]);
    assert_eq!(ids(&json, "entries", "id"), ["preferences-1"]);
}

#[test]
fn entry_list_tag_alias_selects_its_configured_tag() {
    let fx = Fixture::seeded();
    let canonical = ok_json(&fx, &["entry", "list", "--tag", "preferences"]);
    let alias = ok_json(&fx, &["entry", "list", "--tag", "pref"]);
    assert_eq!(ids(&canonical, "entries", "id"), ["preferences-1"]);
    assert_eq!(ids(&alias, "entries", "id"), ["preferences-1"]);
    assert!(
        ids(
            &ok_json(&fx, &["entry", "list", "--tag", "unknown-tag"]),
            "entries",
            "id"
        )
        .is_empty()
    );
}

#[test]
fn session_list_filters_by_status_dates_topics_and_related() {
    let fx = Fixture::seeded();
    let list = |args: &[&str]| ids(&ok_json(&fx, args), "sessions", "id");
    assert_eq!(list(&["session", "list", "--status", "open"]), [SESSION]);
    assert_eq!(list(&["session", "list", "--status", "final"]), [LEGACY]);
    // Newest updated first: INACTIVE (updated 10-25) before LEGACY (10-20).
    assert_eq!(
        list(&["session", "list", "--status", "final", "--include-inactive"]),
        [INACTIVE, LEGACY]
    );
    assert_eq!(
        list(&["session", "list", "--since", "2026-11-01"]),
        [SESSION]
    );
    assert_eq!(
        list(&["session", "list", "--until", "2026-10-31"]),
        [LEGACY]
    );
    assert_eq!(
        list(&[
            "session",
            "list",
            "--topic",
            "release",
            "--topic",
            "merge-policy"
        ]),
        [SESSION]
    );
    assert!(list(&["session", "list", "--topic", "release", "--topic", "design"]).is_empty());
    assert_eq!(
        list(&[
            "session",
            "list",
            "--related",
            "task:none-such",
            "--related",
            "repo:constellation-works/scribe",
        ]),
        [LEGACY]
    );
}

#[test]
fn proposal_list_filters_by_state_dates_entry_and_author_kind() {
    let fx = Fixture::seeded();
    let list = |args: &[&str]| ids(&ok_json(&fx, args), "proposals", "id");
    assert_eq!(list(&["proposal", "list", "--state", "open"]), ["p-1"]);
    assert_eq!(list(&["proposal", "list", "--state", "rejected"]), ["p-2"]);
    assert_eq!(
        list(&["proposal", "list", "--since", "2026-11-01"]),
        ["p-1"]
    );
    assert_eq!(
        list(&["proposal", "list", "--until", "2026-10-31"]),
        ["p-2"]
    );
    // As the older or the newer entry, by id or by a unique prefix.
    assert_eq!(
        list(&["proposal", "list", "--entry", "decisions-2"]),
        ["p-1"]
    );
    assert_eq!(list(&["proposal", "list", "--entry", "ritu"]), ["p-2"]);
    assert_eq!(
        list(&["proposal", "list", "--author-kind", "scribe"]).len(),
        2
    );
    assert!(list(&["proposal", "list", "--author-kind", "agent"]).is_empty());
    assert!(list(&["proposal", "list", "--author-kind", "user"]).is_empty());
    let legacy = usage_error(&fx, &["proposal", "list", "--author-kind", "daniel"]);
    assert_eq!(legacy["code"], "usage_error");
    let err = usage_error(&fx, &["proposal", "list", "--entry", "deci"]);
    assert_eq!(err["code"], "id_ambiguous");
}

include!("read_surface/id_resolution.rs");

#[test]
fn a_search_table_cites_a_session_by_its_display_id_and_session_show_takes_it() {
    // docs/design/0-scribe/specs/terminal-tables.md rule 5.
    let fx = Fixture::seeded();
    let table = text(
        &fx.check(&["search", "merge agent PRs", "--format", "table"], Success)
            .stdout,
    );
    let cite = table
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next())
        .find(|cite| cite.starts_with("session:"))
        .unwrap_or_else(|| panic!("no session cite: {table}"));
    let id = cite["session:".len()..].split('#').next().unwrap();
    assert!(id.starts_with("s-"), "not a display id: {cite}");
    let shown = text(&fx.check(&["session", "show", id], Success).stdout);
    assert!(shown.starts_with(&format!("{id}\t")), "{shown}");
}
