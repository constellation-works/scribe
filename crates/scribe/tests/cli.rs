//! End-to-end tests of the built binary: streams, exit codes, output modes,
//! pipe behaviour, inputs, and store safety (STD-01 R7–R34, STD-02 R20,
//! STD-05 R7–R9). Most run against a copy of `tests/fixtures/store`.
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/cli.rs"]
mod subject;
mod support;

#[cfg(unix)]
mod unix {
    //! Modes, links and read-only state (STD-01 R31, STD-05 R7–R9).

    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;

    use super::support::{Fixture, make_private, snapshot, text};
    use super::{Capture, Success};

    fn chmod(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn assert_private_fixture_write(fx: Fixture, prefix: Option<&str>) {
        let marker = fx.elsewhere("fixture-parent-marker");
        let parent = marker.parent().unwrap();
        let parent_name = parent.file_name().unwrap().to_str().unwrap();
        if let Some(prefix) = prefix {
            assert!(parent_name.starts_with(prefix), "{parent_name}");
        }
        assert_eq!(
            fs::metadata(parent).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let added = fx.check(
            &[
                "entry",
                "add",
                "--tag",
                "preferences",
                "--author",
                "agent",
                "private fixture write",
                "--json",
            ],
            Success,
        );
        assert!(super::json(&added.stdout)["id"].is_string());

        chmod(parent, 0o775);
        let before = snapshot(parent);
        let refused = fx.check(
            &[
                "entry",
                "add",
                "--tag",
                "preferences",
                "--author",
                "agent",
                "must not be written",
                "--json",
            ],
            Capture,
        );
        assert!(!refused.status.success(), "{refused:?}");
        assert!(
            text(&refused.stderr).contains("cannot trust private root ancestor"),
            "{}",
            text(&refused.stderr)
        );
        assert_eq!(
            snapshot(parent),
            before,
            "refused write mutated the fixture"
        );
        chmod(parent, 0o700);
    }

    #[test]
    fn fixtures_are_private_and_guard_audited_writes() {
        assert_private_fixture_write(Fixture::new(), None);
        assert_private_fixture_write(
            Fixture::with_dir_prefix("scribe-fixture-"),
            Some("scribe-fixture-"),
        );
    }

    /// Make every directory under `dir` read-only (0500) and every file
    /// 0400, or restore 0700/0600.
    fn set_tree(dir: &Path, read_only: bool) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                set_tree(&path, read_only);
            } else if read_only {
                chmod(&path, 0o400);
            } else {
                make_private(&path);
            }
        }
        if read_only {
            chmod(dir, 0o500);
        } else {
            make_private(dir);
        }
    }

    #[test]
    fn a_store_writable_by_others_is_refused_with_a_chmod_fix() {
        // STD-05 R9, and STD-02 R26: the message carries a runnable remedy.
        let fx = Fixture::seeded();
        let root = fx.root();
        assert!(fx.check(&["entry", "list"], Success).status.success());
        for (path, loose, fix) in [
            (root.clone(), 0o770, "chmod -- 700"),
            (root.join("scribe.db"), 0o660, "chmod -- 600"),
            (root.join("control.json"), 0o666, "chmod -- 600"),
        ] {
            chmod(&path, loose);
            let args: &[&str] = if path.ends_with("control.json") {
                &["session", "list"]
            } else {
                &["entry", "list"]
            };
            let out = fx.check(args, Capture);
            chmod(&path, if path.is_dir() { 0o700 } else { 0o600 });
            assert_eq!(out.status.code(), Some(1), "{}", path.display());
            let stderr = text(&out.stderr);
            assert!(
                stderr.contains(fix) && stderr.contains(path.to_str().unwrap()),
                "{stderr}"
            );
        }
        chmod(&root, 0o770);
        let out = fx.check(&["entry", "tag", "list", "--json"], Capture);
        chmod(&root, 0o700);
        assert_eq!(super::json(&out.stderr)["code"], "store_permissions");
    }

    #[test]
    fn a_store_readable_by_others_is_refused_with_a_chmod_fix() {
        // STD-05 R8, R9, R28: owner-only, so group and other read bits are
        // refused too. Each refusal prints the command that fixes it, and the
        // command works as printed for a path a shell would split.
        let fx = Fixture::seeded();
        let root = fx.elsewhere("it's a store");
        std::fs::rename(fx.root(), &root).unwrap();
        let at = root.to_str().unwrap();
        for (path, loose, fixed) in [
            (root.clone(), 0o755, 0o700),
            (root.join("scribe.db"), 0o644, 0o600),
            (root.join("config.toml"), 0o640, 0o600),
        ] {
            chmod(&path, loose);
            let read = if path.ends_with("config.toml") {
                &["--root", at, "entry", "tag", "list"][..]
            } else {
                &["--root", at, "entry", "list"]
            };
            let out = fx.check(&[read, &["--json"]].concat(), Capture);
            assert_eq!(out.status.code(), Some(1), "{}", path.display());
            let error = super::json(&out.stderr);
            assert_eq!(error["code"], "store_permissions");
            let message = error["error"].as_str().unwrap();
            let (_, command) = message.split_once("fix with: ").unwrap();
            let mut shell = std::process::Command::new("/bin/sh");
            let status = shell.args(["-c", command]).status().unwrap();
            assert!(status.success(), "{command}");
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, fixed, "{command}");
            fx.check(read, Success);
        }

        // The output sink would rewrite a mark in the printed path, so the
        // refusal names the step and prints no command.
        let marked = fx.elsewhere("right\u{200f}left");
        std::fs::rename(&root, &marked).unwrap();
        chmod(&marked, 0o755);
        let at = marked.to_str().unwrap();
        let out = fx.check(&["--root", at, "entry", "list"], Capture);
        chmod(&marked, 0o700);
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(
            stderr.contains("set its mode to 700 by hand") && !stderr.contains("chmod"),
            "{stderr}"
        );
    }

    #[test]
    fn a_linked_database_or_file_is_refused_and_its_target_left_alone() {
        // STD-05 R7, R9.
        let fx = Fixture::seeded();
        let db = fx.root().join("scribe.db");
        let target = fx.elsewhere("scribe.db");
        fs::rename(&db, &target).unwrap();
        symlink(&target, &db).unwrap();
        let before = fs::read(&target).unwrap();
        for args in [
            &["entry", "list", "--json"][..],
            &["entry", "show", "decisions-2", "--json"][..],
            &["session", "list", "--json"][..],
            &["entry", "tag", "list", "--json"][..],
        ] {
            let out = fx.check(args, Capture);
            assert_eq!(out.status.code(), Some(1), "{args:?}");
            assert_eq!(
                super::json(&out.stderr)["code"],
                "store_symlink",
                "{args:?}"
            );
        }
        assert_eq!(fs::read(&target).unwrap(), before);
        fs::remove_file(&db).unwrap();
        fs::rename(&target, &db).unwrap();

        let config = fx.root().join("config.toml");
        let elsewhere = fx.elsewhere("config.toml");
        fs::rename(&config, &elsewhere).unwrap();
        symlink(&elsewhere, &config).unwrap();
        let out = fx.check(&["entry", "tag", "list", "--json"], Capture);
        assert_eq!(super::json(&out.stderr)["code"], "store_symlink");
    }

    #[test]
    fn every_command_works_against_a_read_only_store_and_changes_nothing() {
        // STD-01 R31: reads take no lock and write nothing.
        let fx = Fixture::seeded();
        let root = fx.root();
        set_tree(&root, true);
        let before = snapshot(&root);
        let outs: Vec<_> = super::all_reads()
            .into_iter()
            .map(|args| {
                let out = fx.check(&args, Capture);
                (args, out)
            })
            .collect();
        let after = snapshot(&root);
        // Restore before asserting, so the fixture can always clean up.
        set_tree(&root, false);
        for (args, out) in outs {
            assert_eq!(
                out.status.code(),
                Some(0),
                "{args:?}: {}",
                text(&out.stderr)
            );
            assert!(!out.stdout.is_empty(), "{args:?}");
        }
        assert_eq!(after, before);
    }
}

use crate::support::command::Exit::Code;
use crate::support::command::Text;
use subject::environment;
use support::command::Exit::{Capture, Success};
use support::{Fixture, text};

const OPEN_SESSION: &str = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02";

const INACTIVE_SESSION: &str = "3d5e7f90-1a2b-4c3d-8e9f-0a1b2c3d4e05";

/// Every list command with the key its JSON envelope carries.
const LISTS: &[(&[&str], &str)] = &[
    (&["entry", "list"], "entries"),
    (&["session", "list"], "sessions"),
    (&["proposal", "list"], "proposals"),
    (&["entry", "tag", "list"], "tags"),
];

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("one JSON document")
}

/// Every command, in every mode, against the fixture.
fn all_reads() -> Vec<Vec<&'static str>> {
    let commands: [&[&str]; 6] = [
        &["entry", "list"],
        &["entry", "show", "decisions-2"],
        &["session", "list"],
        &["session", "show", OPEN_SESSION],
        &["proposal", "list"],
        &["entry", "tag", "list"],
    ];
    let modes: [&[&str]; 3] = [&[], &["--format", "table"], &["--json"]];
    let mut all = Vec::new();
    for command in commands {
        for mode in modes {
            all.push([command, mode].concat());
        }
    }
    all
}

#[test]
fn an_empty_store_lists_nothing_on_stdout_and_says_why_on_stderr() {
    // STD-01 R16. Tags are the exception: the default tags exist with no
    // entries.
    let fx = Fixture::new();
    for (args, _) in &LISTS[..3] {
        let out = fx.check(args, Success);
        assert!(out.stdout.is_empty(), "{args:?}");
        let stderr = text(&out.stderr);
        assert_eq!(stderr.lines().count(), 1, "{args:?}: {stderr}");
        assert!(
            stderr.contains(fx.root().to_str().unwrap()),
            "names the store: {stderr}"
        );
        if args[0] == "proposal" {
            assert!(
                stderr.contains("scribe proposal add opens one"),
                "names the live way to open one: {stderr}"
            );
        }
    }
    let tags = fx.check(&["entry", "tag", "list"], Text);
    let names: Vec<&str> = tags
        .lines()
        .map(|line| line.split('\t').next().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "decision",
            "handoff",
            "open-item",
            "preferences",
            "rule",
            "standard"
        ],
        "the shipped tags"
    );
    let data = json(
        &fx.check(&["entry", "tag", "list", "--json"], Success)
            .stdout,
    );
    let rule = data["tags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "rule")
        .unwrap();
    assert_eq!(rule["aliases"], serde_json::json!(["rules"]));
    assert!(
        rule["description"]
            .as_str()
            .unwrap()
            .contains("operating rule")
    );
    assert!(!fx.root().exists(), "a read never creates the store");
}

#[test]
fn legacy_rules_store_tag_wins_and_its_entries_remain_readable() {
    let fx = Fixture::new();
    fx.check(
        &[
            "entry",
            "tag",
            "add",
            "notes",
            "--author",
            "agent",
            "--description",
            "Existing rules",
        ],
        Success,
    );
    fx.check(
        &[
            "entry",
            "add",
            "--tag",
            "notes",
            "--author",
            "agent",
            "Keep this rule",
        ],
        Success,
    );
    support::sql(
        &fx.root(),
        "UPDATE agent_tags SET name = 'rules', aliases = '[\"rule\"]' WHERE name = 'notes'; UPDATE entries SET id = 'rules-1', tag = 'rules' WHERE id = 'notes-1';",
    );
    let tags = json(
        &fx.check(&["entry", "tag", "list", "--json"], Success)
            .stdout,
    );
    let matching: Vec<_> = tags["tags"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|tag| tag["name"] == "rule" || tag["name"] == "rules")
        .collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0]["name"], "rules");
    assert_eq!(matching[0]["description"], "Existing rules");
    for word in ["rule", "rules"] {
        let entries = json(
            &fx.check(&["entry", "list", "--tag", word, "--json"], Success)
                .stdout,
        );
        assert_eq!(entries["entries"][0]["id"], "rules-1");
        let tag = json(
            &fx.check(&["entry", "tag", "show", word, "--json"], Success)
                .stdout,
        );
        assert_eq!(tag["tag"], "rules");
    }
}

#[test]
fn an_empty_json_list_is_the_envelope_with_no_records() {
    // STD-01 R16, R34: still one document, with an empty record array.
    let fx = Fixture::new();
    for (args, key) in &LISTS[..3] {
        let mut args = args.to_vec();
        args.push("--json");
        assert_eq!(
            json(&fx.check(&args, Success).stdout),
            serde_json::json!({*key: [], "total": 0, "truncated": false, "warnings": []}),
            "{args:?}"
        );
    }
}

#[test]
fn a_filter_that_matches_nothing_names_what_was_searched() {
    let fx = Fixture::seeded();
    let out = fx.check(
        &["entry", "list", "--tag", "nothing", "--status", "active"],
        Success,
    );
    assert!(out.stdout.is_empty());
    assert_eq!(
        text(&out.stderr).trim_end(),
        "no entries match --tag nothing --status active"
    );
    let out = fx.check(&["session", "list", "--topic", "absent"], Success);
    assert_eq!(
        text(&out.stderr).trim_end(),
        "no sessions match --topic absent"
    );
}

#[test]
fn every_filter_selects_what_it_names() {
    let fx = Fixture::seeded();
    let ids = |args: &[&str]| -> Vec<String> {
        let mut args = args.to_vec();
        args.push("--json");
        let doc = json(&fx.check(&args, Success).stdout);
        let key = if args[0] == "entry" {
            "entries"
        } else {
            "sessions"
        };
        doc[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|record| record["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(&["entry", "list", "--tag", "rituals"]), ["rituals-1"]);
    assert_eq!(
        ids(&["entry", "list", "--status", "active"]),
        ["decisions-2", "preferences-1"]
    );
    assert_eq!(ids(&["entry", "list", "--project", "orbit"]), ["rituals-1"]);
    assert_eq!(
        ids(&["entry", "list", "--topic", "release"]),
        ["decisions-2"]
    );
    assert_eq!(
        ids(&[
            "entry", "list", "--tag", "rituals", "--topic", "ci", "--status", "retired"
        ]),
        ["rituals-1"]
    );
    assert_eq!(
        ids(&["session", "list", "--topic", "design"]),
        ["0f8e7a52-3c1d-4b6e-9a2f-5d4c3b2a1e01"]
    );
    assert_eq!(
        ids(&["session", "list", "--project", "constellation-works/scribe"]).len(),
        2
    );
}

#[test]
fn a_limited_list_says_it_was_cut_in_the_payload_and_on_stderr() {
    // STD-01 R34 (and R12: the notice reaches stderr in every mode).
    let fx = Fixture::seeded();
    let out = fx.check(&["entry", "list", "--limit", "2", "--json"], Success);
    let doc = json(&out.stdout);
    assert_eq!(doc["entries"].as_array().map(Vec::len), Some(2));
    assert_eq!(doc["total"], 4);
    assert_eq!(doc["truncated"], true);
    assert!(
        text(&out.stderr).contains("2 of 4"),
        "stderr: {}",
        text(&out.stderr)
    );

    let out = fx.check(&["session", "list", "--limit", "1"], Success);
    assert_eq!(text(&out.stdout).lines().count(), 1);
    assert!(text(&out.stderr).contains("1 of 2"));

    let out = fx.check(&["entry", "list", "--limit", "4", "--json"], Success);
    assert_eq!(json(&out.stdout)["truncated"], false);
    assert!(out.stderr.is_empty(), "an uncut list has no notice");
}

#[test]
fn piped_output_is_one_undecorated_line_per_record() {
    // STD-01 R9, R12: no escapes, no header, N records → N lines; stderr silent.
    let fx = Fixture::seeded();
    for ((args, _), (rows, fields)) in LISTS.iter().zip([(4, 8), (2, 7), (2, 9), (8, 10)]) {
        let out = environment(
            &fx,
            args,
            &[
                ("CLICOLOR_FORCE", Some("1")),
                ("TERM", Some("xterm-256color")),
            ],
        );
        let stdout = text(&out.stdout);
        assert_eq!(stdout.lines().count(), rows, "{args:?}: {stdout}");
        assert!(!stdout.contains('\x1b'), "no ANSI escapes off a terminal");
        assert!(
            stdout
                .lines()
                .all(|line| line.split('\t').count() == fields),
            "{args:?}: {stdout}"
        );
        // The one stderr line allowed is the hint that the fixture's inactive
        // session is hidden (R12: hints go to stderr).
        let hint = if args[0] == "session" {
            "1 inactive session(s) also match and are hidden; --include-inactive lists them\n"
        } else {
            ""
        };
        assert_eq!(text(&out.stderr), hint, "{args:?}");
    }
}

#[test]
fn an_explicit_table_off_a_terminal_has_a_header_and_no_color_or_truncation() {
    let fx = Fixture::seeded();
    let stdout = text(
        &environment(
            &fx,
            &["entry", "list", "--format", "table"],
            &[("CLICOLOR_FORCE", Some("1")), ("COLUMNS", Some("20"))],
        )
        .stdout,
    );
    assert_eq!(stdout.lines().count(), 5);
    assert!(stdout.starts_with("ID"));
    assert!(!stdout.contains('\x1b'));
    assert!(!stdout.contains('…'), "a pipe is never truncated");
}

#[test]
fn json_list_and_show_are_typed_documents() {
    // STD-01 R7, R10, R11.
    let fx = Fixture::seeded();
    let doc = json(&fx.check(&["entry", "list", "--json"], Success).stdout);
    let list = doc["entries"]
        .as_array()
        .expect("a list carries an entries array");
    assert_eq!(list.len(), 4);
    let entry = list
        .iter()
        .find(|entry| entry["id"] == "decisions-2")
        .expect("the JSON list includes decisions-2");
    assert_eq!(
        entry["topics"],
        serde_json::json!(["merge-policy", "release"])
    );
    assert_eq!(entry["content_from"]["role"], "assistant");
    assert!(
        entry["cite"]["message"].is_null(),
        "absent is null, not omitted"
    );
    assert!(entry["review_after"].is_null());

    let show = json(
        &fx.check(&["entry", "show", "decisions-2", "--json"], Success)
            .stdout,
    );
    assert!(show.is_object(), "one record is a JSON object");
    assert_eq!(
        show["content"],
        "squash-merge agent PRs;\nkeep merge commits for releases"
    );
    let pref = json(
        &fx.check(&["entry", "show", "preferences-1", "--json"], Success)
            .stdout,
    );
    assert_eq!(pref["review_after"], "2027-03-30");

    let session = json(
        &fx.check(&["session", "show", OPEN_SESSION, "--json"], Success)
            .stdout,
    );
    assert_eq!(session["on"], true);
    assert_eq!(session["due"], true);
    assert_eq!(
        session["next"],
        "- update the contributing guide\n- tell the release crew"
    );
    assert_eq!(session["terms"][0]["term"], "agent PR");
    assert_eq!(
        session["terms"][0]["said"],
        "by agent PR I mean any PR a crew opens"
    );

    let proposals = json(&fx.check(&["proposal", "list", "--json"], Success).stdout);
    let ids: Vec<&str> = proposals["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|proposal| proposal["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["p-1", "p-2"], "sorted by id, not file order");
    assert_eq!(proposals["proposals"][1]["settled_by"]["line"], 1);

    let tags = json(
        &fx.check(&["entry", "tag", "list", "--json"], Success)
            .stdout,
    );
    let tag = |name| {
        tags["tags"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tag| tag["name"] == name)
            .unwrap()
    };
    assert_eq!(tag("rituals")["configured"], false);
    assert_eq!(tag("preferences")["stale_after_days"], 180);
}

#[test]
fn search_lexical_contract_and_hidden_bm25_statistics_are_pinned() {
    // Pinned pre-paraphrase lexical contract (STD-01 R10, paraphrase-recall.md §2.4, §2.5, §7.4):
    // exact envelope and hit keys, plain/table columns, hidden-unit BM25 statistics invariance
    // across `--include-hidden`, and forgotten exclusion.
    use std::collections::BTreeSet;

    let fx = Fixture::seeded();
    let doc = json(
        &fx.check(&["search", "merge agent PRs", "--json"], Success)
            .stdout,
    );
    let envelope_keys: BTreeSet<&str> = doc
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let expected_envelope: BTreeSet<&str> =
        ["hits", "total", "truncated", "warnings", "weak_match"]
            .into_iter()
            .collect();
    assert_eq!(envelope_keys, expected_envelope);

    let hits = doc["hits"].as_array().unwrap();
    assert!(!hits.is_empty());
    let expected_hit: BTreeSet<&str> = [
        "kind",
        "cite",
        "id",
        "segment",
        "message",
        "other_matching_segments",
        "score",
        "term_coverage",
        "title",
        "snippet",
        "project",
        "topics",
        "author",
        "active",
        "updated",
        "status",
        "evidence",
        "as_of",
    ]
    .into_iter()
    .collect();
    for hit in hits {
        let hit_keys: BTreeSet<&str> = hit
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(hit_keys, expected_hit);
    }

    let plain = text(&fx.check(&["search", "merge agent PRs"], Success).stdout);
    assert!(
        plain.lines().all(|line| line.split('\t').count() == 6),
        "{plain}"
    );
    let table = text(
        &fx.check(&["search", "merge agent PRs", "--format", "table"], Success)
            .stdout,
    );
    assert!(table.contains("\nOpen one: scribe entry show "), "{table}");

    // Hidden units (`decisions-1` superseded, INACTIVE_SESSION) stay in BM25 statistics regardless
    // of `--include-hidden`, so `--include-hidden` reveals them without changing visible scores.
    let visible_out = fx.check(&["search", "merge commit", "--json"], Success);
    let visible_doc = json(&visible_out.stdout);
    let visible_cites: Vec<&str> = visible_doc["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["cite"].as_str().unwrap())
        .collect();
    assert!(!visible_cites.contains(&"decisions-1"), "{visible_cites:?}");
    assert!(
        !visible_cites
            .iter()
            .any(|cite| cite.contains(INACTIVE_SESSION)),
        "{visible_cites:?}"
    );
    assert!(
        text(&visible_out.stderr).contains("2 hidden record(s) also match"),
        "{}",
        text(&visible_out.stderr)
    );
    let visible_score = visible_doc["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["cite"] == "decisions-2")
        .unwrap()["score"]
        .as_f64()
        .unwrap();

    let all_out = fx.check(
        &["search", "merge commit", "--include-hidden", "--json"],
        Success,
    );
    let all_doc = json(&all_out.stdout);
    let all_hits = all_doc["hits"].as_array().unwrap();
    assert!(
        all_hits.iter().any(|hit| hit["cite"] == "decisions-1"),
        "{all_doc}"
    );
    assert!(
        all_hits.iter().any(|hit| hit["id"] == INACTIVE_SESSION),
        "{all_doc}"
    );
    assert!(
        !text(&all_out.stderr).contains("hidden record(s) also match"),
        "{}",
        text(&all_out.stderr)
    );
    let all_score = all_hits
        .iter()
        .find(|hit| hit["cite"] == "decisions-2")
        .unwrap()["score"]
        .as_f64()
        .unwrap();
    assert!(
        (visible_score - all_score).abs() < 1e-12,
        "{visible_score} vs {all_score}"
    );

    // Forgotten entries are excluded before scoring and never appear or count as hidden_matches.
    support::sql(
        &fx.root(),
        "UPDATE entries SET status = 'forgotten', content = '', said = '', quote = NULL \
         WHERE id = 'decisions-1';",
    );
    let after_forget = fx.check(&["search", "merge commit", "--json"], Success);
    assert!(
        text(&after_forget.stderr).contains("1 hidden record(s) also match"),
        "{}",
        text(&after_forget.stderr)
    );
    let after_forget_all = json(
        &fx.check(
            &["search", "merge commit", "--include-hidden", "--json"],
            Success,
        )
        .stdout,
    );
    let after_cites: Vec<&str> = after_forget_all["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["cite"].as_str().unwrap())
        .collect();
    assert!(!after_cites.contains(&"decisions-1"), "{after_cites:?}");
    assert!(
        after_forget_all["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["id"] == INACTIVE_SESSION),
        "{after_forget_all}"
    );

    // Forgotten tombstones stay out of BM25 statistics: the same corpus
    // with the tombstone present and with its row deleted yields identical
    // visible scores. Admitting the tombstone to `bm25_units` changes N
    // and avgdl without changing hits, so only this comparison fails.
    let scores_of = |doc: &serde_json::Value| -> Vec<(String, f64)> {
        doc["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| {
                (
                    hit["cite"].as_str().unwrap().to_owned(),
                    hit["score"].as_f64().unwrap(),
                )
            })
            .collect()
    };
    let after_doc = json(&after_forget.stdout);
    let after_scores = scores_of(&after_doc);
    let after_all_scores = scores_of(&after_forget_all);
    support::sql(&fx.root(), "DELETE FROM entries WHERE id = 'decisions-1';");
    let deleted_out = fx.check(&["search", "merge commit", "--json"], Success);
    assert!(
        text(&deleted_out.stderr).contains("1 hidden record(s) also match"),
        "{}",
        text(&deleted_out.stderr)
    );
    let deleted_doc = json(&deleted_out.stdout);
    let deleted_scores = scores_of(&deleted_doc);
    assert_eq!(
        after_scores.len(),
        deleted_scores.len(),
        "{after_scores:?} vs {deleted_scores:?}"
    );
    for ((after_cite, after_score), (deleted_cite, deleted_score)) in
        after_scores.iter().zip(deleted_scores.iter())
    {
        assert_eq!(after_cite, deleted_cite);
        assert!(
            (after_score - deleted_score).abs() < 1e-12,
            "{after_cite}: {after_score} vs {deleted_score}"
        );
    }
    let deleted_all_doc = json(
        &fx.check(
            &["search", "merge commit", "--include-hidden", "--json"],
            Success,
        )
        .stdout,
    );
    let deleted_all_scores = scores_of(&deleted_all_doc);
    assert_eq!(
        after_all_scores.len(),
        deleted_all_scores.len(),
        "{after_all_scores:?} vs {deleted_all_scores:?}"
    );
    for ((after_cite, after_score), (deleted_cite, deleted_score)) in
        after_all_scores.iter().zip(deleted_all_scores.iter())
    {
        assert_eq!(after_cite, deleted_cite);
        assert!(
            (after_score - deleted_score).abs() < 1e-12,
            "{after_cite}: {after_score} vs {deleted_score}"
        );
    }
}

#[test]
fn the_format_environment_variable_applies_and_a_bad_value_falls_back() {
    // STD-01 R8.
    let fx = Fixture::seeded();
    assert!(
        text(&environment(&fx, &["entry", "list"], &[("SCRIBE_FORMAT", Some("json"))]).stdout)
            .starts_with('{')
    );

    let out = environment(&fx, &["entry", "list"], &[("SCRIBE_FORMAT", Some("yaml"))]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        text(&out.stdout).lines().count(),
        4,
        "falls back to the piped form"
    );

    assert!(
        text(
            &environment(
                &fx,
                &["entry", "list", "--format", "table"],
                &[("SCRIBE_FORMAT", Some("json"))]
            )
            .stdout
        )
        .starts_with("ID"),
        "the flag wins"
    );
}

#[test]
fn a_missing_record_fails_with_exit_one_and_says_how_to_find_ids() {
    // STD-01 R19, R20, R21.
    let fx = Fixture::seeded();
    for (args, start, hint) in [
        (
            &["entry", "show", "decisions-7"][..],
            "error: no entry decisions-7",
            "entry list",
        ),
        (
            &["session", "show", "absent-session"][..],
            "error: no session record absent-session",
            "session list",
        ),
    ] {
        let out = fx.check(args, Capture);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(out.stdout.is_empty());
        let stderr = text(&out.stderr);
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        assert!(stderr.starts_with(start), "got {stderr:?}");
        assert!(stderr.contains(hint), "says how to find ids: {stderr}");
    }
}

#[test]
fn a_missing_entry_names_the_store_its_entries_live_in() {
    // STD-02 R26: a not-found error names the place searched. The fixture's
    // entries have moved into scribe.db, so `entries/` is never read.
    for args in [
        &["entry", "show", "decisions-7"][..],
        &["entry", "show", "zzzz"][..],
    ] {
        let fx = Fixture::seeded();
        let out = fx.check(args, Capture);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let stderr = text(&out.stderr);
        let searched = format!("under {}", fx.root().join("scribe.db").display());
        assert!(stderr.contains(&searched), "names scribe.db: {stderr}");
        let unused = format!("under {}", fx.root().join("entries").display());
        assert!(!stderr.contains(&unused), "not the unused dir: {stderr}");
    }
}

#[test]
fn a_missing_session_names_the_store_its_sessions_live_in() {
    // STD-02 R26: a not-found error names the place searched. The fixture's
    // sessions have moved into scribe.db, so `sessions/` is never read.
    let fx = Fixture::seeded();
    let out = fx.check(&["session", "show", "absent-session"], Capture);
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    let searched = format!("under {}", fx.root().join("scribe.db").display());
    assert!(stderr.contains(&searched), "names scribe.db: {stderr}");
    let unused = format!("under {}", fx.root().join("sessions").display());
    assert!(!stderr.contains(&unused), "not the unused dir: {stderr}");
}

#[test]
fn in_json_mode_an_error_is_one_json_object_on_stderr() {
    let fx = Fixture::new();
    let out = fx.check(&["entry", "show", "decisions-7", "--json"], Code(1));
    assert!(out.stdout.is_empty());
    let err = json(&out.stderr);
    assert_eq!(err["code"], "entry_not_found");
    assert!(err["error"].as_str().unwrap().contains("decisions-7"));
    let out = fx.check(&["session", "show", "s-9-missing", "--json"], Capture);
    assert_eq!(json(&out.stderr)["code"], "session_not_found");
}

#[test]
fn usage_errors_exit_two() {
    // STD-01 R20: bad flag, unknown subcommand, invalid value.
    let fx = Fixture::new();
    for args in [
        &["entry", "list", "--bogus"][..],
        &["entry", "frobnicate"],
        &["entry", "show", "7"],
        &["entry", "show", "decisions-07"],
        &["entry", "show", "Decisions-1"],
        &["entry", "list", "--status", "deleted"],
        &["entry", "list", "--tag", "Not A Tag"],
        &["entry", "list", "--topic", "CI"],
        &["entry", "list", "--project", "two words"],
        &["entry", "list", "--limit", "0"],
        &["session", "show", "../escape"],
        &["session", "show", ".hidden"],
        &["proposal", "list", "--limit", "3"],
        &["note", "list"],
        &["--json", "entry", "list", "--format", "table"],
        &["entry"],
        &["entry", "tag"],
        &["tag"],
    ] {
        let out = fx.check(args, Capture);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "{args:?} wrote to stdout");
    }
}

#[test]
fn a_usage_error_in_json_mode_is_a_json_object() {
    let fx = Fixture::new();
    let out = fx.check(&["--json", "entry", "list", "--bogus"], Code(2));
    assert_eq!(json(&out.stderr)["code"], "usage_error");
}

#[test]
fn a_json_error_for_a_group_without_a_subcommand_says_what_is_missing() {
    let fx = Fixture::new();
    let out = fx.check(&["--json", "entry"], Capture);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let error = json(&out.stderr);
    assert_eq!(error["code"], "usage_error");
    let message = error["error"].as_str().unwrap();
    assert!(message.contains("requires a subcommand"), "{message}");
    assert!(message.contains("entry"), "{message}");
}

#[test]
fn a_closed_stdout_ends_the_process_quietly_with_exit_zero() {
    // STD-01 R13: `scribe entry list | head -1`. The store holds far more
    // than a pipe buffer, so the binary is still writing when the reader goes.
    let fx = Fixture::new();
    support::write_entries(&fx.root(), 3000);
    let (first, out) = fx.check(&["entry", "list"], subject::CloseReader);
    assert!(first.starts_with("preferences-"), "{first}");
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty(), "stderr: {}", text(&out.stderr));
}

#[test]
fn hidden_command_paths_name_the_replacement_and_keep_json_readable() {
    let fx = Fixture::new();
    for (args, replacement) in [
        (["mark", "list"], "scribe entry mark"),
        (["summaries", "off"], "scribe summary"),
    ] {
        let out = fx.cmd(&[args[0], args[1], "--json"]).output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(text(&out.stderr).contains(replacement));
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap();
    }
}

#[test]
fn completions_prints_a_script_for_each_shell_without_a_store() {
    // `scribe completions <shell>` prints a script from scribe's own clap
    // tree, needs no store or root, and is not audited. The scripts are
    // checked, never golden (ORB-38090).
    let fx = Fixture::new();
    for shell in ["bash", "zsh", "fish"] {
        let out = fx.check(&["completions", shell], Success);
        let script = text(&out.stdout);
        assert!(!script.is_empty(), "{shell}: empty script");
        assert!(script.contains("scribe"), "{shell}: names scribe");
        for name in ["summary", "run", "mark"] {
            assert!(script.contains(name), "{shell}: missing {name}");
        }
        assert!(
            out.stderr.is_empty(),
            "{shell}: stderr: {}",
            text(&out.stderr)
        );
    }
    assert!(!fx.root().exists(), "completions creates no store");
}

#[test]
fn completions_enforces_the_json_and_format_conflict_and_allows_redundant_json() {
    let fx = Fixture::new();
    for conflicting in [
        &["completions", "zsh", "--json", "--format", "table"][..],
        &["completions", "bash", "--json", "--format", "auto"][..],
        &["--json", "completions", "fish", "--format", "table"][..],
    ] {
        let out = fx.check(conflicting, Code(2));
        assert!(out.stdout.is_empty(), "{conflicting:?}");
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("--json cannot be used with a --format other than json"),
            "{conflicting:?}: {stderr}"
        );
    }
    let out = fx.check(
        &["--format", "table", "completions", "zsh", "--json"],
        Code(2),
    );
    assert!(out.stdout.is_empty());
    let error = json(&out.stderr);
    assert_eq!(error["code"], "usage_error");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("--json cannot be used with a --format other than json"),
        "{error}"
    );
    for allowed in [
        &["completions", "zsh", "--json", "--format", "json"][..],
        &["completions", "zsh", "--json"][..],
    ] {
        let out = fx.check(allowed, Success);
        assert!(text(&out.stdout).contains("scribe"), "{allowed:?}");
        assert!(out.stderr.is_empty(), "{allowed:?}: {}", text(&out.stderr));
    }
    assert!(!fx.root().exists(), "completions creates no store");
}

#[cfg(target_os = "linux")]
#[test]
fn completions_output_error_respects_json_and_format_selection() {
    use std::fs::OpenOptions;
    use std::process::Stdio;

    let fx = Fixture::new();
    let run_with_full_stdout = |args: &[&str], env_format: Option<&str>| {
        let full = OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("open /dev/full");
        let mut cmd = fx.cmd(args);
        if let Some(format) = env_format {
            cmd.env("SCRIBE_FORMAT", format);
        }
        let child = support::ChildGuard::new(
            cmd.stdout(Stdio::from(full))
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn completions with /dev/full stdout"),
        );
        child.finish()
    };

    let out = run_with_full_stdout(&["completions", "zsh", "--json"], None);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let error = json(&out.stderr);
    assert_eq!(error["code"], "output_error");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("cannot write output"),
        "{error}"
    );

    let out = run_with_full_stdout(&["completions", "zsh", "--format", "table"], Some("json"));
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    assert!(stderr.starts_with("error: cannot write output"), "{stderr}");
}

include!("cli/store_access.rs");

/// One release after the move, the old spelling answers the same and says
/// what to type instead.
#[test]
fn the_old_tag_command_answers_the_same_and_names_the_new_one() {
    let fx = Fixture::seeded();
    for rest in [&["list", "--json"][..], &["show", "preferences", "--json"]] {
        let old = fx.check(&[&["tag"], rest].concat(), Success);
        let new = fx.check(&[&["entry", "tag"], rest].concat(), Success);
        assert_eq!(old.stdout, new.stdout, "{rest:?}");
        assert!(new.stderr.is_empty(), "{}", support::text(&new.stderr));
        let warning = support::text(&old.stderr);
        assert!(warning.contains("use 'scribe entry tag'"), "{warning}");
    }
}
