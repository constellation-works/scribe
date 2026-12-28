//! `transcript list` and `transcript show` through the built binary
//! (2_design.md §5.8): a read-only store, and `session catalog` refusing
//! a transcript that is not there.
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/transcript.rs"]
mod subject;
mod support;

use serde_json::json;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::support::command::Exit::Code;
use crate::support::command::Input::Cli;
use crate::support::command::{Json, Text};
use support::Fixture;
use support::command::Exit::Success;

const SESSION: &str = "c0ffee00-1111-4222-8333-444455556666";

const ANTIGRAVITY_REFUSAL_MARKER: &str = "antigravity is a transcript-only provider";

/// The backtick quote that starts at the runtime refusal, with wrapped lines
/// joined the way stderr prints one line.
fn quoted_antigravity_refusal(skill: &str) -> String {
    let start = skill
        .find(ANTIGRAVITY_REFUSAL_MARKER)
        .unwrap_or_else(|| panic!("capture-controls does not quote {ANTIGRAVITY_REFUSAL_MARKER}"));
    let quoted = &skill[start..];
    let end = quoted
        .find('`')
        .expect("the Antigravity refusal quote is closed");
    quoted[..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn reported_antigravity_refusal(stderr: &str) -> String {
    let line = stderr
        .lines()
        .find(|line| line.contains(ANTIGRAVITY_REFUSAL_MARKER))
        .unwrap_or_else(|| panic!("stderr does not report the Antigravity refusal: {stderr}"));
    line.trim()
        .strip_prefix("error: ")
        .unwrap_or_else(|| line.trim())
        .to_owned()
}

fn assert_capture_controls_quote_runtime(runtime: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for relative in [
        "skills/scribe/references/capture-controls.md",
        "plugin/claude-code/skills/scribe/references/capture-controls.md",
        "plugin/codex/skills/scribe/references/capture-controls.md",
        "plugin/antigravity/skills/scribe/references/capture-controls.md",
    ] {
        let path = root.join(relative);
        let skill = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {relative}: {error}"));
        assert_eq!(
            quoted_antigravity_refusal(&skill),
            runtime,
            "{relative} must quote the runtime refusal"
        );
    }
}

#[test]
fn list_and_show_read_a_read_only_root_and_a_missing_catalog_is_not_found() {
    let fx = Fixture::new();
    let root = fx.root();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = root.join("config.toml");
    std::fs::write(
        &config,
        "[projects.orbit]\npaths = [\"codebases/orbit\"]\n\n[projects.scribe]\npaths = [\"codebases/scribe\"]\n",
    )
    .unwrap();
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
    let project = fx.home().join(".claude/projects/-work");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join(format!("{SESSION}.jsonl")),
        format!(
            "{}\n",
            json!({
                "type": "user",
                "uuid": "u-1",
                "timestamp": "2026-10-15T10:00:00Z",
                "cwd": "/work/constellation",
                "message": {
                    "role": "user",
                    "content": "Look at codebases/orbit and codebases/orbit/src.",
                }
            })
        ),
    )
    .unwrap();
    support::make_private(&project.join(format!("{SESSION}.jsonl")));

    let before = support::snapshot(&root);
    // Owner read-only: the store refuses group and other bits (STD-05 R9).
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
    let listed = fx.check(
        &[
            "list",
            "--since",
            "2026-10-01",
            "--min-turns",
            "1",
            "--json",
        ],
        Success,
    );
    let shown = fx.check(&["show", "c0ff", "--json"], Success);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(support::snapshot(&root), before, "a read writes nothing");

    let list = serde_json::from_slice::<serde_json::Value>(&listed.stdout).unwrap();
    assert_eq!(list["transcripts"][0]["session"], SESSION);
    assert_eq!(list["transcripts"][0]["project"], "orbit");
    assert_eq!(list["transcripts"][0]["project_mentions"]["orbit"], 2);
    assert_eq!(list["transcripts"][0]["user_turns"], 1);
    assert!(list["transcripts"][0].get("user_first_turns").is_none());

    let show = serde_json::from_slice::<serde_json::Value>(&shown.stdout).unwrap();
    assert_eq!(show["user_first_turns"].as_array().unwrap().len(), 1);

    let missing = fx.check(
        Cli(&[
            "session",
            "catalog",
            "no-such-session",
            "--author",
            "opus",
            "--json",
        ]),
        Code(1),
    );
    let err = serde_json::from_slice::<serde_json::Value>(&missing.stderr).unwrap();
    assert_eq!(err["code"], "transcript_not_found");
    assert!(
        !root.join("control.json").exists(),
        "a missing transcript is not switched on"
    );
    assert!(!root.join("sessions").exists());
    let audit = support::audit_text(&root);
    assert!(audit.contains("session catalog"), "{audit}");
    assert!(audit.contains("transcript_not_found"), "{audit}");
}

#[test]
fn list_skips_a_transcript_whose_mtime_is_before_since() {
    let fx = Fixture::new();
    let project = fx.home().join(".claude/projects/-work");
    std::fs::create_dir_all(&project).unwrap();
    let old_id = "aaaaaaaa-1111-4222-8333-444455556666";
    let new_id = "bbbbbbbb-1111-4222-8333-444455556666";
    let write_one = |id: &str, mtime_secs: u64| {
        let path = project.join(format!("{id}.jsonl"));
        std::fs::write(
            &path,
            format!(
                "{}\n",
                json!({
                    "type": "user",
                    "uuid": "u-1",
                    "timestamp": "2026-11-15T10:00:00Z",
                    "cwd": "/work/scribe",
                    "message": {"role": "user", "content": "hello from a transcript"}
                })
            ),
        )
        .unwrap();
        support::make_private(&path);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(mtime_secs),
        )
        .unwrap();
    };
    // Both carry an in-range message timestamp; only mtime differs.
    write_one(old_id, 1_790_812_800); // 2026-10-01, before --since 2026-11-01
    write_one(new_id, 1_794_700_800); // 2026-11-15, on/after --since

    let listed = fx.check(
        &[
            "list",
            "--since",
            "2026-11-01",
            "--min-turns",
            "1",
            "--json",
        ],
        Success,
    );
    let list = serde_json::from_slice::<serde_json::Value>(&listed.stdout).unwrap();
    let sessions: Vec<&str> = list["transcripts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["session"].as_str().unwrap())
        .collect();
    assert_eq!(
        sessions,
        [new_id],
        "the pre-since-mtime file is skipped without being read, the newer one is listed"
    );
    assert_eq!(list["total"], 1);
}

#[test]
fn exact_provider_id_reads_transcript_when_an_unrelated_group_roster_is_corrupt() {
    const ID: &str = "d00d0000-1111-4222-8333-444455556666";
    let fx = Fixture::new();
    // An empty scribe.db: a read does not create one.
    support::seed_records(&fx.root(), &[]);
    support::sql(
        &fx.root(),
        r#"INSERT INTO groups (title, kind, project, opened, opener, related)
           VALUES ('Unrelated', 'review', 'scribe', '2026-11-22T09:00:00Z', 'other-session',
               '["invalid"]')"#,
    );

    let project = fx.home().join(".claude/projects/-work");
    std::fs::create_dir_all(&project).unwrap();
    let path = project.join(format!("{ID}.jsonl"));
    std::fs::write(
        &path,
        format!(
            "{}\n",
            json!({
                "type": "user", "uuid": "u-1", "timestamp": "2026-10-15T10:00:00Z",
                "cwd": "/work", "message": {"role": "user", "content": "Hello"}
            })
        ),
    )
    .unwrap();
    support::make_private(&path);

    let broken_roster = fx.check(Cli(&["group", "list", "--json"]), Code(1));
    let error: serde_json::Value = serde_json::from_slice(&broken_roster.stderr).unwrap();
    assert_eq!(error["code"], "store_corrupt");

    let shown = fx.check(&["show", ID, "--json"], Success);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(shown["session"], ID);
    assert_eq!(shown["user_first_turns"].as_array().unwrap().len(), 1);
}

#[test]
fn cataloged_transcript_alias_round_trips_and_json_keeps_provider_id() {
    const ID: &str = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02";
    let fx = Fixture::seeded();
    let project = fx.home().join(".claude/projects/-work");
    std::fs::create_dir_all(&project).unwrap();
    let path = project.join(format!("{ID}.jsonl"));
    std::fs::write(
        &path,
        format!(
            "{}\n",
            json!({
                "type": "user", "uuid": "u-1", "timestamp": "2026-10-15T10:00:00Z",
                "cwd": "/work", "message": {"role": "user", "content": "Hello"}
            })
        ),
    )
    .unwrap();
    support::make_private(&path);
    let plain = fx.check(&["show", ID], Text);
    assert!(plain.starts_with("s-3\t"), "{plain}");
    let shown: serde_json::Value = fx.check(&["show", "s-3", "--json"], Json);
    assert_eq!(shown["session"], ID);
}

#[test]
fn antigravity_lists_all_local_roots_and_surveys_only_supported_turns() {
    use subject::antigravity_input;

    let fx = Fixture::new();
    let explicit = fx.elsewhere("app-data");
    let default = fx.home().join(".gemini");
    let assistant = json!({
        "step_index": 2, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
        "created_at": "2026-11-15T11:00:00Z", "content": "I will.", "thinking": "internalorchid"
    });
    fx.antigravity_log(
        &explicit,
        "agy-explicit",
        &[antigravity_input(1, "Keep apricot notes."), assistant],
    );
    for name in ["antigravity-cli", "antigravity", "antigravity-ide"] {
        fx.antigravity_log(
            &default.join(name),
            name,
            &[antigravity_input(1, "Keep logs.")],
        );
    }
    let bad = fx.antigravity_log(
        &default.join("antigravity-cli"),
        "agy-broken",
        &[antigravity_input(1, "No partial reads.")],
    );
    std::fs::OpenOptions::new()
        .append(true)
        .open(&bad)
        .unwrap()
        .write_all(b"{")
        .unwrap();

    let mut list = fx.cmd(&[
        "--provider",
        "antigravity",
        "transcript",
        "list",
        "--since",
        "2026-11-01",
        "--min-turns",
        "1",
        "--json",
    ]);
    list.env("ANTIGRAVITY_APP_DATA_DIR", &explicit);
    let listed = fx.check(&mut list, Json);
    let ids: Vec<_> = listed["transcripts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["session"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "agy-explicit",
            "antigravity",
            "antigravity-cli",
            "antigravity-ide"
        ]
    );

    let mut show = fx.cmd(&[
        "--provider",
        "antigravity",
        "transcript",
        "show",
        "agy-e",
        "--json",
    ]);
    show.env("ANTIGRAVITY_APP_DATA_DIR", &explicit);
    let shown = fx.check(&mut show, Json);
    assert_eq!(shown["session"], "agy-explicit");
    assert_eq!(shown["user_turns"], 1);
    assert_eq!(shown["user_first_turns"].as_array().unwrap().len(), 1);
    let shown = shown.to_string();
    assert!(shown.contains("Keep apricot notes."), "{shown}");
    assert!(
        !shown.contains("injectedorchid") && !shown.contains("internalorchid"),
        "{shown}"
    );
    let bad = fx.check(
        Cli(&[
            "--provider",
            "antigravity",
            "transcript",
            "show",
            "agy-broken",
            "--json",
        ]),
        Code(1),
    );
    let error: serde_json::Value = serde_json::from_slice(&bad.stderr).unwrap();
    assert_eq!(error["code"], "provenance_failed");
    assert!(
        !fx.root().exists(),
        "transcript reads must not create the store"
    );
}

#[test]
fn antigravity_group_join_saves_only_the_callers_typed_turns() {
    use subject::antigravity_input;

    let fx = Fixture::new();
    let root = fx.home().join(".gemini/antigravity");
    let opener = "agy-opener";
    let caller = "agy-member";
    let quote = "Open a release review";
    fx.antigravity_log(&root, opener, &[antigravity_input(1, quote)]);
    let first = antigravity_input(1, "Keep memberorchid notes.");
    fx.antigravity_log(&root, caller, std::slice::from_ref(&first));

    let mut open = fx.cmd(&[
        "--provider",
        "antigravity",
        "group",
        "open",
        "--title",
        "Release review",
        "--kind",
        "review",
        "--quote",
        quote,
    ]);
    open.env("ANTIGRAVITY_CONVERSATION_ID", opener);
    fx.check(&mut open, Success);
    let mut join = fx.cmd(&[
        "--provider",
        "antigravity",
        "group",
        "join",
        "g-1",
        "--as",
        "reviewer",
        "--author",
        "aide",
    ]);
    join.env("ANTIGRAVITY_CONVERSATION_ID", caller)
        .env("CLAUDE_CODE_SESSION_ID", "wrong-caller");
    fx.check(&mut join, Success);

    let search = |word| {
        fx.check(
            Cli(&[
                "search", word, "--kind", "message", "--group", "g-1", "--json",
            ]),
            Json,
        )["total"]
            .clone()
    };
    assert_eq!(search("memberorchid"), 1);
    assert_eq!(search("injectedorchid"), 0);
}

#[test]
fn antigravity_model_commands_and_legacy_install_surfaces_refuse() {
    use scribe_core::app::session::{CatalogBeginInput, Command, exec};
    use scribe_core::composition::Context;
    use subject::antigravity_input;

    let fx = Fixture::new();
    let root = fx.home().join(".gemini/antigravity-ide");
    let id = "agy-model";
    fx.antigravity_log(&root, id, &[antigravity_input(1, "Keep passorchid notes.")]);
    let target = fx.elsewhere("project");
    fx.create_private_dir_all(&target);
    let invoked = fx.elsewhere("claude-called");
    // Any Claude subprocess is a bug. Record it in the child HOME even when
    // Scribe uses an environment allowlist.
    let path = fx.fake_program(
        "claude",
        "#!/bin/sh\nprintf called > \"$HOME/../claude-called\"\n",
    );
    let require_refusal = |args: &[&str], expected, messages: &[&str]| {
        let mut cmd = fx.cmd(args);
        cmd.env("PATH", &path)
            .env("ANTHROPIC_API_KEY", "fixture-credential")
            .env("CLAUDE_CODE_OAUTH_TOKEN", "fixture-token");
        let out = fx.check(&mut cmd, Code(expected));
        let stderr = String::from_utf8(out.stderr).unwrap();
        for message in messages {
            assert!(stderr.contains(message), "{stderr}");
        }
        assert!(!stderr.contains("fixture-credential") && !stderr.contains("fixture-token"));
        stderr
    };
    let routing = [
        ANTIGRAVITY_REFUSAL_MARKER,
        "scribe-session-pass",
        "scribe-session-catalog",
        "scribe-memory-refresh",
    ];
    let catalog = require_refusal(
        &[
            "--provider",
            "antigravity",
            "session",
            "catalog",
            id,
            "--author",
            "aide",
        ],
        2,
        &routing,
    );
    let refresh = require_refusal(
        &["--provider", "antigravity", "memory", "refresh"],
        2,
        &routing,
    );
    let runtime = reported_antigravity_refusal(&catalog);
    assert_eq!(reported_antigravity_refusal(&refresh), runtime);
    assert_capture_controls_quote_runtime(&runtime);
    let _init = require_refusal(
        &[
            "init",
            "--target",
            target.to_str().unwrap(),
            "--provider",
            "antigravity",
        ],
        2,
        &[
            "scribe init does not support antigravity",
            "plugin/antigravity/",
        ],
    );
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
    // The other hook verbs run under the native plugin (tests/antigravity.rs).
    let _hook = require_refusal(
        &["--provider", "antigravity", "hook", "session-end"],
        2,
        &["Antigravity has no SessionEnd hook"],
    );

    // Orbit's deterministic begin can still admit an Antigravity transcript.
    // A direct pass then refuses the pending model work ahead of redaction.
    let ctx = Context::at(fx.root(), None).with_antigravity_home(Some(root));
    exec(
        &ctx,
        Command::CatalogBegin(
            CatalogBeginInput {
                session: id.parse().unwrap(),
                author: "aide".parse().unwrap(),
                project: None,
                provider: Some(scribe_core::Provider::Antigravity),
            },
            ctx.provider(),
        ),
    )
    .unwrap();
    fx.config("[redact]\nenv = [\"UNSET_REDACTOR_TEST\"]\n");
    let pass = require_refusal(
        &[
            "--provider",
            "antigravity",
            "session",
            "pass",
            "--session",
            id,
        ],
        2,
        &routing,
    );
    assert_eq!(reported_antigravity_refusal(&pass), runtime);
    assert!(!invoked.exists(), "an Antigravity command invoked Claude");
}

#[test]
fn typed_group_add_from_claude_reads_antigravity_members() {
    use subject::antigravity_input;
    use support::command::Expectation;

    let fx = Fixture::new();
    let root = fx.home().join(".gemini/antigravity-cli");
    let member = "agy-past";
    fx.antigravity_log(
        &root,
        member,
        &[antigravity_input(1, "Keep addorchid notes.")],
    );
    let project = fx.home().join(".claude/projects/-work");
    fx.create_private_dir_all(&project);
    let path = project.join(format!("{SESSION}.jsonl"));
    let prompt = format!("/scribe group add planning {member}");
    let input = json!({
        "type": "user", "uuid": "u-1", "sessionId": SESSION,
        "timestamp": "2026-11-15T10:00:00Z", "cwd": fx.home(),
        "message": {"role": "user", "content": prompt}
    });
    std::fs::write(&path, format!("{input}\n")).unwrap();
    support::make_private(&path);
    let payload = json!({
        "session_id": SESSION, "prompt": prompt, "transcript_path": path, "cwd": fx.home()
    });
    let out = Success
        .stdin(payload.to_string().as_bytes())
        .observe(&mut fx.cmd(&["hook", "user-prompt-submit"]));
    let reply = String::from_utf8(out.stdout).unwrap();
    assert!(reply.contains("1 typed turn stored"), "{reply}");
    let found = fx.check(
        Cli(&[
            "search",
            "addorchid",
            "--kind",
            "message",
            "--group",
            "planning",
            "--json",
        ]),
        Json,
    );
    assert_eq!(found["total"], 1);
}

#[test]
fn antigravity_off_never_routes_commands_to_orbit_jobs() {
    use subject::antigravity_input;
    let fx = Fixture::new();
    let root = fx.home().join(".gemini/antigravity-ide");
    let id = "agy-off";
    fx.antigravity_log(&root, id, &[antigravity_input(1, "An invented chat.")]);
    let mut off = fx.cmd(&["--provider", "antigravity", "summaries", "off"]);
    fx.check(&mut off, Success);
    for args in [
        vec![
            "--provider",
            "antigravity",
            "session",
            "catalog",
            id,
            "--author",
            "aide",
        ],
        vec![
            "--provider",
            "antigravity",
            "session",
            "pass",
            "--session",
            id,
        ],
        vec!["--provider", "antigravity", "memory", "refresh"],
    ] {
        let out = fx.cmd(&args).output().unwrap();
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !said.contains("scribe-session-pass")
                && !said.contains("scribe-session-catalog")
                && !said.contains("scribe-memory-refresh"),
            "{args:?}: {said}"
        );
    }
}
