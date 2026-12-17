//! Direct agent writes through the built binary, isolated from host state.
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "agent_write/record.rs"]
mod record;
#[path = "support/agent_write.rs"]
mod subject;
mod support;

use scribe_core::ProposalVerbs;

use crate::support::command::Exit::Code;
use crate::support::command::Input::Cli;
use subject::*;
use support::command::Exit::{Capture, Success};
use support::{Fixture, text};

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).unwrap()
}

#[test]
fn agent_entry_verbs_record_authors_redact_and_audit_only_changes() {
    let fx = Fixture::new();
    let added = json(
        &fx.check(
            &[
                "add",
                "--tag",
                "pref",
                "--author",
                "opus",
                "agent note ghp_abcdefghijklmnop",
                "--json",
            ],
            Success,
        )
        .stdout,
    );
    assert_eq!(
        added["author"],
        serde_json::json!({"kind":"agent","name":"opus"})
    );
    assert_eq!(added["cite"], serde_json::Value::Null);
    assert_eq!(added["said"], "");
    assert_eq!(added["content_from"]["kind"], "agent");
    assert!(!added["content"].as_str().unwrap().contains("ghp_"));
    let update = [
        "entry",
        "update",
        "preferences-1",
        "--author",
        "opus",
        "--content",
        "new content",
        "--add-topic",
        "api",
        "--add-related",
        "repo:scribe",
        "--json",
    ];
    let updated = json(&fx.check(Cli(&update), Success).stdout);
    assert_eq!(updated["author"], added["author"]);
    assert_eq!(updated["updated_by"]["name"], "opus");
    let audit = support::audit_text(&fx.root());
    let noop = fx.check(Cli(&update), Success);
    assert_eq!(json(&noop.stdout), updated);
    assert_eq!(text(&noop.stderr).trim(), "nothing changed");
    assert_eq!(support::audit_text(&fx.root()), audit);
    let retired = json(
        &fx.check(
            &[
                "retire",
                "preferences-1",
                "--author",
                "opus",
                "--reason",
                "obsolete",
                "--json",
            ],
            Success,
        )
        .stdout,
    );
    assert_eq!(retired["status"], "retired");
    assert_eq!(retired["retirement_reason"], "obsolete");
    let lines = support::audit_text(&fx.root());
    assert_eq!(lines.lines().count(), 3);
    assert!(!lines.contains("obsolete"));
    assert!(!lines.contains("new content"));
}

#[test]
fn entry_add_refuses_a_statement_an_active_entry_already_covers() {
    let fx = Fixture::new();
    fx.config(support::IDEA_CATCHER);
    let statement = "use rg in scripts today";
    let add = |tag: &str, project: Option<&str>, words: &str, as_json: bool| {
        let mut args = vec!["entry", "add", "--tag", tag, "--author", "opus"];
        if let Some(project) = project {
            args.extend(["--project", project]);
        }
        if as_json {
            args.push("--json");
        }
        args.push(words);
        fx.check(Cli(&args), Capture)
    };
    let added = json(&add("pref", None, statement, true).stdout);
    assert_eq!(added["id"], "preferences-1");

    let plain = add("preferences", None, statement, false);
    assert_eq!(plain.status.code(), Some(1));
    assert_eq!(
        text(&plain.stderr).trim(),
        "error: already covered by preferences-1; nothing written"
    );
    let json_out = fx.check(
        &[
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            statement,
            "--json",
        ],
        Code(1),
    );
    let err = json(&json_out.stderr);
    assert_eq!(err["code"], "already_covered");
    assert_eq!(
        err["error"],
        "already covered by preferences-1; nothing written"
    );
    let audit = support::audit_text(&fx.root());
    let refusal = audit.lines().last().unwrap();
    assert!(refusal.contains("already_covered"), "{refusal}");
    assert!(
        !refusal.contains(statement),
        "the audit line carries the code, not the statement: {refusal}"
    );
    assert_eq!(
        json(&fx.check(&["list", "--json"], Success).stdout)["total"],
        1
    );

    assert_eq!(add("idea", None, statement, false).status.code(), Some(0));
    assert_eq!(
        add("preferences", Some("scribe"), statement, false)
            .status
            .code(),
        Some(0),
        "a different project is not the same entry"
    );

    fx.check(
        &[
            "retire",
            "preferences-1",
            "--author",
            "opus",
            "--reason",
            "replaced",
        ],
        Success,
    );
    let rewritten = json(&add("preferences", None, statement, true).stdout);
    assert_eq!(rewritten["id"], "preferences-3");
    let newer = json(&add("preferences", None, "keep merge commits for releases", true).stdout);
    assert_eq!(newer["id"], "preferences-4");
    fx.check(
        Cli(&[
            "proposal",
            "add",
            "--kind",
            "supersedes",
            "--older",
            "preferences-3",
            "--newer",
            "preferences-4",
            "--reason",
            "replacement",
            "--author",
            "opus",
        ]),
        Success,
    );
    fx.check(
        Cli(&["proposal", "settle", "p-1", "--approve", "--author", "opus"]),
        Success,
    );
    let after = json(&add("preferences", None, statement, true).stdout);
    assert_eq!(after["id"], "preferences-5");
    assert_eq!(
        json(
            &fx.check(&["show", "preferences-3", "--json"], Success)
                .stdout
        )["status"],
        "superseded"
    );
}

#[test]
fn daniel_guards_preserve_records_but_allow_metadata_and_open_proposals() {
    let fx = Fixture::seeded();
    let config = fx.root().join("config.toml");
    let text = std::fs::read_to_string(&config)
        .unwrap()
        .replace("env = [\"GITHUB_TOKEN\"]", "env = []");
    std::fs::write(config, text).unwrap();
    let before = support::exported(&fx.root(), "entries/decisions/decisions-2.md").unwrap();
    for args in [
        vec![
            "entry",
            "update",
            "decisions-2",
            "--content",
            "rewritten",
            "--author",
            "opus",
            "--json",
        ],
        vec![
            "entry",
            "retire",
            "decisions-2",
            "--reason",
            "obsolete",
            "--author",
            "opus",
            "--json",
        ],
    ] {
        let out = fx.check(Cli(&args), Code(1));
        assert_eq!(json(&out.stderr)["code"], "user_only");
        assert_eq!(
            support::exported(&fx.root(), "entries/decisions/decisions-2.md").unwrap(),
            before
        );
    }
    let payload = json(
        &fx.check(
            Cli(&[
                "proposal",
                "add",
                "--kind",
                "stale",
                "--older",
                "decisions-2",
                "--reason",
                "review needed",
                "--author",
                "opus",
                "--json",
            ]),
            Success,
        )
        .stdout,
    );
    let id = payload["id"].as_str().unwrap();
    for action in ["--approve", "--reject"] {
        let before = support::exported(&fx.root(), "proposals.json").unwrap();
        let out = fx.check(
            Cli(&[
                "proposal", "settle", id, action, "--author", "opus", "--json",
            ]),
            Capture,
        );
        assert_eq!(json(&out.stderr)["code"], "user_only");
        assert_eq!(
            support::exported(&fx.root(), "proposals.json").unwrap(),
            before
        );
    }
    let updated = json(
        &fx.check(
            &[
                "update",
                "decisions-2",
                "--author",
                "opus",
                "--add-topic",
                "api",
                "--json",
            ],
            Success,
        )
        .stdout,
    );
    assert_eq!(updated["author"]["kind"], "user");
    assert_eq!(updated["updated_by"]["kind"], "agent");
    assert!(
        updated["topics"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("api"))
    );
}

#[test]
fn proposals_update_settle_and_replay_with_agent_authorship() {
    let fx = Fixture::new();
    for content in ["old note", "new note"] {
        fx.check(
            &["add", "--tag", "preferences", "--author", "opus", content],
            Success,
        );
    }
    let payload = json(
        &fx.check(
            Cli(&[
                "proposal",
                "add",
                "--kind",
                "supersedes",
                "--older",
                "preferences-1",
                "--newer",
                "preferences-2",
                "--reason",
                "replacement",
                "--author",
                "opus",
                "--json",
            ]),
            Success,
        )
        .stdout,
    );
    assert_eq!(payload["author"]["kind"], "agent");
    let updated = json(
        &fx.check(
            Cli(&[
                "proposal",
                "update",
                "p-1",
                "--author",
                "opus",
                "--reason",
                "better explanation",
                "--json",
            ]),
            Success,
        )
        .stdout,
    );
    assert_eq!(updated["reason"], "better explanation");
    assert_eq!(updated["author"]["name"], "opus");
    assert_eq!(updated["updated_by"]["name"], "opus");
    let args = [
        "proposal",
        "settle",
        "p-1",
        "--approve",
        "--author",
        "sonnet",
        "--reason",
        "accepted",
        "--json",
    ];
    let settled = json(&fx.check(Cli(&args), Success).stdout);
    assert_eq!(
        settled["settled_author"],
        serde_json::json!({"kind":"agent","name":"sonnet"})
    );
    assert_eq!(settled["settled_by"], serde_json::Value::Null);
    assert_eq!(settled["updated_by"]["name"], "sonnet");
    let entry = json(
        &fx.check(&["show", "preferences-1", "--json"], Success)
            .stdout,
    );
    assert_eq!(entry["status"], "superseded");
    assert_eq!(entry["superseded_by"], "preferences-2");
    let before = support::snapshot(&fx.root())
        .into_iter()
        .filter(|(path, _, _)| !path.ends_with(".lock"))
        .collect::<Vec<_>>();
    let replay = fx.check(Cli(&args), Success);
    assert_eq!(json(&replay.stdout), settled);
    assert_eq!(
        support::snapshot(&fx.root())
            .into_iter()
            .filter(|(path, _, _)| !path.ends_with(".lock"))
            .collect::<Vec<_>>(),
        before
    );
}

#[test]
fn store_tags_merge_and_config_wins_without_writing_on_reads() {
    let fx = Fixture::new();
    let tag = json(
        &fx.check(
            Cli(&[
                "tag",
                "add",
                "notes",
                "--author",
                "opus",
                "--description",
                "Agent notes",
                "--alias",
                "note",
                "--json",
            ]),
            Success,
        )
        .stdout,
    );
    assert_eq!(tag["author"]["kind"], "agent");
    assert!(
        support::exported(&fx.root(), "tags.json")
            .unwrap()
            .contains("notes")
    );
    fx.check(
        Cli(&[
            "tag",
            "update",
            "notes",
            "--author",
            "astra",
            "--description",
            "Updated notes",
            "--add-alias",
            "memo",
            "--stale-after-days",
            "30",
        ]),
        Success,
    );
    let added = json(
        &fx.check(
            &[
                "add",
                "--tag",
                "memo",
                "--author",
                "opus",
                "remember this",
                "--json",
            ],
            Success,
        )
        .stdout,
    );
    assert_eq!(added["tag"], "notes");
    for name in ["preferences", "pref", "note"] {
        let out = fx.check(
            Cli(&[
                "tag",
                "add",
                name,
                "--author",
                "opus",
                "--description",
                "conflict",
                "--json",
            ]),
            Capture,
        );
        assert_eq!(json(&out.stderr)["code"], "tag_conflict");
    }
    let out = fx.check(
        Cli(&[
            "tag",
            "update",
            "preferences",
            "--author",
            "opus",
            "--description",
            "no",
            "--json",
        ]),
        Capture,
    );
    assert_eq!(json(&out.stderr)["code"], "tag_configured");
    let config = fx.root().join("config.toml");
    std::fs::write(&config, "[tags.other]\naliases = [\"memo\"]\n").unwrap();
    support::make_private(&config);
    let before = support::snapshot(&fx.root());
    let out = fx.check(Cli(&["tag", "list", "--json"]), Success);
    assert!(text(&out.stderr).contains("shadowed"));
    let tags = json(&out.stdout);
    let source = |name: &str| {
        tags["tags"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tag| tag["name"] == name)
            .map(|tag| tag["source"].clone())
            .unwrap()
    };
    assert_eq!(source("notes"), "store");
    assert_eq!(source("other"), "config");
    assert_eq!(support::snapshot(&fx.root()), before);
}

#[test]
fn all_agent_verbs_require_author_and_ambiguous_prefixes_exit_two() {
    let fx = Fixture::new();
    for args in [
        vec!["entry", "add", "--tag", "preferences", "content"],
        vec!["entry", "update", "preferences-1", "--content", "new"],
        vec!["entry", "retire", "preferences-1", "--reason", "old"],
        vec!["tag", "add", "notes", "--description", "notes"],
        vec!["tag", "update", "notes", "--description", "new"],
        vec![
            "proposal",
            "add",
            "--kind",
            "stale",
            "--older",
            "preferences-1",
            "--reason",
            "old",
        ],
        vec!["proposal", "update", "p-1", "--reason", "new"],
        vec!["proposal", "settle", "p-1", "--approve"],
    ] {
        assert_eq!(
            fx.check(Cli(&args), Capture).status.code(),
            Some(2),
            "{args:?}"
        );
    }
    assert_eq!(
        json(&fx.check(&["show", "7", "--json"], Capture).stderr)["code"],
        "usage_error"
    );
    assert!(!fx.root().exists());
    for content in ["one", "two"] {
        fx.check(
            &["add", "--tag", "preferences", "--author", "opus", content],
            Success,
        );
    }
    let out = fx.check(
        &[
            "update",
            "prefe",
            "--author",
            "opus",
            "--content",
            "new",
            "--json",
        ],
        Code(2),
    );
    assert_eq!(json(&out.stderr)["code"], "id_ambiguous");
}

#[test]
fn a_single_write_stays_audited_when_post_commit_archive_cleanup_fails() {
    use scribe_core::app::tag::{Command, TagAddInput, exec};
    use scribe_core::composition::Context;
    use scribe_core::testing::db::CRASH_BEFORE_REMOVAL;

    let fx = Fixture::new();
    // The first write imports this archive and removes it after its commit;
    // the injected failure makes that removal fail once.
    fx.create_private_dir_all(&fx.root().join("pre-sqlite-fixture"));
    let file = fx.root().join("pre-sqlite-fixture/old.txt");
    std::fs::write(&file, "archive").unwrap();
    support::make_private(&file);
    let ctx = Context::at(fx.root(), None);
    let add = || {
        Command::Add(TagAddInput {
            name: "finding".parse().unwrap(),
            aliases: Vec::new(),
            description: "Staged for the cleanup-failure check.".to_owned(),
            stale_after_days: None,
            author: "opus".parse().unwrap(),
        })
    };

    CRASH_BEFORE_REMOVAL.with(|flag| flag.set(true));
    let failed = exec(&ctx, add()).err().unwrap();
    assert_eq!(failed.code(), "io_error");

    // The tag committed before the cleanup failed, so a retry finds it.
    let retry = exec(&ctx, add()).err().unwrap();
    assert_eq!(retry.code(), "tag_conflict");

    // The committed add is audited as a success, not as the cleanup failure.
    let records = support::audit_lines(&fx.root());
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(records[0]["command"], "tag add");
    assert_eq!(records[0]["status"], "success");
    assert_eq!(records[0]["target"], "finding");
    assert_eq!(records[1]["command"], "tag add");
    assert_eq!(records[1]["status"], "failure");
    assert_eq!(records[1]["error_code"], "tag_conflict");
}

include!("agent_write/proposal.rs");

include!("agent_write/authorship_and_finding.rs");

#[test]
fn supersede_links_agent_entries_and_refuses_bad_replacements() {
    for retire_first in [false, true] {
        let fx = Fixture::new();
        for content in [
            "The old distinctive policy",
            "The revised distinctive policy",
        ] {
            fx.check(
                &["add", "--tag", "pref", "--author", "opus", content],
                Success,
            );
        }
        if retire_first {
            fx.check(
                &[
                    "retire",
                    "preferences-1",
                    "--author",
                    "opus",
                    "--reason",
                    "old",
                ],
                Success,
            );
        }
        let out = fx.check(
            &[
                "supersede",
                "preferences-1",
                "--by",
                "preferences-2",
                "--author",
                "opus",
                "--reason",
                "revised",
                "--json",
            ],
            Success,
        );
        let entry = json(&out.stdout);
        assert_eq!(entry["status"], "superseded");
        assert_eq!(entry["superseded_by"], "preferences-2");
        assert!(support::audit_text(&fx.root()).contains("entry supersede"));
        let active = json(
            &fx.check(&["list", "--status", "active", "--json"], Success)
                .stdout,
        );
        assert!(!active.to_string().contains("preferences-1"));
        let search = fx.check(Cli(&["search", "distinctive", "--json"]), Success);
        assert!(!text(&search.stdout).contains("preferences-1"));
        let same = fx.check(
            &[
                "supersede",
                "preferences-2",
                "--by",
                "preferences-2",
                "--author",
                "opus",
                "--reason",
                "same",
            ],
            Code(1),
        );
        assert!(text(&same.stderr).contains("must differ"));
        let inactive = fx.check(
            &[
                "supersede",
                "preferences-2",
                "--by",
                "preferences-1",
                "--author",
                "opus",
                "--reason",
                "inactive",
            ],
            Code(1),
        );
        assert!(text(&inactive.stderr).contains("must be active"));
    }
}

#[test]
fn supersede_user_decision_refuses_agent_replacements_but_allows_user_replacement() {
    let fx = Fixture::new();
    let session_id = "8dc9df2b-5808-47cf-8be4-190c9c6e0711";
    let transcript_dir = fx.home().join(".claude/projects/-work-scribe");
    fx.create_private_dir_all(&transcript_dir);
    let transcript_path = transcript_dir.join(format!("{session_id}.jsonl"));
    let transcript: String = ["Use the stable API", "Use the versioned API"]
        .iter()
        .enumerate()
        .map(|(index, words)| {
            format!(
                "{}\n",
                serde_json::json!({
                    "type": "user", "uuid": format!("test-{index}"),
                    "cwd": "/work/scribe", "timestamp": "2026-11-10T01:00:00Z",
                    "sessionId": session_id, "entrypoint": "cli",
                    "message": {"role": "user", "content": words}
                })
            )
        })
        .collect();
    std::fs::write(&transcript_path, transcript).unwrap();
    support::make_private(&transcript_path);
    let session = format!("session:{session_id}");
    let add_decision = |args: &[&str]| {
        fx.check(
            &[
                &["add", "--tag", "decision", "--author", "opus", "--json"][..],
                args,
            ]
            .concat(),
            Capture,
        )
    };
    let add_user_decision = |quote: &str, content: &str| {
        add_decision(&[
            "--decided-by",
            "user",
            "--quote",
            quote,
            "--related",
            &session,
            "--related",
            "task:ORB-42",
            content,
        ])
    };
    let older = add_user_decision("Use the stable API", "Keep the stable API");
    assert!(older.status.success(), "{older:?}");
    let older = json(&older.stdout);
    let older_id = older["id"].as_str().unwrap();
    assert_eq!(older["author"]["kind"], "agent");
    assert_eq!(older["decision"]["decided_by"], "user");

    let agent_decision = add_decision(&[
        "--decided-by",
        "0-chief",
        "--rationale",
        "Preserve compatibility",
        "--related",
        "repo:scribe",
        "Keep the stable API",
    ]);
    assert!(agent_decision.status.success(), "{agent_decision:?}");
    let agent_decision = json(&agent_decision.stdout);

    let assert_refused = |newer_id: &str| {
        let refused = fx.check(
            &[
                "supersede",
                older_id,
                "--by",
                newer_id,
                "--author",
                "opus",
                "--reason",
                "replace the old decision",
                "--json",
            ],
            Code(1),
        );
        assert_eq!(json(&refused.stderr)["code"], "supersede_user_decision");
    };
    assert_refused(agent_decision["id"].as_str().unwrap());

    fx.check(
        &[
            "add",
            "--tag",
            "pref",
            "--author",
            "opus",
            "Use the versioned API",
        ],
        Success,
    );
    assert_refused("preferences-1");
    let still_active = json(&fx.check(&["show", older_id, "--json"], Success).stdout);
    assert_eq!(still_active["status"], "active");
    assert_eq!(still_active["superseded_by"], serde_json::Value::Null);

    let user_replacement = add_user_decision("Use the versioned API", "Use the versioned API");
    assert!(user_replacement.status.success(), "{user_replacement:?}");
    let user_replacement = json(&user_replacement.stdout);
    let replaced = json(
        &fx.check(
            &[
                "supersede",
                older_id,
                "--by",
                user_replacement["id"].as_str().unwrap(),
                "--author",
                "opus",
                "--reason",
                "the user chose the replacement",
                "--json",
            ],
            Success,
        )
        .stdout,
    );
    assert_eq!(replaced["status"], "superseded");
    assert_eq!(replaced["superseded_by"], user_replacement["id"]);
}

#[test]
fn supersede_user_entry_opens_a_proposal() {
    let fx = Fixture::seeded();
    let config = fx.root().join("config.toml");
    let config_text = std::fs::read_to_string(&config)
        .unwrap()
        .replace("env = [\"GITHUB_TOKEN\"]", "env = []");
    std::fs::write(config, config_text).unwrap();
    let before = support::exported(&fx.root(), "entries/decisions/decisions-2.md").unwrap();
    fx.check(
        &[
            "add",
            "--tag",
            "pref",
            "--author",
            "opus",
            "replacement policy",
        ],
        Success,
    );
    let proposal = json(
        &fx.check(
            &[
                "supersede",
                "decisions-2",
                "--by",
                "preferences-1",
                "--author",
                "opus",
                "--reason",
                "replaced",
                "--json",
            ],
            Success,
        )
        .stdout,
    );
    assert_eq!(proposal["kind"], "supersedes");
    assert_eq!(proposal["older"], "decisions-2");
    assert_eq!(proposal["newer"], "preferences-1");
    assert_eq!(
        support::exported(&fx.root(), "entries/decisions/decisions-2.md").unwrap(),
        before
    );
}
