//! End-to-end tests of `scribe plugin call`, the Orbit exec backend
//! (docs/design/scribe/2_design.md §1, §10 S5): every outcome other than a
//! routine tool's report is one error envelope with exit 0. The manifest's
//! contract tests are compiled in from the plugin tree.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "../../../plugin/.orbit-plugin/tests/conformance.rs"]
mod conformance;
#[path = "support/plugin.rs"]
mod subject;
mod support;

use serde_json::json;

use subject::*;

#[test]
fn unknown_tools_are_refused() {
    let s = Setup::new();
    let reply = s.reply("scribe.delete-everything", json!({}), s.root_config());
    assert_eq!(error_code(&reply), "unknown_tool");
}

/// The tools an `unknown_tool` reply says the binary serves.
fn served_tools(s: &Setup) -> Vec<String> {
    let reply = s.reply("scribe.session-pass", json!({}), s.root_config());
    assert_eq!(error_code(&reply), "unknown_tool", "{reply}");
    let message = reply["error"]["message"].as_str().unwrap();
    let served = message
        .split_once(" serves: ")
        .and_then(|(_, rest)| rest.split_once(". "))
        .unwrap_or_else(|| panic!("no served list in {message}"))
        .0;
    served.split(", ").map(str::to_owned).collect()
}

#[test]
fn an_unknown_tool_names_the_served_tools_and_the_upgrade_step() {
    let s = Setup::new();
    // The tool an installed 0.3.0 plugin from before the split still calls.
    let reply = s.reply("scribe.session-pass", json!({}), s.root_config());
    assert_eq!(error_code(&reply), "unknown_tool");
    assert_eq!(reply["error"]["retryable"], false, "{reply}");
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("scribe.session-pass is not a scribe tool"),
        "{message}"
    );
    assert!(message.contains("scribe.session-pass-prepare"), "{message}");
    assert!(message.contains("scribe.memory-refresh-apply"), "{message}");
    assert!(message.contains("orbit plugin upgrade scribe"), "{message}");
    // The source is a copy outside the repository, as the operator install says.
    assert!(message.contains("mktemp -d"), "{message}");
    assert!(
        message.contains("orbit plugin upgrade scribe \"$PLUGIN_SRC\" --grant fs"),
        "{message}"
    );
    assert!(
        !message.contains("upgrade scribe <scribe checkout>"),
        "{message}"
    );
    assert!(
        message.contains("workspace that owns the scribe routines"),
        "{message}"
    );
    // The served list is exactly the manifest's tools.
    let mut declared: Vec<String> = conformance::manifest_tool_names()
        .into_iter()
        .map(|name| format!("scribe.{name}"))
        .collect();
    let mut served = served_tools(&s);
    declared.sort();
    served.sort();
    assert_eq!(served, declared);
}

#[test]
fn every_tool_a_job_calls_is_a_tool_the_binary_serves() {
    let s = Setup::new();
    let served = served_tools(&s);
    let calls = conformance::definition_tool_calls();
    assert!(
        calls.len() >= 6,
        "the jobs and activities were not scanned: {calls:?}"
    );
    for (path, tools) in &calls {
        for tool in tools {
            assert!(
                served.contains(tool),
                "{path} calls {tool}, which this binary does not serve; it serves {served:?}"
            );
            // An empty config reaches the tool's own checks, never `unknown_tool`.
            let reply = s.reply(tool, json!({}), json!({}));
            if reply["ok"] == false {
                assert_ne!(error_code(&reply), "unknown_tool", "{path}: {tool}");
            }
        }
    }
}

#[test]
fn the_routine_tools_refuse_any_input_key() {
    let s = Setup::new();
    for tool in [
        "scribe.consistency-scan",
        "scribe.memory-refresh-prepare",
        "scribe.memory-refresh-apply",
    ] {
        let reply = s.reply(tool, json!({"limit": 1}), s.root_config());
        assert_eq!(error_code(&reply), "invalid_input", "{tool}");
    }
    let pass_cfg =
        json!({"root": s.fx.root(), "transcripts": s.fx.home().join(".claude/projects")});
    let invalid = s.reply("scribe.session-pass-prepare", json!({"limit": 1}), pass_cfg);
    assert_eq!(error_code(&invalid), "invalid_input");
    // Store-backed memory-refresh-prepare -> retry -> apply -> nothing_new round-trip.
    let cfg = json!({"root": s.fx.root().to_str().unwrap(), "profile_refresh_crew": "haiku"});
    let prepared = s.reply("scribe.memory-refresh-prepare", json!({}), cfg.clone());
    assert_eq!(prepared["ok"], true, "{prepared}");
    assert_eq!(prepared["output"]["nothing_new"], false, "{prepared}");
    assert_eq!(prepared["output"]["crew"], "haiku", "{prepared}");
    let out = &prepared["output"];
    // Refused shape with allow_retry: true returns {status: "retry", correction}.
    let retry = s.reply(
        "scribe.memory-refresh-apply",
        json!({
            "basis": out["basis"],
            "cursor_to": out["cursor_to"],
            "session_ids": out["session_ids"],
            "backlog": out["backlog"],
            "passed_stems": out["passed_stems"],
            "answer": {"profile": "not valid headings", "milestones": []},
            "allow_retry": true
        }),
        cfg.clone(),
    );
    assert_eq!(retry["ok"], true, "{retry}");
    assert_eq!(retry["output"]["status"], "retry", "{retry}");
    assert_eq!(retry["output"]["code"], "profile_shape", "{retry}");
    assert!(retry["output"]["correction"].is_string(), "{retry}");
    // Valid fixed answer commits revision 1 and advances the cursor.
    let applied = s.reply(
        "scribe.memory-refresh-apply",
        json!({
            "basis": out["basis"],
            "cursor_to": out["cursor_to"],
            "session_ids": out["session_ids"],
            "backlog": out["backlog"],
            "passed_stems": out["passed_stems"],
            // The activity's step output, as Orbit records it: the answer
            // beside its own record of the invocation.
            "answer": support::pass::orbit_output(&json!({
                "profile":
                    "## Role and work\n\n## Current focus\n\n## Projects\n- scribe.\n\n## Goals\n\n## Environment\n\n## How they work\n\n## Pinned\n\n",
                "milestones": []
            })),
            "allow_retry": false
        }),
        cfg.clone(),
    );
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(applied["output"]["status"], "written", "{applied}");
    assert_eq!(applied["output"]["revision"], 1, "{applied}");
    // Second prepare sees nothing new.
    let again = s.reply("scribe.memory-refresh-prepare", json!({}), cfg);
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(again["output"]["nothing_new"], true, "{again}");
    assert_eq!(again["output"]["crew"], "haiku", "{again}");
}

#[test]
fn an_antigravity_only_plugin_call_reads_the_fixture_transcript() {
    let s = Setup::new();
    let id = "c0ffee00-2222-4333-8444-555555555555";
    let home = s.fx.home().join(".gemini/antigravity-cli");
    let dir = home.join("brain").join(id).join(".system_generated/logs");
    s.fx.create_private_dir_all(&dir);
    let path = dir.join("transcript.jsonl");
    let row = json!({
        "step_index": 1,
        "source": "USER_EXPLICIT",
        "type": "USER_INPUT",
        "status": "DONE",
        "created_at": "2026-11-15T10:00:00Z",
        "content": "<USER_REQUEST>Keep addorchid notes.</USER_REQUEST>"
    });
    std::fs::write(&path, format!("{row}\n")).unwrap();
    support::make_private(&path);
    let reply = s.reply(
        "scribe.session-catalog-begin",
        json!({"session": id, "author": "opus"}),
        json!({
            "root": s.fx.root(),
            "transcripts": "",
            "codex_home": "",
            "antigravity_home": home,
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["output"]["session"], id, "{reply}");
    assert_eq!(reply["output"]["wrote_switch"], true, "{reply}");
    let state = support::control(&s.fx.root());
    assert_eq!(state["sessions"][id]["provider"], "antigravity");
    assert_eq!(state["sessions"][id]["on"], true);
}

#[test]
fn a_malformed_envelope_is_one_error_envelope() {
    let s = Setup::new();
    assert_eq!(error_code(&s.reply_raw(b"not json")), "invalid_envelope");
    assert_eq!(
        error_code(
            &s.reply_raw(
                br#"{"schema_version":2,"tool":"scribe.session-pass-prepare","input":{}}"#
            )
        ),
        "invalid_envelope"
    );
}

#[test]
fn an_envelope_over_one_mib_is_refused_not_truncated() {
    const CAP: usize = 1024 * 1024;
    let s = Setup::new();
    let envelope = br#"{"schema_version":1,"tool":"scribe.delete-everything","input":{}}"#;
    let padded = |len: usize| {
        let mut raw = envelope.to_vec();
        raw.resize(len, b' ');
        raw
    };

    let at_cap = s.reply_raw(&padded(CAP));
    assert_eq!(error_code(&at_cap), "unknown_tool", "{at_cap}");

    let over = s.reply_raw(&padded(CAP + 1));
    assert_eq!(error_code(&over), "invalid_envelope", "{over}");
    assert_eq!(
        over["error"]["message"], "stdin is larger than 1 MiB",
        "{over}"
    );
    assert_eq!(over["error"]["retryable"], false, "{over}");
}
