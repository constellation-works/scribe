//! Binary-level Codex integration using synthetic, provenance-tagged rollouts.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "codex/failover.rs"]
mod failover;
#[path = "codex/oversized.rs"]
mod oversized;
#[path = "support/codex.rs"]
mod subject;
mod support;

use serde_json::{Value, json};

use crate::support::command::Input::Cli;
use crate::support::command::Json;
use crate::support::command::with_env;
use subject::*;
use support::command::Exit::{Capture, Success};
use support::{Fixture, text};

#[test]
fn verified_skill_opt_in_capture_pass_citations_off_and_provider_isolation() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    // A settling command typed before this turn is history: it is not
    // replayed when scribe turns on.
    codex.typed("old", "previous", "#scribe reject p-9");
    let on = "[$scribe:scribe](/installed/skills/scribe/SKILL.md) on";
    codex.typed("on", "current", on);
    codex.typed("choice", "current", "We choose compact widgets.");
    codex.typed(
        "capture",
        "current",
        "#scribe preferences: We prefer compact widgets.",
    );
    codex.typed(
        "quoted",
        "current",
        "> #scribe preferences: quoted text\n```\n#scribe preferences: fenced text\n```\n<pasted_content>\n#scribe preferences: pasted text\n</pasted_content>",
    );
    let mut injected = codex.rows.last().unwrap().clone();
    injected["payload"]["id"] = json!("skill");
    injected["payload"]["content"] =
        json!([{"type":"input_text","text":"#scribe preferences: injected skill text"}]);
    injected["payload"]["internal_chat_message_metadata_passthrough"]["content_item_kinds"] =
        json!(["skills.selected_skill_instructions"]);
    injected["payload"]["internal_chat_message_metadata_passthrough"]["content_item_metadata"] =
        json!([{"provenance":{"type":"skills"}}]);
    codex.rows.push(injected);
    codex.write();
    // The typed `#scribe preferences:` line folds into the annotation marker
    // (2_design.md §14.6) and Codex's Stop hands it to the agent, with its
    // tag as the hint, and so is the pasted one: text he pastes is his. The
    // quoted, fenced and injected ones are not markers, and one mark is
    // written for each marker.
    let reply = codex.hook(&fixture, "Stop", "current", "");
    let out = text(&reply.stdout);
    assert!(out.contains("scribe: on"), "{out}");
    assert!(
        out.contains(
            "scribe: #scribe in your message is the agent's to record — \\\"#scribe preferences: We prefer compact widgets.\\\""
        ),
        "{out}"
    );
    assert!(out.contains("scribe entry add --tag preferences "), "{out}");
    assert!(out.contains("#scribe preferences: pasted text"), "{out}");
    for excluded in ["historical", "quoted text", "fenced text", "injected skill"] {
        assert!(
            !out.contains(excluded),
            "{excluded} reached the agent: {out}"
        );
    }
    assert!(entries(&fixture).is_empty());
    let marks = marks_json(&fixture);
    // One mark for the typed turn, one for the pasted line of the "quoted" turn.
    let turns: Vec<&str> = marks
        .iter()
        .map(|mark| mark["message"].as_str().unwrap())
        .collect();
    assert_eq!(turns, ["capture", "quoted"], "{marks:?}");
    assert!(
        marks.iter().all(|mark| mark["code"] == "agent_handoff"),
        "{marks:?}"
    );
    let control: Value = support::control(&fixture.root());
    assert_eq!(control["sessions"][ID]["provider"], "codex");
    // The Stop that switched the chat on saved its typed messages too.
    let typed: Value = fixture.check(Cli(&["message", "list", "--session", ID, "--json"]), Json);
    let typed = typed.to_string();
    assert!(typed.contains("We choose compact widgets."), "{typed}");
    assert!(!typed.contains("injected skill text"), "{typed}");
    let before = support::snapshot(&fixture.root());
    codex.hook(&fixture, "Stop", "current", "");
    assert_eq!(
        support::snapshot(&fixture.root()),
        before,
        "duplicate delivery is a no-op"
    );
    let passed = cli_pass(&fixture);
    assert_eq!(passed["passes"][0]["result"], "written");
    let record: Value = fixture.check(Cli(&["session", "show", ID, "--json"]), Json);
    assert_eq!(record["provider"], "codex");
    assert_eq!(model_calls(&fixture), 0);
    let hits: Value = fixture.check(Cli(&["search", "compact widgets", "--json"]), Json);
    assert!(!hits["hits"].as_array().unwrap().is_empty());
    codex.typed("off", "next", "$scribe off");
    codex.write();
    codex.hook(&fixture, "UserPromptSubmit", "next", "$scribe off");
    let no_pass = fixture.check(Cli(&["session", "pass", "--json"]), Success);
    assert_eq!(
        serde_json::from_slice::<Value>(&no_pass.stdout).unwrap()["passes"],
        json!([])
    );
    assert_eq!(model_calls(&fixture), 0);
    // The default Claude session remains independent even in the same store.
    let claude = fixture
        .home()
        .join(".claude/projects/synthetic/aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee.jsonl");
    fixture.create_private_dir_all(claude.parent().unwrap());
    fixture.check(
        Cli(&["hook", "user-prompt-submit"]),
        Success.stdin(
            json!({
                "session_id":"aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
                "transcript_path":claude,
                "cwd":"/synthetic",
                "prompt":"/scribe on",
            })
            .to_string()
            .as_bytes(),
        ),
    );
    let state: Value = support::control(&fixture.root());
    assert_eq!(state["sessions"][ID]["on"], false);
    assert_eq!(
        state["sessions"]["aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"]["on"],
        true
    );
}

#[test]
fn deferred_prompt_requires_host_metadata_and_only_processes_current_turn() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.write();
    let out = codex.hook(&fixture, "UserPromptSubmit", "active", "/scribe on");
    assert!(text(&out.stdout).contains("not yet verified"));
    assert!(!support::has_control(&fixture.root()));
    codex.typed("old", "previous", "/scribe on");
    codex.typed("unrelated", "active", "ordinary typed input");
    codex.write();
    codex.hook(&fixture, "Stop", "active", "");
    assert!(
        !support::has_control(&fixture.root()),
        "never replay old opt-in"
    );
    codex.typed("new-on", "active", "/scribe on");
    codex.write();
    codex.hook(&fixture, "Stop", "active", "");
    let state: Value = support::control(&fixture.root());
    assert_eq!(state["sessions"][ID]["on"], true);
    codex.typed("agent", "later", "#scribe preferences: agent text");
    codex.rows.last_mut().unwrap()["payload"]
        .as_object_mut()
        .unwrap()
        .remove("internal_chat_message_metadata_passthrough");
    codex.write();
    codex.hook(&fixture, "Stop", "later", "");
    assert!(entries(&fixture).is_empty());
}

#[test]
fn excluded_codex_threads_are_silent_and_unaudited() {
    for source in [
        json!({"subagent":{"spawn":{}}}),
        json!("exec"),
        json!("codex_exec"),
    ] {
        let fixture = Fixture::new();
        let mut codex = Codex::new(&fixture);
        codex.rows[0]["payload"]["source"] = source;
        codex.typed("input", "t", "/scribe on");
        codex.typed("marked", "t-2", MARKED);
        codex.write();
        for event in ["UserPromptSubmit", "Stop", "SessionEnd"] {
            let out = codex.hook(&fixture, event, "t", "/scribe on");
            assert!(out.stdout.is_empty(), "{event}: {}", text(&out.stdout));
        }
        // A verified `#scribe` marker prompt is ignored too: no echo.
        for event in ["UserPromptSubmit", "Stop"] {
            let out = codex.hook(&fixture, event, "t-2", MARKED);
            assert!(out.stdout.is_empty(), "{event}: {}", text(&out.stdout));
        }
        assert!(support::audit_lines(&fixture.root()).is_empty());
        assert!(!support::has_control(&fixture.root()));
    }
}

#[test]
fn excluded_codex_threads_with_invalid_identity_are_refused_and_audited() {
    for source in [json!("exec"), json!("codex_exec"), json!({"subagent": {}})] {
        for case in [
            "missing",
            "invalid",
            "mismatch",
            "contradictory",
            "invalid alias",
        ] {
            // A subagent's `session_id` names its parent: the next test's.
            if case == "contradictory" && source.is_object() {
                continue;
            }
            let fixture = Fixture::new();
            let mut codex = Codex::new(&fixture);
            let meta = &mut codex.rows[0]["payload"];
            meta["source"] = source.clone();
            match case {
                "missing" => {
                    meta.as_object_mut().unwrap().remove("id");
                }
                "invalid" => meta["id"] = json!("invalid"),
                "mismatch" => meta["id"] = json!("22222222-2222-4222-8222-222222222222"),
                "contradictory" => {
                    meta["session_id"] = json!("22222222-2222-4222-8222-222222222222")
                }
                "invalid alias" => meta["session_id"] = json!(null),
                _ => unreachable!(),
            }
            codex.write();
            let out = codex.hook(&fixture, "Stop", "t", "");
            assert!(out.status.success(), "{source}: {case}");
            assert!(
                text(&out.stdout).contains("not recorded"),
                "{source}: {case}"
            );
            let audit = support::audit_lines(&fixture.root());
            assert!(
                audit
                    .iter()
                    .any(|line| line["status"] == "failure"
                        && line["error_code"] == "provenance_failed"),
                "{source}: {case}: {audit:?}"
            );
            assert!(!support::has_control(&fixture.root()));
        }
    }
}

/// Whether the audit log holds a `provenance_failed` line for each of `count`
/// refused hooks, and nothing else.
fn refusals(fixture: &Fixture, count: usize) -> bool {
    let audit = support::audit_lines(&fixture.root());
    audit.len() == count
        && audit
            .iter()
            .all(|line| line["status"] == "failure" && line["error_code"] == "provenance_failed")
}

#[test]
fn a_subagent_that_names_its_parent_is_silent_and_a_users_own_chat_is_told() {
    // The child thread, its parent and a third session.
    const KID: &str = "22222222-2222-4222-8222-222222222222";
    const TOP: &str = ID;
    const ODD: &str = "33333333-3333-4333-8333-333333333333";
    let agent = json!({"subagent": {"thread_spawn": {"parent_thread_id": TOP}}});
    let (exec, user) = (json!("exec"), json!("vscode"));
    // (case, source, [the metadata's id, its session_id, the id the file is
    // named for, the hook's session_id], silent)
    let cases = [
        ("own id", &agent, [KID, TOP, KID, KID], true),
        ("parent's id", &agent, [KID, TOP, KID, TOP], true),
        ("unrelated id", &agent, [KID, TOP, KID, ODD], false),
        ("another parent", &agent, [KID, ODD, KID, TOP], false),
        ("invalid parent", &agent, [KID, "a/b", KID, KID], false),
        ("not its file", &agent, [KID, TOP, ODD, TOP], false),
        ("shared file", &agent, [KID, TOP, KID, TOP], false),
        ("exec, own id", &exec, [KID, TOP, KID, KID], false),
        ("exec, parent's id", &exec, [KID, TOP, KID, TOP], false),
        ("chat, wrong identity", &user, [KID, TOP, KID, KID], false),
        ("chat, not its file", &user, [KID, KID, KID, TOP], false),
        ("chat, parent's id", &user, [KID, TOP, KID, TOP], false),
    ];
    for (case, source, [id, session_id, named, hook_id], silent) in cases {
        let fixture = Fixture::new();
        let mut codex = Codex::new(&fixture);
        codex.path = codex
            .path
            .with_file_name(format!("rollout-2026-11-12T00-00-00-{named}.jsonl"));
        let meta = &mut codex.rows[0]["payload"];
        meta["source"] = source.clone();
        meta["id"] = json!(id);
        meta["session_id"] = json!(session_id);
        codex.typed("on", "t", "/scribe on");
        codex.typed("marked", "t-2", MARKED);
        codex.typed("plain", "t-3", "Ordinary work");
        codex.write();
        if case == "shared file" {
            let writable = std::os::unix::fs::PermissionsExt::from_mode(0o620);
            std::fs::set_permissions(&codex.path, writable).unwrap();
        }
        let runs = [
            ("UserPromptSubmit", "t", "/scribe on"),
            ("UserPromptSubmit", "t-2", MARKED),
            ("UserPromptSubmit", "t-3", "Ordinary work"),
            ("Stop", "t-2", ""),
            ("SessionEnd", "t-3", ""),
        ];
        for (event, turn, prompt) in runs {
            let mut payload = codex.payload(event, turn, prompt);
            payload["session_id"] = json!(hook_id);
            let out = text(&Codex::send(&fixture, event, &payload).stdout);
            if silent {
                assert!(out.is_empty(), "{case}: {event} {prompt}: {out}");
            } else {
                assert!(out.contains("not recorded"), "{case}: {event}: {out}");
            }
        }
        let told = if silent { 0 } else { runs.len() };
        assert!(refusals(&fixture, told), "{case}");
        assert!(!support::has_control(&fixture.root()), "{case}");
        assert!(marks_json(&fixture).is_empty(), "{case}");
    }
}

#[test]
fn a_run_without_a_transcript_is_told_only_what_it_misses() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    let send = |codex: &Codex, transcript: Option<Value>, event: &str, prompt: &str| {
        let mut payload = codex.payload(event, "t", prompt);
        match transcript {
            Some(value) => payload["transcript_path"] = value,
            None => {
                payload.as_object_mut().unwrap().remove("transcript_path");
            }
        }
        text(&Codex::send(&fixture, event, &payload).stdout)
    };
    let quiet = [
        ("UserPromptSubmit", "Ordinary work"),
        ("Stop", ""),
        ("SessionEnd", ""),
    ];
    for (event, prompt) in quiet {
        for transcript in [Some(json!(null)), None] {
            let out = send(&codex, transcript, event, prompt);
            assert!(out.is_empty(), "{event}: {out}");
        }
    }
    assert!(refusals(&fixture, 0));
    assert!(!support::has_control(&fixture.root()));

    let asked = ["/scribe on", "$scribe on", "#scribe reject p-1", MARKED];
    for prompt in asked {
        let out = send(&codex, Some(json!(null)), "UserPromptSubmit", prompt);
        assert!(out.contains("supplied no transcript"), "{prompt}: {out}");
        assert!(!out.contains("marked"), "{prompt}: {out}");
    }
    // A path of another type is a malformed payload, not a missing transcript.
    for (event, prompt) in quiet {
        let out = send(&codex, Some(json!(7)), event, prompt);
        assert!(out.contains("supplied no transcript"), "{event}: {out}");
    }
    assert!(refusals(&fixture, asked.len() + quiet.len()));
    assert!(!support::has_control(&fixture.root()));

    // Switched on, the ends are told; the ordinary prompt still is not.
    codex.typed("on", "t", "/scribe on");
    codex.write();
    codex.hook(&fixture, "Stop", "t", "");
    for (event, prompt) in quiet {
        let before = support::audit_lines(&fixture.root()).len();
        let out = send(&codex, Some(json!(null)), event, prompt);
        let audit = support::audit_lines(&fixture.root());
        if event == "UserPromptSubmit" {
            assert!(out.is_empty(), "{out}");
            assert_eq!(audit.len(), before);
        } else {
            assert!(out.contains("supplied no transcript"), "{event}: {out}");
            assert_eq!(audit.len(), before + 1, "{event}");
        }
    }
    // Switched off again, they are silent.
    support::set_switch(&fixture.root(), ID, "on", "0");
    let state = || {
        (
            support::control(&fixture.root()),
            support::audit_lines(&fixture.root()),
        )
    };
    let before = state();
    for event in ["Stop", "SessionEnd"] {
        let out = send(&codex, Some(json!(null)), event, "");
        assert!(out.is_empty(), "{event}: {out}");
    }
    assert_eq!(state(), before);
}

#[test]
fn main_thread_provenance_failure_is_refused_and_audited() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.rows[0]["payload"]["session_id"] = json!("22222222-2222-4222-8222-222222222222");
    codex.write();
    let out = codex.hook(&fixture, "Stop", "t", "");
    assert!(text(&out.stdout).contains("not recorded"));
    let audit = support::audit_lines(&fixture.root());
    assert!(
        audit
            .iter()
            .any(|line| line["status"] == "failure" && line["error_code"] == "provenance_failed"),
        "{audit:?}"
    );
}

#[test]
fn unsafe_paths_never_record() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("input", "t", "/scribe on");
    codex.write();
    let original = codex.path.clone();
    let outside = fixture.elsewhere("outside.jsonl");
    std::fs::rename(&original, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &original).unwrap();
    let out = codex.hook(&fixture, "Stop", "t", "");
    assert!(text(&out.stdout).contains("not recorded"));
    assert!(!support::has_control(&fixture.root()));
}

#[test]
fn a_transcript_outside_the_roots_is_refused_with_its_real_reason() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("input", "t", "/scribe on");
    codex.write();
    // Rightly named, but under no Codex root in HOME: the reason is the
    // root, not a missing HOME.
    let outside = fixture.elsewhere(&format!("rollout-2026-11-12T00-00-00-{ID}.jsonl"));
    std::fs::copy(&codex.path, &outside).unwrap();
    codex.path = outside;
    let out = codex.hook(&fixture, "UserPromptSubmit", "t", "$scribe status");
    let reply = text(&out.stdout);
    assert!(reply.contains("not recorded"), "{reply}");
    assert!(
        reply.contains("outside the configured transcript roots"),
        "{reply}"
    );
    assert!(!reply.contains("HOME is not set"), "{reply}");

    // With no HOME, no root is configured at all: that is the reason given.
    let mut cmd = fixture.cmd(&["--provider", "codex", "hook", "user-prompt-submit"]);
    cmd.env_remove("HOME");
    let payload = codex.payload("UserPromptSubmit", "t", "$scribe status");
    let out = fixture.check(&mut cmd, Success.stdin(payload.to_string().as_bytes()));
    let reply = text(&out.stdout);
    assert!(reply.contains("no transcripts directory"), "{reply}");
    assert!(!reply.contains("outside the configured"), "{reply}");
}

#[test]
fn discovery_falls_back_from_empty_codex_home_for_active_and_archived_rollouts() {
    const ARCHIVED: &str = "22222222-3333-4444-8555-666666666666";
    let fixture = Fixture::new();
    let mut active = Codex::new(&fixture);
    active.typed("words", "t", "Choose compact widgets.");
    active.write();
    let archive = fixture.home().join(".codex/archived_sessions");
    fixture.create_private_dir_all(&archive);
    let mut archived = Codex::new(&fixture);
    archived.rows = active.rows.clone();
    archived.rows[0]["payload"]["id"] = json!(ARCHIVED);
    archived.path = archive.join(format!("rollout-2026-11-12T00-00-00-{ARCHIVED}.jsonl"));
    archived.write();

    let mut list = fixture.cmd(&[
        "--provider",
        "codex",
        "transcript",
        "list",
        "--since",
        "2026-01-01",
        "--min-turns",
        "1",
        "--json",
    ]);
    list.env("CODEX_HOME", "");
    let listed: Value = serde_json::from_slice(&fixture.check(&mut list, Success).stdout).unwrap();
    assert_eq!(listed["total"], 2, "{listed}");
    for id in [ID, ARCHIVED] {
        assert!(
            listed["transcripts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["session"] == id),
            "{listed}"
        );
        let mut show = fixture.cmd(&["--provider", "codex", "transcript", "show", id, "--json"]);
        show.env("CODEX_HOME", "");
        let shown: Value =
            serde_json::from_slice(&fixture.check(&mut show, Success).stdout).unwrap();
        assert_eq!(shown["user_turns"], 1, "{shown}");
    }
    assert!(!fixture.root().exists(), "discovery must not write");
}

#[test]
fn discovery_without_usable_home_has_no_codex_roots() {
    let fixture = Fixture::new();
    for (home, codex_home) in [(None, None), (Some(""), None), (Some(""), Some(""))] {
        let mut show = fixture.cmd(&["--provider", "codex", "transcript", "show", ID, "--json"]);
        match home {
            Some(value) => {
                show.env("HOME", value);
            }
            None => {
                show.env_remove("HOME");
            }
        }
        if let Some(value) = codex_home {
            show.env("CODEX_HOME", value);
        }
        let out = fixture.check(&mut show, Capture);
        assert!(!out.status.success());
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "transcript_not_found", "{error}");
        assert!(
            error.to_string().contains("no transcripts directory"),
            "{error}"
        );
    }
}

#[test]
fn discovery_is_read_only_and_archive_final_pass_uses_optional_plugin_codex_root() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("words", "t", "Choose compact widgets.");
    codex.write();
    let out = fixture.check(
        &[
            "transcript",
            "list",
            "--since",
            "2026-01-01",
            "--min-turns",
            "1",
            "--json",
        ],
        Success,
    );
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed["total"], 1);
    assert!(
        !fixture.root().exists(),
        "discovery must not opt in or write"
    );
    let preview = fixture.check(&["transcript", "show", ID, "--json"], Success);
    assert_eq!(
        serde_json::from_slice::<Value>(&preview.stdout).unwrap()["user_turns"],
        1
    );
    assert!(!fixture.root().exists());
    assert_eq!(plugin_pass(&fixture)["passes"], json!([]));
    assert_eq!(model_calls(&fixture), 0);
    codex.typed("on", "live", "/scribe on");
    codex.typed("choice", "live", "We choose compact widgets.");
    codex.write();
    codex.hook(&fixture, "Stop", "live", "");
    let archive = fixture.home().join(".codex/archived_sessions");
    fixture.create_private_dir_all(&archive);
    let moved = archive.join(codex.path.file_name().unwrap());
    std::fs::rename(&codex.path, &moved).unwrap();
    codex.path = moved;
    codex.hook(&fixture, "SessionEnd", "live", "");
    assert_eq!(plugin_pass(&fixture)["passes"][0]["result"], "written");
    let record: Value = fixture.check(Cli(&["session", "show", ID, "--json"]), Json);
    assert_eq!(record["provider"], "codex");
    assert_eq!(record["status"], "final");
    assert_eq!(model_calls(&fixture), 0);
}

#[test]
fn controls_links_settlements_and_invalid_instructions_do_not_block_later_off() {
    let fixture = Fixture::seeded();
    let mut codex = Codex::new(&fixture);
    codex.typed("old-settle", "old", "#scribe forget decisions-2");
    codex.typed(
        "on",
        "active",
        "/scribe on --from 0f8e7a52-3c1d-4b6e-9a2f-5d4c3b2a1e01",
    );
    codex.write();
    codex.hook(&fixture, "Stop", "active", "");
    let old: Value = fixture.check(Cli(&["entry", "show", "decisions-2", "--json"]), Json);
    assert!(old["content"].as_str().unwrap().contains("squash"));
    codex.typed("status", "status-turn", "$scribe status");
    codex.write();
    let status = codex.hook(
        &fixture,
        "UserPromptSubmit",
        "status-turn",
        "$scribe status",
    );
    assert!(text(&status.stdout).contains("linked:"));
    codex.typed("retire", "settle", "#scribe retire decisions-2");
    codex.write();
    codex.hook(&fixture, "Stop", "settle", "");
    let entry: Value = fixture.check(Cli(&["entry", "show", "decisions-2", "--json"]), Json);
    assert_eq!(entry["status"], "retired");
    codex.typed("forget", "forget-turn", "#scribe forget decisions-2");
    codex.write();
    codex.hook(&fixture, "Stop", "forget-turn", "");
    let entry: Value = fixture.check(Cli(&["entry", "show", "decisions-2", "--json"]), Json);
    assert_eq!(entry["content"], "");
    codex.typed("bad", "last", "#scribe unknown-tag: refused instruction");
    codex.typed("off", "last", "/scribe off");
    codex.write();
    codex.hook(&fixture, "Stop", "last", "");
    let state: Value = support::control(&fixture.root());
    assert_eq!(state["sessions"][ID]["on"], false);
}

#[test]
fn codex_windows_seal_and_resume() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("on", "t", "/scribe on");
    for count in 0..6 {
        codex.typed(&format!("u-{count}"), "t", "We choose compact widgets.");
    }
    codex.write();
    codex.hook(&fixture, "Stop", "t", "");
    let config = fixture.root().join("config.toml");
    std::fs::write(&config, "[catalog]\nwindow_messages=2\nsegment_windows=1\n").unwrap();
    support::make_private(&config);
    let first = cli_pass(&fixture);
    assert_eq!(first["passes"][0]["result"], "written");
    assert_eq!(first["passes"][0]["windows"], 3);
    let record: Value = fixture.check(Cli(&["session", "show", ID, "--log", "--json"]), Json);
    assert_eq!(record["log"].as_array().unwrap().len(), 3);
    assert_eq!(record["log"][0]["state"], "sealed");
    let again = cli_pass(&fixture);
    assert_eq!(again["passes"][0]["result"], "unchanged");
    assert_eq!(model_calls(&fixture), 0);
}

#[test]
fn a_codex_pass_resumes_after_a_mark_the_parser_no_longer_keeps() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("on", "t", "/scribe on");
    codex.typed("u-1", "t", "We choose compact widgets.");
    codex.reply("mark", "Noted.");
    codex.write();
    codex.hook(&fixture, "Stop", "t", "");
    codex.typed("u-2", "t", "Fresh work after the change.");
    let next = codex.rows.pop().unwrap();
    let sent = support::pass::window_after_a_dropped_mark(
        &fixture,
        ID,
        &codex.path,
        ("output_text", "retired_text"),
        &next,
    );
    assert_eq!(sent, ["u-2"]);
}

#[test]
fn unsupported_transcripts_return_nonblocking_refusal_for_ordinary_prompts() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("text", "t", "Help me with ordinary work");
    codex.rows[0]["payload"]
        .as_object_mut()
        .unwrap()
        .remove("thread_source");
    codex.write();
    let reply = codex.hook(
        &fixture,
        "UserPromptSubmit",
        "t",
        "Help me with ordinary work",
    );
    assert_eq!(reply.status.code(), Some(0));
    let value: Value = serde_json::from_slice(&reply.stdout).unwrap();
    assert!(value.get("decision").is_none());
    assert!(!support::has_control(&fixture.root()));
}

#[test]
fn agent_created_desktop_threads_record_typed_turns_and_ignore_delegations() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.agent_created();
    codex.delegation("call-1", "/scribe on");
    codex.delegation("call-2", MARKED);
    codex.write();
    for event in ["UserPromptSubmit", "Stop", "SessionEnd"] {
        let out = codex.hook(&fixture, event, "t", "/scribe on");
        assert!(
            !text(&out.stdout).contains("not a supported main user thread"),
            "{event}: {}",
            text(&out.stdout)
        );
    }
    assert!(!support::has_control(&fixture.root()), "delegation opts in");
    assert!(entries(&fixture).is_empty());
    let before = support::audit_lines(&fixture.root()).len();
    codex.typed("on", "t", "/scribe on");
    codex.write();
    codex.hook(&fixture, "UserPromptSubmit", "t", "/scribe on");
    codex.hook(&fixture, "Stop", "t", "");
    let state: Value = support::control(&fixture.root());
    assert_eq!(state["sessions"][ID]["on"], true);
    let audit = support::audit_lines(&fixture.root());
    assert!(
        audit[before..]
            .iter()
            .all(|line| line["error_code"] != "provenance_failed"),
        "{audit:?}"
    );
}

#[test]
fn agent_created_desktop_threads_open_groups_backfill_and_catalog() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.agent_created();
    codex.delegation("call-1", "Injected release request");
    codex.typed("u", "turn", "Please open our release review");
    codex.write();
    let run = |args: &[&str]| {
        fixture.check(
            with_env(
                &[&["--provider", "codex"], args, &["--json"]].concat(),
                "CODEX_THREAD_ID",
                ID,
            ),
            Capture,
        )
    };
    let open = |quote| {
        run(&[
            "group", "open", "--kind", "review", "--title", "Release", "--quote", quote,
        ])
    };
    assert!(!open("Injected release request").status.success());
    let opened = open("open our release review");
    assert!(opened.status.success(), "{}", text(&opened.stderr));
    let joined = run(&[
        "group", "join", "g-1", "--as", "reviewer", "--author", "aide",
    ]);
    assert!(joined.status.success(), "{}", text(&joined.stderr));
    // Joining stores the earlier typed turn; the delegation is not a turn.
    let found = |query: &str| -> Value {
        let out = run(&["search", query, "--kind", "message", "--group", "g-1"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(found("release")["total"], 1);
    assert_eq!(found("Injected")["total"], 0);
    let path = fake_model(&fixture);
    let out = fixture.check(
        with_env(
            &[
                "--provider",
                "codex",
                "session",
                "catalog",
                ID,
                "--author",
                "sol",
                "--json",
            ],
            "PATH",
            &path,
        ),
        Capture,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let state: Value = support::control(&fixture.root());
    assert_eq!(state["sessions"][ID]["provider"], "codex");
}

#[test]
fn formation_queue_wake_is_excluded_from_user_turns_and_retains_genuine_text() {
    const WAKE: &str = concat!(
        "Formation: mail is waiting for this seat. ",
        "Formation queued this line. The operator did not type it.",
    );
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.agent_created();
    codex.typed("wake-1", "t-wake", WAKE);
    codex.typed("u-1", "t-1", "Genuine typed prompt before reply");
    let set_composer = |rows: &mut [Value]| {
        let meta = &mut rows.last_mut().unwrap()["payload"];
        meta["internal_chat_message_metadata_passthrough"]["turn_trigger"] = json!("composer");
    };
    set_composer(&mut codex.rows);
    codex.reply("a-1", "Noted.");
    let prose = "Formation mail check: keep the genuine typed turn";
    codex.typed("u-2", "t-2", prose);
    set_composer(&mut codex.rows);
    codex.write();

    let shown: Value = fixture.check(&["transcript", "show", ID, "--json"][..], Json);
    assert_eq!(shown["user_turns"], 2, "{shown}");
    assert_eq!(
        shown["first_prompt"], "Genuine typed prompt before reply",
        "{shown}"
    );
    assert_eq!(
        shown["user_first_turns"],
        json!(["Genuine typed prompt before reply", prose]),
        "{shown}"
    );

    let submit_wake = codex.hook(&fixture, "UserPromptSubmit", "t-wake", WAKE);
    assert!(
        submit_wake.stdout.is_empty(),
        "{}",
        text(&submit_wake.stdout)
    );
    let stop_wake = codex.hook(&fixture, "Stop", "t-wake", "");
    assert!(stop_wake.stdout.is_empty(), "{}", text(&stop_wake.stdout));
    assert!(!support::has_control(&fixture.root()));

    let session = format!("session:{ID}");
    let add = |quote| {
        fixture.check(
            &[
                "entry",
                "add",
                "--tag",
                "decision",
                "--author",
                "sol",
                "--decided-by",
                "user",
                "--quote",
                quote,
                "--reason-quote",
                "Genuine typed prompt before reply",
                "--related",
                &session,
                "--related",
                "task:ORB-35489",
                "Keep only genuine typed turns",
                "--json",
            ],
            Capture,
        )
    };
    let refused = add(WAKE);
    assert!(!refused.status.success(), "{refused:?}");
    let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "quote_not_found");
    let accepted = add(prose);
    assert!(accepted.status.success(), "{}", text(&accepted.stderr));
}

#[test]
fn composer_typed_formation_wake_text_is_a_user_turn_and_the_synthetic_wake_is_not() {
    const WAKE: &str = concat!(
        "Formation: mail is waiting for this seat. ",
        "Formation queued this line. The operator did not type it.",
    );
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.agent_created();
    codex.typed("wake-1", "t-wake", WAKE);
    codex.typed("typed-1", "t-typed", WAKE);
    let typed = codex.rows.last_mut().unwrap();
    typed["payload"]["internal_chat_message_metadata_passthrough"]["turn_trigger"] =
        json!("composer");
    codex.write();

    let shown: Value = fixture.check(&["transcript", "show", ID, "--json"][..], Json);
    assert_eq!(shown["user_turns"], 1, "{shown}");
    assert_eq!(shown["first_prompt"], WAKE, "{shown}");
}

#[test]
fn agent_created_thread_mixed_group_join_skips_formation_wake_and_is_idempotent() {
    const WAKE: &str = concat!(
        "Formation: mail is waiting for this seat. ",
        "Formation queued this line. The operator did not type it.",
    );
    const SEAT: &str = "33333333-4444-4555-8666-777777777777";
    let fixture = Fixture::new();

    // Opener opens the group and takes chief; seat writes its mixed rollout
    // before joining so join exercises the full wake-filtering path.
    let mut opener = Codex::new(&fixture);
    opener.typed("open", "t-open", "Please open our release review");
    opener.write();
    let run_as = |session: &str, args: &[&str]| {
        fixture.check(
            with_env(
                &[&["--provider", "codex"], args, &["--json"]].concat(),
                "CODEX_THREAD_ID",
                session,
            ),
            Capture,
        )
    };
    let opened = run_as(
        ID,
        &[
            "group",
            "open",
            "--kind",
            "review",
            "--title",
            "Release",
            "--quote",
            "open our release review",
        ],
    );
    assert!(opened.status.success(), "{}", text(&opened.stderr));
    let joined_chief = run_as(
        ID,
        &["group", "join", "g-1", "--as", "chief", "--author", "aide"],
    );
    assert!(
        joined_chief.status.success(),
        "{}",
        text(&joined_chief.stderr)
    );

    let seat_dir = fixture.home().join(".codex/sessions/2026/12/11");
    fixture.create_private_dir_all(&seat_dir);
    let seat_path = seat_dir.join(format!("rollout-2026-12-11T04-00-00-{SEAT}.jsonl"));
    let seat_rows = [
        json!({
            "type": "session_meta",
            "payload": {
                "id": SEAT,
                "source": "vscode",
                "thread_source": "agent_created_thread",
                "cwd": fixture.home(),
            },
        }),
        json!({
            "type": "response_item",
            "timestamp": "2026-12-11T04:00:00Z",
            "payload": {
                "type": "function_call_output",
                "call_id": "call-seat-1",
                "output": "<codex_delegation>Delegated seat boot prompt</codex_delegation>",
            },
        }),
        json!({
            "type": "response_item",
            "timestamp": "2026-12-11T04:00:01Z",
            "payload": {
                "type": "message",
                "id": "wake-before",
                "role": "user",
                "content": [{"type": "input_text", "text": WAKE}],
                "internal_chat_message_metadata_passthrough": {
                    "turn_id": "t-wake-1",
                    "content_item_kinds": ["user.text"],
                    "content_item_metadata": [{"provenance": {"type": "user"}}],
                },
            },
        }),
        json!({
            "type": "response_item",
            "timestamp": "2026-12-11T04:00:02Z",
            "payload": {
                "type": "message",
                "id": "seat-turn-1",
                "role": "user",
                "content": [{
                    "type": "input_text",
                    "text": "Ship the g-16 join once wake filtering lands",
                }],
                "internal_chat_message_metadata_passthrough": {
                    "turn_id": "t-seat-1",
                    "turn_trigger": "composer",
                    "content_item_kinds": ["user.text"],
                    "content_item_metadata": [{"provenance": {"type": "user"}}],
                },
            },
        }),
        json!({
            "type": "response_item",
            "timestamp": "2026-12-11T04:00:03Z",
            "payload": {
                "type": "message",
                "id": "wake-after",
                "role": "user",
                "content": [{"type": "input_text", "text": WAKE}],
                "internal_chat_message_metadata_passthrough": {
                    "turn_id": "t-wake-2",
                    "content_item_kinds": ["user.text"],
                    "content_item_metadata": [{"provenance": {"type": "user"}}],
                },
            },
        }),
        json!({
            "type": "response_item",
            "timestamp": "2026-12-11T04:00:04Z",
            "payload": {
                "type": "message",
                "id": "seat-reply-1",
                "role": "assistant",
                "content": [{"type": "output_text", "text": "Understood."}],
            },
        }),
    ];
    std::fs::write(
        &seat_path,
        seat_rows
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>(),
    )
    .unwrap();
    support::make_private(&seat_path);

    let joined_seat = run_as(
        SEAT,
        &[
            "group", "join", "g-1", "--as", "advisor", "--author", "aide",
        ],
    );
    assert!(
        joined_seat.status.success(),
        "{}",
        text(&joined_seat.stderr)
    );

    let found = |query: &str| -> Value {
        let out = run_as(
            ID,
            &["search", query, "--kind", "message", "--group", "g-1"],
        );
        assert!(out.status.success(), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(found("wake filtering lands")["total"], 1);
    assert_eq!(found("Formation")["total"], 0);
    assert_eq!(found("mail is waiting")["total"], 0);
    assert_eq!(found("Delegated seat boot")["total"], 0);
    assert!(!support::has_control(&fixture.root()));

    let rejoined = run_as(
        SEAT,
        &[
            "group", "join", "g-1", "--as", "advisor", "--author", "aide",
        ],
    );
    assert!(rejoined.status.success(), "{}", text(&rejoined.stderr));
    assert_eq!(found("wake filtering lands")["total"], 1);
    assert_eq!(found("Formation")["total"], 0);
    assert!(!support::has_control(&fixture.root()));
}

#[test]
fn desktop_threads_that_are_not_interactive_are_refused_and_audited() {
    for (source, thread_source) in [
        ("vscode", Some("security_scan")),
        ("vscode", Some("unknown_origin")),
        ("vscode", None),
        ("cli", Some("agent_created_thread")),
        ("cli", None),
    ] {
        let fixture = Fixture::new();
        let mut codex = Codex::new(&fixture);
        codex.typed("on", "t", "/scribe on");
        let meta = codex.rows[0]["payload"].as_object_mut().unwrap();
        meta.insert("source".into(), json!(source));
        match thread_source {
            Some(origin) => meta.insert("thread_source".into(), json!(origin)),
            None => meta.remove("thread_source"),
        };
        codex.write();
        let out = codex.hook(&fixture, "Stop", "t", "");
        assert!(
            text(&out.stdout).contains("not recorded"),
            "{source} {thread_source:?}"
        );
        let audit = support::audit_lines(&fixture.root());
        assert!(
            audit.iter().any(
                |line| line["status"] == "failure" && line["error_code"] == "provenance_failed"
            ),
            "{source} {thread_source:?}: {audit:?}"
        );
        assert!(!support::has_control(&fixture.root()));
    }
}

#[test]
fn whitespace_preserves_original_prompt_hash_lines_and_message_citation() {
    let fixture = Fixture::seeded();
    let before = entries(&fixture);
    let mut codex = Codex::new(&fixture);
    // A line-start capture form folds into the annotation marker
    // (2_design.md §14.6): Codex's Stop hands it to the agent like any
    // marker, and writes no entry.
    let capture = "\n#scribe preferences: Preserve my exact citation.\n";
    codex.typed("capture", "t", capture);
    codex.write();
    let out = codex.hook(&fixture, "Stop", "t", "");
    assert!(
        text(&out.stdout).contains("is the agent's to record"),
        "{}",
        text(&out.stdout)
    );
    assert_eq!(entries(&fixture), before);
    let marks = marks_json(&fixture);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0]["code"], "agent_handoff");
    // A settling line keeps the citation: the hash of the prompt as typed,
    // leading newline included, and the line's number within it.
    let prompt = "\n#scribe reject p-1\n";
    codex.typed("whitespace", "t2", prompt);
    codex.write();
    let out = codex.hook(&fixture, "Stop", "t2", "");
    assert!(
        text(&out.stdout).contains("scribe: rejected p-1"),
        "{}",
        text(&out.stdout)
    );
    let listed: Value = fixture.check(Cli(&["proposal", "list", "--json"]), Json);
    let p1 = listed["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|payload| payload["id"] == "p-1")
        .unwrap();
    assert_eq!(p1["state"], "rejected");
    let cite = &p1["settled_by"];
    assert_eq!(cite["session"], ID);
    assert_eq!(
        cite["prompt_sha256"],
        scribe_core::capture::prompt_sha256(prompt)
    );
    assert_ne!(
        cite["prompt_sha256"],
        scribe_core::capture::prompt_sha256(prompt.trim())
    );
    assert_eq!(cite["line"], 2);
}

#[test]
fn packaged_launcher_finds_user_binary_without_cargo_on_gui_path() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("on", "t", "$scribe on");
    codex.write();
    let out = packaged_stop(&fixture, &codex.payload("Stop", "t", ""));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("scribe: on"));
}

#[test]
fn explicit_codex_catalog_stamps_provider_with_agent_authorship() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("choice", "t", "We choose compact widgets.");
    codex.write();
    let path = fake_model(&fixture);
    let out = fixture.check(
        with_env(
            &[
                "--provider",
                "codex",
                "session",
                "catalog",
                ID,
                "--author",
                "sol",
                "--json",
            ],
            "PATH",
            &path,
        ),
        Capture,
    );
    assert!(
        out.status.success(),
        "{} {}",
        text(&out.stdout),
        text(&out.stderr)
    );
    let state: Value = support::control(&fixture.root());
    assert_eq!(state["sessions"][ID]["provider"], "codex");
    assert_eq!(state["sessions"][ID]["cataloged_by"]["by"]["kind"], "agent");
}

#[test]
fn codex_catalog_job_input_resumes_on_a_host_that_also_has_claude_projects() {
    const CLAUDE_ONLY: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    let fixture = Fixture::new();
    let projects = fixture.home().join(".claude/projects/-work");
    fixture.create_private_dir_all(&projects);
    let claude_transcript = projects.join(format!("{CLAUDE_ONLY}.jsonl"));
    std::fs::write(
        &claude_transcript,
        format!(
            "{}\n",
            json!({
                "type": "user",
                "uuid": "u-claude",
                "timestamp": "2026-11-12T00:00:00Z",
                "cwd": "/work",
                "sessionId": CLAUDE_ONLY,
                "message": {"role": "user", "content": "A Claude session beside the Codex rollout."}
            })
        ),
    )
    .unwrap();
    support::make_private(&claude_transcript);

    let mut rollout = Codex::new(&fixture);
    rollout.typed("choice", "t", "We choose compact widgets.");
    rollout.write();

    let out = fixture.check(
        &[
            "session",
            "catalog",
            ID,
            "--author",
            "sol",
            "--project",
            "scribe",
            "--json",
        ],
        Capture,
    );
    assert!(
        out.status.success(),
        "{} {}",
        text(&out.stdout),
        text(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["passes"][0]["session"], ID);
    assert_eq!(report["passes"][0]["result"], "waiting");
    assert_eq!(report["remaining"], 1);

    let notice = text(&out.stderr);
    let prefix = "orbit run job scribe-session-catalog ";
    let start = notice
        .find(prefix)
        .unwrap_or_else(|| panic!("job command missing: {notice}"))
        + prefix.len();
    let end = notice[start..]
        .find(" to write its windows")
        .unwrap_or_else(|| panic!("job command unclosed: {notice}"))
        + start;
    // The notice text itself keeps the documented key order (2_design.md
    // §19.3.3), not only the parsed JSON.
    let flags = &notice[start..end];
    assert_eq!(
        flags,
        format!(
            "--input session={ID} --input author=sol --input project=scribe --input provider=codex"
        ),
        "{notice}"
    );
    let mut job_map = serde_json::Map::new();
    for pair in flags.split("--input ").skip(1) {
        let (key, val) = pair.trim().split_once('=').unwrap();
        job_map.insert(key.to_owned(), json!(val));
    }
    let job_input = Value::Object(job_map);
    assert_eq!(
        job_input,
        json!({"session": ID, "author": "sol", "project": "scribe", "provider": "codex"})
    );

    let before = support::control(&fixture.root());
    let config = json!({
        "root": fixture.root(),
        "codex_home": fixture.home().join(".codex"),
        "transcripts": fixture.home().join(".claude/projects"),
    });
    let begun =
        support::pass::plugin_tool(&fixture, &[], "session-catalog-begin", job_input, &config)
            .unwrap();
    assert_eq!(begun["session"], ID, "{begun}");
    assert_eq!(begun["wrote_switch"], false, "{begun}");
    assert_eq!(
        begun["catalog"],
        json!({"author": "sol", "project": "scribe"}),
        "{begun}"
    );
    assert_eq!(
        support::control(&fixture.root()),
        before,
        "begin resumed the switch"
    );
    assert_eq!(before["sessions"][ID]["provider"], "codex");
    assert_eq!(
        before["sessions"][ID]["cataloged_by"]["by"]["kind"],
        "agent"
    );
    assert_eq!(before["sessions"][ID]["cataloged_by"]["by"]["name"], "sol");

    let missing = fixture.check(
        &[
            "session",
            "catalog",
            CLAUDE_ONLY,
            "--author",
            "sol",
            "--json",
        ],
        Capture,
    );
    assert!(!missing.status.success(), "{}", text(&missing.stdout));
    let missing_err: Value = serde_json::from_slice(&missing.stderr).unwrap();
    assert_eq!(missing_err["code"], "transcript_not_found");
    let refused = support::pass::plugin_tool(
        &fixture,
        &[],
        "session-catalog-begin",
        json!({"session": CLAUDE_ONLY, "author": "sol", "provider": "codex"}),
        &config,
    )
    .unwrap_err();
    let refused_reply: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(refused_reply["error"]["code"], "transcript_not_found");
}

/// With summaries off for Codex no hand-off names `scribe summary on`.
/// Scribe has no run of its own for Codex, so the command is refused for
/// it, and without `--provider` it would turn on Claude Code's summaries
/// (docs/design/worker/2_design.md §9).
#[test]
fn summaries_off_for_codex_names_no_command_that_turns_them_on() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("choice", "t", "We choose compact widgets.");
    codex.write();
    fixture.check(Cli(&["--provider", "codex", "summary", "off"]), Success);
    let said = |what: &str, args: &[&str]| {
        let out = fixture.check(Cli(args), Capture);
        let out = text(&out.stderr);
        assert!(
            out.contains("Scribe cannot summarise codex chats yet"),
            "{what}: {out}"
        );
        for command in ["scribe summary on", "orbit run", "scribe summary run"] {
            assert!(!out.contains(command), "{what}: {out}");
        }
        out
    };

    said(
        "session pass",
        &["--provider", "codex", "session", "pass", "--json"],
    );
    let catalog = [
        "--provider",
        "codex",
        "session",
        "catalog",
        ID,
        "--author",
        "sol",
    ];
    let begun = said("session catalog", &catalog);
    assert!(begun.contains("the catalog switch is on"), "{begun}");
    let named = [
        "--provider",
        "codex",
        "session",
        "pass",
        "--session",
        ID,
        "--json",
    ];
    let ready = said("session pass by name", &named);
    assert!(ready.contains("session windows are ready"), "{ready}");

    // `/scribe catalog` typed in a Codex chat says the same in its reply.
    const PAST: &str = "22222222-3333-4444-8555-666666666666";
    write_past_session(&fixture, PAST);
    let prompt = format!("/scribe catalog {PAST}");
    codex.typed("c-1", "t-2", &prompt);
    codex.write();
    let reply = hook_reply(&codex.hook(&fixture, "UserPromptSubmit", "t-2", &prompt));
    let reply = reply["systemMessage"].as_str().unwrap_or_default();
    assert!(
        reply.contains("Scribe cannot summarise codex chats yet"),
        "{reply}"
    );
    for command in ["scribe summary on", "orbit run", "scribe summary run"] {
        assert!(!reply.contains(command), "{reply}");
    }
}

/// A past Codex session `id` with one typed message.
fn write_past_session(fixture: &Fixture, id: &str) {
    let past = fixture
        .home()
        .join(".codex/sessions/2026/11/12")
        .join(format!("rollout-2026-11-12T00-00-00-{id}.jsonl"));
    std::fs::create_dir_all(past.parent().unwrap()).unwrap();
    std::fs::write(
        &past,
        format!(
            "{}\n{}\n",
            json!({
                "type":"session_meta",
                "payload":{"id":id,"source":"vscode","thread_source":"user","cwd":fixture.home()},
            }),
            json!({
                "type":"response_item",
                "timestamp":"2026-11-12T00:00:00Z",
                "payload":{
                    "type":"message",
                    "id":"p-1",
                    "role":"user",
                    "content":[{"type":"input_text","text":"A past Codex session."}],
                    "internal_chat_message_metadata_passthrough":{
                        "turn_id":"t-past",
                        "content_item_kinds":["user.text"],
                        "content_item_metadata":[{"provenance":{"type":"user"}}],
                    },
                },
            })
        ),
    )
    .unwrap();
    support::make_private(&past);
}

#[test]
fn typed_codex_catalog_keeps_the_provider_and_the_user_switch() {
    const PAST: &str = "22222222-3333-4444-8555-666666666666";
    let fixture = Fixture::new();
    let mut current = Codex::new(&fixture);
    let prompt = format!("/scribe catalog {PAST}");
    current.typed("c-1", "t-1", &prompt);
    current.write();

    write_past_session(&fixture, PAST);

    let job = format!("--input session={PAST} --input author=<name> --input provider=codex");
    let started = hook_reply(&current.hook(&fixture, "UserPromptSubmit", "t-1", &prompt));
    assert_eq!(
        started["systemMessage"],
        format!(
            "scribe: cataloging {PAST} as yours — its windows run at the next session pass, or now with `orbit run job scribe-session-catalog {job}`; the record keeps cataloged_by user"
        ),
        "{started}"
    );
    let switch = support::control(&fixture.root())["sessions"][PAST].clone();
    assert_eq!(switch["provider"], "codex");
    assert_eq!(switch["on"], true);
    assert_eq!(switch["cataloged_by"]["by"]["kind"], "user");
    assert_eq!(switch["cataloged_by"]["by"]["name"], "user");
    let past_audits = || {
        support::audit_lines(&fixture.root())
            .into_iter()
            .filter(|line| line["target"] == format!("session:{PAST}"))
            .count()
    };
    let audits = past_audits();
    assert!(audits >= 1, "the start wrote the switch");

    current.typed("c-2", "t-2", &prompt);
    current.write();
    let again = hook_reply(&current.hook(&fixture, "UserPromptSubmit", "t-2", &prompt));
    assert_eq!(
        again["systemMessage"],
        format!(
            "scribe: {PAST} is already being cataloged — nothing changed; its windows run at the next session pass, or now with `orbit run job scribe-session-catalog {job}`"
        ),
        "{again}"
    );
    assert_eq!(support::control(&fixture.root())["sessions"][PAST], switch);
    assert_eq!(past_audits(), audits, "the resume wrote no catalog switch");
}

// --- annotations: `#scribe` inside a sentence, handed over at Stop (§14) ---

#[test]
fn a_codex_marker_is_echoed_once_verified_and_handed_to_the_agent_at_stop() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.write();
    let path = failing_codex(&fixture);
    // Before the rollout holds the turn: not verified, Stop retries.
    let early = codex.hook_with(&fixture, "UserPromptSubmit", "t-1", MARKED, &path);
    assert!(
        text(&early.stdout).contains("not yet verified"),
        "{}",
        text(&early.stdout)
    );
    codex.typed("m-1", "t-1", MARKED);
    codex.write();
    let submitted =
        hook_reply(&codex.hook_with(&fixture, "UserPromptSubmit", "t-1", MARKED, &path));
    assert_eq!(
        submitted["systemMessage"], "scribe: marked — cataloged after the reply",
        "{submitted}"
    );
    let context = submitted["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        context.contains(
            "hands this #scribe marker to you with the command that records it; record nothing for it before then"
        ),
        "{context}"
    );
    assert_eq!(model_calls(&fixture), 0, "no model call at submit");
    assert!(marks_json(&fixture).is_empty(), "nothing written at submit");

    codex.reply("a-1", "Noted.");
    codex.write();
    let stopped = hook_reply(&codex.hook_with(&fixture, "Stop", "t-1", "", &path));
    assert_eq!(
        stopped["systemMessage"],
        format!("scribe: #scribe in your message is the agent's to record — \"{MARKED}\""),
        "{stopped}"
    );
    let context = stopped["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        context.contains(&format!(
            "scribe entry add --tag preferences --project home --author <name> --related session:{ID} --provider codex"
        )),
        "{context}"
    );
    assert!(context.contains("--provider codex"), "{context}");
    assert_eq!(model_calls(&fixture), 0, "no model call at Stop");
    assert!(entries(&fixture).is_empty());
    let marks = marks_json(&fixture);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0]["outcome"], "refused");
    assert_eq!(marks[0]["code"], "agent_handoff");

    // The next Stop neither hands over nor writes.
    let before = support::snapshot(&fixture.root());
    let again = codex.hook_with(&fixture, "Stop", "t-1", "", &path);
    assert!(again.stdout.is_empty(), "{}", text(&again.stdout));
    assert_eq!(support::snapshot(&fixture.root()), before);

    // Execute the handed-off command verbatim: it must verify the quote
    // against the Codex rollout and record the marked preference.
    let command = context
        .split("scribe entry add ")
        .nth(1)
        .and_then(|command| command.split(". If it marks nothing").next())
        .unwrap()
        .replace("<name>", "codex-test")
        .replace("<their words>", "I always want short status updates")
        .replace("<statement>", "The user prefers short status updates.");
    let command = format!("{} entry add {command}", support::BIN);
    let mut shell = std::process::Command::new("/bin/sh");
    shell
        .arg("-c")
        .arg(command)
        .env_clear()
        .env("HOME", fixture.home())
        .env("SCRIBE_ROOT", fixture.root());
    let out = fixture.check(&mut shell, Success);
    assert!(
        text(&out.stdout).contains("preferences-1"),
        "{}",
        text(&out.stdout)
    );
    let entry = support::exported(&fixture.root(), "entries/preferences/preferences-1.md")
        .expect("the emitted command records the preference");
    assert!(
        entry.contains("I always want short status updates"),
        "{entry}"
    );
    assert!(
        entry.contains("The user prefers short status updates."),
        "{entry}"
    );
}

#[test]
fn a_codex_mention_in_quotes_or_code_is_neither_echoed_nor_cataloged() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    let mention = "the `#scribe` marker and \"#scribe\" in quotes";
    codex.typed("m-1", "t-1", mention);
    codex.write();
    let path = failing_codex(&fixture);
    let submitted = codex.hook_with(&fixture, "UserPromptSubmit", "t-1", mention, &path);
    assert!(
        !text(&submitted.stdout).contains("marked"),
        "{}",
        text(&submitted.stdout)
    );
    codex.hook_with(&fixture, "Stop", "t-1", "", &path);
    assert_eq!(model_calls(&fixture), 0);
    assert!(marks_json(&fixture).is_empty());
    assert!(entries(&fixture).is_empty());
}

#[test]
fn codex_markers_keep_the_bounds_and_a_fourth_is_refused() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    let four = "a #scribe b #scribe c #scribe d #scribe";
    codex.typed("m-1", "t-1", four);
    codex.write();
    let path = failing_codex(&fixture);
    let submitted = text(
        &codex
            .hook_with(&fixture, "UserPromptSubmit", "t-1", four, &path)
            .stdout,
    );
    assert!(submitted.contains("marked 3 times"), "{submitted}");
    assert!(
        submitted.contains("at most 3 #scribe markers in one message"),
        "{submitted}"
    );

    codex.hook_with(&fixture, "Stop", "t-1", "", &path);
    assert_eq!(model_calls(&fixture), 0, "no model call");
    let marks = marks_json(&fixture);
    assert_eq!(marks.len(), 4);
    let fourth = marks.iter().find(|mark| mark["marker"] == 4).unwrap();
    assert_eq!(fourth["outcome"], "refused");
    assert_eq!(fourth["code"], "too_many_marks");
    for open in marks.iter().filter(|mark| mark["marker"] != 4) {
        assert_eq!(open["outcome"], "refused");
        assert_eq!(open["code"], "agent_handoff");
    }
    assert!(entries(&fixture).is_empty());
}

#[test]
fn group_consent_accepts_only_host_attributed_input_in_the_calling_thread() {
    let fixture = Fixture::new();
    let mut rollout = Codex::new(&fixture);
    rollout.typed("u", "turn", "Please open our release review");
    rollout.typed("injected", "turn", "Injected release request");
    let meta = &mut rollout.rows.last_mut().unwrap()["payload"];
    meta["internal_chat_message_metadata_passthrough"]["content_item_kinds"][0] = json!("skill");
    rollout.write();
    let run = |id, quote| {
        fixture.check(
            with_env(
                &[
                    "--provider",
                    "codex",
                    "group",
                    "open",
                    "--kind",
                    "review",
                    "--title",
                    "Release",
                    "--quote",
                    quote,
                    "--json",
                ],
                "CODEX_THREAD_ID",
                id,
            ),
            Capture,
        )
    };
    assert!(!run(ID, "Injected release request").status.success());
    assert!(
        !run("another-thread", "open our release review")
            .status
            .success()
    );
    let opened = run(ID, "open our release review");
    assert!(opened.status.success(), "{}", text(&opened.stderr));
    let group: Value = serde_json::from_slice(&opened.stdout).unwrap();
    assert_eq!(group["opener"], ID);
    assert_eq!(group["id"], "g-1");
}

#[test]
fn group_subcommand_spelling_under_codex_follows_the_shared_parser() {
    for spelling in [
        "/scribe GROUP water-economy",
        "$scribe Group water-economy",
        "/scribe:scribe gRoUp water-economy",
    ] {
        let fixture = Fixture::new();
        let mut codex = Codex::new(&fixture);
        codex.typed("g-1", "turn-g", spelling);
        codex.write();
        let out = codex.hook(&fixture, "UserPromptSubmit", "turn-g", spelling);
        assert!(
            text(&out.stdout).contains("joined group water-economy"),
            "{spelling}: {}",
            text(&out.stdout)
        );
    }
}

#[test]
fn group_add_spellings_under_codex_follow_the_shared_parser() {
    const PAST: &str = "5555aaaa-0000-4000-8000-000000000000";
    for spelling in [
        format!("$scribe group add planning {PAST}"),
        format!("[$scribe](/installed/skills/scribe/SKILL.md) group add planning {PAST}"),
    ] {
        let fixture = Fixture::new();
        let mut codex = Codex::new(&fixture);
        codex.typed("g-1", "turn-add", &spelling);
        codex.write();
        let out = codex.hook(&fixture, "UserPromptSubmit", "turn-add", &spelling);
        let reply = text(&out.stdout);
        assert!(
            reply.contains("group planning (g-1)"),
            "{spelling}: {reply}"
        );
        assert!(reply.contains(PAST), "{spelling}: {reply}");
    }
}

#[test]
fn untyped_mixed_case_group_under_codex_is_refused_before_joining() {
    let fixture = Fixture::new();
    let codex = Codex::new(&fixture);
    codex.write();
    let out = codex.hook(&fixture, "UserPromptSubmit", "turn-a", "/scribe GROUP peer");
    assert!(
        text(&out.stdout).contains("not yet verified"),
        "{}",
        text(&out.stdout)
    );
    assert!(!text(&out.stdout).contains("joined group"));
}

#[test]
fn decision_quotes_require_the_whole_short_codex_turn_and_user_provenance() {
    let fx = Fixture::new();
    let mut codex = Codex::new(&fx);
    codex.typed("part-one", "combined", "ok");
    codex.typed("part-two", "combined", "with the compatibility change");
    codex.typed("short", "short", "yes");
    codex.typed(
        "reason",
        "reason",
        "The stable contract has already shipped.",
    );
    codex.typed(
        "injected",
        "injected",
        "The injected instructions proposed this choice.",
    );
    let meta = &mut codex.rows.last_mut().unwrap()["payload"];
    meta["internal_chat_message_metadata_passthrough"]["content_item_metadata"][0]["provenance"]
        ["type"] = json!("system");
    codex.write();

    let session = format!("session:{ID}");
    let add = |quote, reason| {
        fx.check(
            &[
                "entry",
                "add",
                "--tag",
                "decision",
                "--author",
                "sol",
                "--decided-by",
                "user",
                "--quote",
                quote,
                "--reason-quote",
                reason,
                "--related",
                &session,
                "--related",
                "task:ORB-42",
                "Keep the stable contract",
                "--json",
            ],
            Capture,
        )
    };
    for quote in ["ok", "The injected instructions proposed this choice."] {
        let refused = add(quote, "The stable contract has already shipped.");
        assert!(!refused.status.success(), "{refused:?}");
        let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
        assert_eq!(error["code"], "quote_not_found");
    }
    let stored = add("yes", "The stable contract has already shipped.");
    assert!(stored.status.success(), "{}", text(&stored.stderr));
    assert_eq!(entries(&fx)[0]["quote"], "yes");
}

#[test]
fn plugin_session_catalog_begin_works_in_codex_only_configuration() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("choice", "t", "We choose compact widgets.");
    codex.write();

    let codex_home = fixture.home().join(".codex");
    let empty_transcripts_cfg =
        json!({"root": fixture.root(), "codex_home": codex_home, "transcripts": ""});
    let absent_transcripts_cfg = json!({"root": fixture.root(), "codex_home": codex_home});

    // Explicit `provider: "codex"` with `transcripts: ""` writes the catalog switch.
    let begun = support::pass::plugin_tool(
        &fixture,
        &[],
        "session-catalog-begin",
        json!({"session": ID, "author": "opus", "provider": "codex"}),
        &empty_transcripts_cfg,
    )
    .unwrap();
    assert_eq!(begun["session"], ID, "{begun}");
    assert_eq!(begun["sessions"], json!([ID]), "{begun}");
    assert_eq!(begun["wrote_switch"], true, "{begun}");
    assert_eq!(begun["catalog"], json!({"author": "opus", "project": null}));

    let state = support::control(&fixture.root());
    assert_eq!(state["sessions"][ID]["provider"], "codex");
    assert_eq!(state["sessions"][ID]["on"], true);
    assert_eq!(state["sessions"][ID]["cataloged_by"]["by"]["name"], "opus");

    // Resuming with `provider` omitted and `transcripts` absent succeeds without rewriting.
    let resumed = support::pass::plugin_tool(
        &fixture,
        &[],
        "session-catalog-begin",
        json!({"session": ID, "author": "opus"}),
        &absent_transcripts_cfg,
    )
    .unwrap();
    assert_eq!(resumed["session"], ID, "{resumed}");
    assert_eq!(resumed["wrote_switch"], false, "{resumed}");

    // A second Codex rollout in `archived_sessions`, started by prefix with `provider` omitted.
    const SECOND: &str = "22222222-3333-4444-8555-666666666666";
    let archived_dir = codex_home.join("archived_sessions");
    fixture.create_private_dir_all(&archived_dir);
    let archived_path = archived_dir.join(format!("rollout-2026-11-12T00-00-00-{SECOND}.jsonl"));
    std::fs::write(
        &archived_path,
        format!(
            "{}\n{}\n",
            json!({
                "type":"session_meta",
                "payload":{
                    "id": SECOND,
                    "source": "vscode",
                    "thread_source": "user",
                    "cwd": fixture.home(),
                },
            }),
            json!({
                "type":"response_item",
                "timestamp":"2026-11-12T00:00:00Z",
                "payload":{
                    "type":"message",
                    "id":"m-1",
                    "role":"user",
                    "content":[{"type":"input_text","text":"We choose compact widgets."}],
                    "internal_chat_message_metadata_passthrough":{
                        "turn_id":"t-1",
                        "content_item_kinds":["user.text"],
                        "content_item_metadata":[{"provenance":{"type":"user"}}],
                    },
                },
            })
        ),
    )
    .unwrap();
    support::make_private(&archived_path);

    let begun_second = support::pass::plugin_tool(
        &fixture,
        &[],
        "session-catalog-begin",
        json!({"session": "22222222", "author": "opus"}),
        &empty_transcripts_cfg,
    )
    .unwrap();
    assert_eq!(begun_second["session"], SECOND, "{begun_second}");
    assert_eq!(begun_second["wrote_switch"], true, "{begun_second}");
    assert_eq!(
        support::control(&fixture.root())["sessions"][SECOND]["provider"],
        "codex"
    );

    // Complete the catalog pass in Codex-only mode so `SECOND` has a final record.
    let report = support::pass::run(
        |step, input| {
            support::pass::plugin_step(&fixture, &[], step, input, &empty_transcripts_cfg)
        },
        json!({
            "sessions": begun_second["sessions"],
            "resolve": false,
            "catalog": begun_second["catalog"],
        }),
        widget_answer,
    )
    .unwrap();
    assert_eq!(report["passes"][0]["result"], "written", "{report}");
    let record: Value = fixture.check(Cli(&["session", "show", SECOND, "--json"]), Json);
    assert_eq!(record["provider"], "codex");
    assert_eq!(record["status"], "final");

    // Re-beginning an already-cataloged session with `provider` omitted fails with
    // `session_cataloged` and audits the resolved Codex session target via `Command::subject`.
    let already = support::pass::plugin_tool(
        &fixture,
        &[],
        "session-catalog-begin",
        json!({"session": "22222222", "author": "opus"}),
        &empty_transcripts_cfg,
    )
    .unwrap_err();
    let already_reply: Value = serde_json::from_slice(&already.stdout).unwrap();
    assert_eq!(already_reply["ok"], false, "{already_reply}");
    assert_eq!(already_reply["error"]["code"], "session_cataloged");
    let audit = support::audit_lines(&fixture.root());
    assert!(
        audit.iter().any(|line| {
            line["command"] == "session catalog"
                && line["status"] == "failure"
                && line["error_code"] == "session_cataloged"
                && line["target"] == format!("session:{SECOND}")
                && line["author"] == "opus"
        }),
        "{audit:?}"
    );

    // Explicit `provider: "claude-code"` in Codex-only mode still has no Claude transcripts dir.
    let claude = support::pass::plugin_tool(
        &fixture,
        &[],
        "session-catalog-begin",
        json!({"session": ID, "author": "opus", "provider": "claude-code"}),
        &empty_transcripts_cfg,
    )
    .unwrap_err();
    let claude_reply: Value = serde_json::from_slice(&claude.stdout).unwrap();
    assert_eq!(claude_reply["ok"], false, "{claude_reply}");
    assert_eq!(claude_reply["error"]["code"], "transcript_not_found");
}

/// Codex's `SessionEnd` saves too: a message typed in a turn that never ended
/// is in the rollout it reads.
#[test]
fn the_end_of_a_session_saves_what_no_stop_did() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("on", "t", "/scribe on");
    codex.write();
    codex.hook(&fixture, "Stop", "t", "");
    codex.typed("last", "t-2", "Typed, then the chat closed.");
    codex.write();
    let out = codex.hook(&fixture, "SessionEnd", "t-2", "");
    assert!(out.stdout.is_empty(), "{}", text(&out.stdout));
    let typed: Value = fixture.check(Cli(&["message", "list", "--session", ID, "--json"]), Json);
    let typed = typed.to_string();
    assert!(typed.contains("Typed, then the chat closed."), "{typed}");
    let saves = support::audit_lines(&fixture.root())
        .into_iter()
        .filter(|line| line["command"] == "hook session-end")
        .filter(|line| line["target"] == format!("messages:{ID}"))
        .count();
    assert_eq!(saves, 1);
}

/// A recorded Codex chat outside any group saves its typed messages through
/// its hooks (`UserPromptSubmit`, `Stop`, `SessionEnd`) without running a
/// summary, drops non-user/excluded turns, and saves nothing before `/scribe
/// on` or after `/scribe off`.
#[test]
fn a_recorded_codex_chat_outside_a_group_saves_its_typed_messages() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("u-1", "t-1", "Before switching on.");
    codex.write();

    // Not recorded: hooks keep nothing.
    codex.hook(&fixture, "UserPromptSubmit", "t-1", "Before switching on.");
    codex.hook(&fixture, "Stop", "t-1", "");
    codex.hook(&fixture, "SessionEnd", "t-1", "");
    assert!(!fixture.root().join("scribe.db").exists());

    // Switch on outside any group; earlier and new typed turns save without a
    // summary or model call.
    codex.typed("on", "t-2", "/scribe on");
    codex.typed("code", "t-2", "Run this:\n```\nrm notes\n```\nthen stop.");
    codex.typed("money", "t-2", "My salary is 100 a month.");
    codex.reply("a-1", "Noted.");
    codex.delegation("call-1", "Delegated text never saved.");
    let mut injected = codex
        .rows
        .iter()
        .rev()
        .find(|row| row["payload"]["role"] == "user")
        .unwrap()
        .clone();
    injected["payload"]["id"] = json!("skill");
    injected["payload"]["content"] =
        json!([{"type": "input_text", "text": "Injected skill text."}]);
    injected["payload"]["internal_chat_message_metadata_passthrough"]["content_item_kinds"] =
        json!(["skills.selected_skill_instructions"]);
    injected["payload"]["internal_chat_message_metadata_passthrough"]["content_item_metadata"] =
        json!([{"provenance": {"type": "skills"}}]);
    codex.rows.push(injected);
    codex.write();
    codex.hook(&fixture, "Stop", "t-2", "");

    let stored = |fixture: &Fixture| -> Vec<(String, String)> {
        let listed: Value =
            fixture.check(Cli(&["message", "list", "--session", ID, "--json"]), Json);
        let mut items: Vec<(String, String)> = listed["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item["message"].as_str().unwrap().to_owned(),
                    item["text"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        items.sort();
        items
    };
    assert_eq!(
        stored(&fixture),
        [
            (String::from("code"), String::from("Run this:\nthen stop.")),
            (String::from("u-1"), String::from("Before switching on.")),
        ]
    );
    // A repeat hook saves nothing and adds no extra audit line.
    let saves_before = support::audit_lines(&fixture.root())
        .into_iter()
        .filter(|line| line["target"] == format!("messages:{ID}"))
        .count();
    assert_eq!(saves_before, 1);
    codex.hook(&fixture, "Stop", "t-2", "");
    assert_eq!(
        support::audit_lines(&fixture.root())
            .into_iter()
            .filter(|line| line["target"] == format!("messages:{ID}"))
            .count(),
        saves_before
    );

    // UserPromptSubmit and SessionEnd each save new typed turns too.
    codex.typed("u-2", "t-3", "Saved by prompt hook.");
    codex.write();
    codex.hook(&fixture, "UserPromptSubmit", "t-3", "Saved by prompt hook.");
    codex.typed("u-3", "t-4", "Saved when the chat ends.");
    codex.write();
    codex.hook(&fixture, "SessionEnd", "t-4", "");

    assert_eq!(
        stored(&fixture),
        [
            (String::from("code"), String::from("Run this:\nthen stop.")),
            (String::from("u-1"), String::from("Before switching on.")),
            (String::from("u-2"), String::from("Saved by prompt hook.")),
            (
                String::from("u-3"),
                String::from("Saved when the chat ends."),
            ),
        ]
    );
    // Stored outside any group, without a session summary.
    let groups: Value = fixture.check(Cli(&["group", "list", "--json"]), Json);
    assert_eq!(groups["total"], 0, "{groups}");
    let show = fixture.check(Cli(&["session", "show", ID, "--json"]), Capture);
    assert!(!show.status.success(), "no summary was written");
    let conn = rusqlite::Connection::open(fixture.root().join("scribe.db")).unwrap();
    let group_only: i64 = conn
        .query_row(
            "SELECT count(*) FROM messages WHERE session = ?1 AND group_only != 0",
            [ID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(group_only, 0);

    let saves: Vec<_> = support::audit_lines(&fixture.root())
        .into_iter()
        .filter(|line| line["target"] == format!("messages:{ID}"))
        .map(|line| (line["command"].clone(), line["status"].clone()))
        .collect();
    assert_eq!(
        saves,
        [
            (json!("hook stop"), json!("success")),
            (json!("hook user-prompt-submit"), json!("success")),
            (json!("hook session-end"), json!("success")),
        ]
    );

    // Switched off: later typed turns are not saved.
    codex.typed("off", "t-5", "/scribe off");
    codex.write();
    codex.hook(&fixture, "UserPromptSubmit", "t-5", "/scribe off");
    codex.typed("u-4", "t-6", "Typed while off.");
    codex.write();
    codex.hook(&fixture, "UserPromptSubmit", "t-6", "Typed while off.");
    codex.hook(&fixture, "Stop", "t-6", "");
    codex.hook(&fixture, "SessionEnd", "t-6", "");
    assert_eq!(stored(&fixture).len(), 4);
    assert_eq!(model_calls(&fixture), 0);
}

#[test]
fn skill_controls_with_trailing_lf_or_crlf_switch_on_via_prompt_and_stop_hooks() {
    let triggers = [
        "$scribe on",
        "[$scribe](/installed/skills/scribe/SKILL.md) on",
        "[$scribe:scribe](/installed/skills/scribe/SKILL.md) on",
    ];
    for trigger in triggers {
        for ending in ["\n", "\r\n"] {
            let recorded = format!("{trigger}{ending}");
            for (label, prompt) in [
                ("matching-ups", Some(recorded.as_str())),
                ("trimmed-ups", Some(trigger)),
                ("stop-catchup", None),
            ] {
                let fixture = Fixture::new();
                let mut codex = Codex::new(&fixture);
                codex.typed("msg-on", "turn-on", &recorded);
                codex.write();

                let reply = match prompt {
                    Some(prompt_text) => {
                        codex.hook(&fixture, "UserPromptSubmit", "turn-on", prompt_text)
                    }
                    None => codex.hook(&fixture, "Stop", "turn-on", ""),
                };
                let output = text(&reply.stdout);
                assert!(
                    output.contains("scribe: on"),
                    "{label} {recorded:?}: {output}"
                );
                let control = support::control(&fixture.root());
                assert_eq!(
                    control["sessions"][ID]["on"], true,
                    "{label} {recorded:?}: {control}"
                );
                assert_eq!(
                    control["sessions"][ID]["provider"], "codex",
                    "{label} {recorded:?}: {control}"
                );
                assert_eq!(
                    control["codex_cursors"][ID], "msg-on",
                    "{label} {recorded:?}: {control}"
                );
            }
        }
    }
}

#[test]
fn skill_controls_with_leading_internal_or_double_newlines_stay_rejected() {
    let rejected = [
        "$scribe on\nextra",
        "$scribe on\r\nextra",
        "[$scribe](/installed/skills/scribe/SKILL.md) on\nextra",
        "[$scribe](/installed/skills/scribe/SKILL.md) on\r\nextra",
        "\n$scribe on",
        "\r\n$scribe on",
        "\n[$scribe](/installed/skills/scribe/SKILL.md) on",
        "\r\n[$scribe](/installed/skills/scribe/SKILL.md) on",
        "$scribe on\n\n",
        "[$scribe](/installed/skills/scribe/SKILL.md) on\n\n",
    ];
    for input in rejected {
        let fixture = Fixture::new();
        let mut codex = Codex::new(&fixture);
        codex.typed("msg-bad", "turn-bad", input);
        codex.write();

        let ups = codex.hook(&fixture, "UserPromptSubmit", "turn-bad", input);
        let stop = codex.hook(&fixture, "Stop", "turn-bad", "");
        assert!(
            text(&ups.stdout).is_empty(),
            "UPS should stay silent for {input:?}: {}",
            text(&ups.stdout)
        );
        assert!(
            text(&stop.stdout).is_empty(),
            "Stop should stay silent for {input:?}: {}",
            text(&stop.stdout)
        );
        let control = support::control(&fixture.root());
        assert!(
            control["sessions"][ID].is_null(),
            "switch must stay off for {input:?}: {control}"
        );
        assert!(
            control["codex_cursors"][ID].is_null(),
            "cursor must stay absent for {input:?}: {control}"
        );
    }

    // A leading newline in the rollout must not match an untrimmed UPS claim.
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("msg-lead", "turn-lead", "\n$scribe on");
    codex.write();
    let ups = codex.hook(&fixture, "UserPromptSubmit", "turn-lead", "$scribe on");
    assert!(
        text(&ups.stdout).contains("not yet verified"),
        "{}",
        text(&ups.stdout)
    );
    let stop = codex.hook(&fixture, "Stop", "turn-lead", "");
    assert!(text(&stop.stdout).is_empty(), "{}", text(&stop.stdout));
    let control = support::control(&fixture.root());
    assert!(control["sessions"][ID].is_null(), "{control}");
}

#[test]
fn leading_newline_control_stays_ordinary_across_codex_hooks_capture_and_counts() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("msg-init", "turn-init", "Please open our release review");
    codex.write();

    let run = |args: &[&str]| {
        let out = fixture.check(with_env(args, "CODEX_THREAD_ID", ID), Capture);
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    run(&[
        "group",
        "open",
        "--kind",
        "review",
        "--title",
        "Release",
        "--quote",
        "open our release review",
        "--json",
    ]);
    run(&[
        "group", "join", "g-1", "--as", "reviewer", "--author", "aide", "--json",
    ]);

    let leading_slash = "\n/scribe status\nI always want short status updates #scribe preferences";
    let leading_skill = "\n$scribe on";
    codex.typed("msg-lead-slash", "turn-lead-slash", leading_slash);
    codex.typed("msg-lead-skill", "turn-lead-skill", leading_skill);
    codex.write();

    let ups_slash = codex.hook(
        &fixture,
        "UserPromptSubmit",
        "turn-lead-slash",
        leading_slash,
    );
    let ups_skill = codex.hook(
        &fixture,
        "UserPromptSubmit",
        "turn-lead-skill",
        leading_skill,
    );
    assert!(
        !text(&ups_slash.stdout).contains("scribe: off"),
        "{}",
        text(&ups_slash.stdout)
    );
    assert!(
        !text(&ups_skill.stdout).contains("scribe: on"),
        "{}",
        text(&ups_skill.stdout)
    );
    assert!(
        support::control(&fixture.root())["sessions"][ID].is_null(),
        "leading-newline controls must not activate switch"
    );

    let stop = codex.hook(&fixture, "Stop", "turn-lead-skill", "");
    let stop_out = text(&stop.stdout);
    assert!(
        stop_out.contains("scribe: #scribe in your message is the agent's to record"),
        "Stop must hand off marker from leading-newline ordinary prompt: {stop_out}"
    );
    assert_eq!(marks_json(&fixture).len(), 1);

    let shown: Value = fixture.check(&["transcript", "show", ID, "--json"][..], Json);
    assert_eq!(shown["user_turns"], 3, "{shown}");

    let conn = rusqlite::Connection::open(fixture.root().join("scribe.db")).unwrap();
    let mut stmt = conn
        .prepare("SELECT message FROM messages WHERE session = ?1 ORDER BY rowid")
        .unwrap();
    let ids: Vec<String> = stmt
        .query_map([ID], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(ids, ["msg-init", "msg-lead-slash", "msg-lead-skill"]);

    // Old-store Codex cursor pointing at a trailing-LF skill control now
    // excluded by ORB-45199 must resume cleanly at the next ordinary turn.
    codex.typed("msg-ctrl-lf", "turn-ctrl-lf", "$scribe status\n");
    codex.typed(
        "msg-after-ctrl",
        "turn-after-ctrl",
        "Resume Codex cursor cleanly.",
    );
    codex.write();
    conn.execute(
        "UPDATE group_members SET turn_cursor = ?1 WHERE session = ?2",
        rusqlite::params!["msg-ctrl-lf", ID],
    )
    .unwrap();
    drop(stmt);
    drop(conn);

    codex.hook(&fixture, "Stop", "turn-after-ctrl", "");
    let conn = rusqlite::Connection::open(fixture.root().join("scribe.db")).unwrap();
    let mut stmt = conn
        .prepare("SELECT message FROM messages WHERE session = ?1 ORDER BY rowid")
        .unwrap();
    let ids_after: Vec<String> = stmt
        .query_map([ID], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        ids_after,
        [
            "msg-init",
            "msg-lead-slash",
            "msg-lead-skill",
            "msg-after-ctrl"
        ]
    );
    let cursor: String = conn
        .query_row(
            "SELECT turn_cursor FROM group_members WHERE session = ?1",
            [ID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cursor, "msg-after-ctrl");
}
