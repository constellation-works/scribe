//! End-to-end tests of `scribe plugin call`, the Orbit exec backend
//! (docs/design/0-scribe/2_design.md §1, §10 S5): every outcome other than a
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
use support::text;

#[test]
fn unknown_tools_are_refused() {
    let setup = Setup::new();
    let reply = setup.reply("scribe.delete-everything", json!({}), setup.root_config());
    assert_eq!(error_code(&reply), "unknown_tool");
}

/// The tools an `unknown_tool` reply says the binary serves.
fn served_tools(setup: &Setup) -> Vec<String> {
    let reply = setup.reply("scribe.session-pass", json!({}), setup.root_config());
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
    let setup = Setup::new();
    // The tool an installed 0.3.0 plugin from before the split still calls.
    let reply = setup.reply("scribe.session-pass", json!({}), setup.root_config());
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
    // The staging step is a command; its behavior is tested in
    // `the_upgrade_step_stages_outside_a_checkout_whatever_tmpdir_is`.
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
    let mut served = served_tools(&setup);
    declared.sort();
    served.sort();
    assert_eq!(served, declared);
}

/// The upgrade command the `unknown_tool` reply suggests, with the checkout placeholder filled.
fn upgrade_command(setup: &Setup, checkout: &std::path::Path) -> String {
    let reply = setup.reply("scribe.session-pass", json!({}), setup.root_config());
    let message = reply["error"]["message"].as_str().unwrap();
    let command = message
        .split('`')
        .find(|part| part.contains("PLUGIN_SRC="))
        .unwrap_or_else(|| panic!("no staging command in {message}"));
    command.replace("<scribe checkout>", checkout.to_str().unwrap())
}

#[test]
fn the_upgrade_step_stages_outside_a_checkout_whatever_tmpdir_is() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let setup = Setup::new();
    // A checkout holding the plugin tree; TMPDIR points inside it.
    let checkout = setup.fx.elsewhere("checkout");
    let plugin = checkout.join("plugin/.orbit-plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(plugin.join("plugin.yaml"), "name: scribe\n").unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&checkout)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
    };
    git(&["init", "-q"]);
    let tmpdir = checkout.join("tmp");
    std::fs::create_dir_all(&tmpdir).unwrap();
    // `orbit` records the source it is given and where it sits.
    let log = setup.fx.elsewhere("orbit-args");
    setup.fx.fake_program(
        "orbit",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{log}'\n",
            log = log.display()
        ),
    );
    let command = upgrade_command(&setup, &checkout);
    let mut shell = Command::new("sh");
    shell
        .args(["-c", &command])
        .env("TMPDIR", &tmpdir)
        .env("PATH", setup.fx.program_path())
        .current_dir(&checkout);
    let out = shell.output().unwrap();
    assert!(out.status.success(), "{command}\n{}", text(&out.stderr));
    let args = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(&args[..2], ["plugin", "upgrade"], "{args:?}");
    assert_eq!(&args[2..3], ["scribe"], "{args:?}");
    assert_eq!(args[4], "--grant", "{args:?}");
    let source = std::path::Path::new(args[3]);
    assert_eq!(source.file_name().unwrap(), ".orbit-plugin", "{source:?}");
    assert!(
        !source.starts_with(&checkout),
        "{source:?} is in the checkout"
    );
    assert!(!source.starts_with(&tmpdir), "{source:?} is under TMPDIR");
    assert!(
        source.join("plugin.yaml").is_file(),
        "{source:?} is not a copy"
    );
    let inside = Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .current_dir(source)
        .output()
        .unwrap();
    assert!(
        !inside.status.success(),
        "{source:?} is inside a repository"
    );
    std::fs::remove_dir_all(source.parent().unwrap()).unwrap();

    // A staging directory inside a repository is refused and nothing is upgraded.
    std::fs::remove_file(&log).unwrap();
    let fake = setup.fx.elsewhere("bin/mktemp");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nmkdir -p '{0}/stage'\necho '{0}/stage'\n",
            checkout.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let refused = shell.output().unwrap();
    assert!(
        text(&refused.stderr).contains("is inside a repository"),
        "{}",
        text(&refused.stderr)
    );
    assert!(
        !log.exists(),
        "orbit ran against a staging directory in a repository"
    );
}

#[test]
fn every_tool_a_job_calls_is_a_tool_the_binary_serves() {
    let setup = Setup::new();
    let served = served_tools(&setup);
    let calls = conformance::definition_tool_calls();
    assert!(
        calls.len() >= 4,
        "the jobs and activities were not scanned: {calls:?}"
    );
    for (path, tools) in &calls {
        for tool in tools {
            assert!(
                served.contains(tool),
                "{path} calls {tool}, which this binary does not serve; it serves {served:?}"
            );
            // An empty config reaches the tool's own checks, never `unknown_tool`.
            let reply = setup.reply(tool, json!({}), json!({}));
            if reply["ok"] == false {
                assert_ne!(error_code(&reply), "unknown_tool", "{path}: {tool}");
            }
        }
    }
}

#[test]
fn the_routine_tools_refuse_any_input_key() {
    let setup = Setup::new();
    for tool in [
        "scribe.memory-refresh-prepare",
        "scribe.memory-refresh-apply",
    ] {
        let reply = setup.reply(tool, json!({"limit": 1}), setup.root_config());
        assert_eq!(error_code(&reply), "invalid_input", "{tool}");
    }
    let pass_cfg =
        json!({"root": setup.fx.root(), "transcripts": setup.fx.home().join(".claude/projects")});
    let invalid = setup.reply("scribe.session-pass-prepare", json!({"limit": 1}), pass_cfg);
    assert_eq!(error_code(&invalid), "invalid_input");
    // Store-backed memory-refresh-prepare -> retry -> apply -> nothing_new round-trip.
    let cfg = json!({"root": setup.fx.root().to_str().unwrap(), "profile_refresh_crew": "haiku"});
    let prepared = setup.reply("scribe.memory-refresh-prepare", json!({}), cfg.clone());
    assert_eq!(prepared["ok"], true, "{prepared}");
    assert_eq!(prepared["output"]["nothing_new"], false, "{prepared}");
    assert_eq!(prepared["output"]["crew"], "haiku", "{prepared}");
    let out = &prepared["output"];
    // Refused shape with allow_retry: true returns {status: "retry", correction}.
    let retry = setup.reply(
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
    let applied = setup.reply(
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
    let again = setup.reply("scribe.memory-refresh-prepare", json!({}), cfg);
    assert_eq!(again["ok"], true, "{again}");
    assert_eq!(again["output"]["nothing_new"], true, "{again}");
    assert_eq!(again["output"]["crew"], "haiku", "{again}");
}

#[test]
fn an_antigravity_only_plugin_call_reads_the_fixture_transcript() {
    let setup = Setup::new();
    let id = "c0ffee00-2222-4333-8444-555555555555";
    let home = setup.fx.home().join(".gemini/antigravity-cli");
    let dir = home.join("brain").join(id).join(".system_generated/logs");
    setup.fx.create_private_dir_all(&dir);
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
    let reply = setup.reply(
        "scribe.session-catalog-begin",
        json!({"session": id, "author": "opus"}),
        json!({
            "root": setup.fx.root(),
            "transcripts": "",
            "codex_home": "",
            "antigravity_home": home,
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["output"]["session"], id, "{reply}");
    assert_eq!(reply["output"]["wrote_switch"], true, "{reply}");
    let state = support::control(&setup.fx.root());
    assert_eq!(state["sessions"][id]["provider"], "antigravity");
    assert_eq!(state["sessions"][id]["on"], true);
    // Bound to its provider, the window goes to the Antigravity crew whatever
    // the other crew settings name, and with no Antigravity crew it stops
    // before any model call.
    let mut bound = json!({
        "root": setup.fx.root(), "transcripts": "", "antigravity_home": home,
        "session_provider_only": true, "session_claude_code_crew": "haiku",
        "session_codex_crew": "luna", "session_antigravity_crew": "",
        "session_distill_crew": "luna", "session_header_crew": "haiku",
    });
    let refused = setup.reply(
        "scribe.session-pass-prepare",
        json!({"sessions": [id]}),
        bound.clone(),
    );
    assert_eq!(error_code(&refused), "not_configured", "{refused}");
    bound["session_antigravity_crew"] = json!("hydrogen");
    let reply = setup.reply(
        "scribe.session-pass-prepare",
        json!({"sessions": [id]}),
        bound,
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let output = &reply["output"];
    assert_eq!(output["needs_model"], true, "{reply}");
    assert_eq!(output["session_distill_crew"], "hydrogen");
    assert_eq!(output["session_header_crew"], "hydrogen");
    assert!(output["session_distill_alternate_crew"].is_null());
    // Orbit checks the crew against the transcript's provider (ORB-37945).
    assert_eq!(output["session_required_provider"], "antigravity");
}

#[test]
fn a_non_string_provider_home_is_refused_instead_of_silently_disabled() {
    let setup = Setup::new();
    let valid = json!({
        "root": setup.fx.root(),
        "transcripts": setup.fx.home().join(".claude/projects"),
    });
    // A present but non-string home must not read as unset: with a valid
    // store and Claude path the call is refused, naming the setting.
    for key in ["antigravity_home", "codex_home"] {
        for bad in [json!(true), json!(42), json!(null), json!(["/x"])] {
            let mut config = valid.clone();
            config[key] = bad.clone();
            let reply = setup.reply("scribe.session-pass-prepare", json!({}), config);
            assert_eq!(error_code(&reply), "not_configured", "{key}={bad}: {reply}");
            assert_eq!(reply["error"]["retryable"], false, "{key}={bad}: {reply}");
            let message = reply["error"]["message"].as_str().unwrap();
            assert!(message.contains(key), "{key}={bad}: {message}");
        }
    }
    // Omitting the setting, or setting it empty, still disables discovery.
    let mut empty = valid.clone();
    empty["antigravity_home"] = json!("");
    for config in [valid, empty] {
        let reply = setup.reply("scribe.session-pass-prepare", json!({}), config);
        assert_eq!(reply["ok"], true, "{reply}");
    }
}

#[test]
fn a_non_string_transcripts_is_refused_instead_of_falling_back_to_another_provider() {
    let setup = Setup::new();
    let id = "c0ffee00-2222-4333-8444-555555555555";
    let agy_home = setup.fx.home().join(".gemini/antigravity-cli");
    setup.fx.create_private_dir_all(&agy_home);
    let homes = [
        json!({"codex_home": setup.fx.home().join(".codex")}),
        json!({"antigravity_home": agy_home}),
    ];
    // A present but non-string transcripts must not read as empty: with a
    // valid store and another provider configured the call is refused,
    // naming the setting, for both session tools that check it.
    let tools: [(&str, serde_json::Value); 2] = [
        ("scribe.session-pass-prepare", json!({})),
        (
            "scribe.session-catalog-begin",
            json!({"session": id, "author": "opus"}),
        ),
    ];
    for home in &homes {
        for bad in [
            json!(true),
            json!(42),
            json!(null),
            json!(["/abs/claude/projects"]),
        ] {
            let mut config = json!({"root": setup.fx.root()});
            config
                .as_object_mut()
                .unwrap()
                .extend(home.as_object().unwrap().clone());
            config["transcripts"] = bad.clone();
            for (tool, input) in &tools {
                let reply = setup.reply(tool, input.clone(), config.clone());
                assert_eq!(
                    error_code(&reply),
                    "not_configured",
                    "{tool} transcripts={bad} home={home}: {reply}"
                );
                assert_eq!(
                    reply["error"]["retryable"], false,
                    "{tool} transcripts={bad} home={home}: {reply}"
                );
                let message = reply["error"]["message"].as_str().unwrap();
                assert!(
                    message.contains("transcripts"),
                    "{tool} transcripts={bad} home={home}: {message}"
                );
            }
        }
    }
    // Omitting transcripts, setting it empty, or giving a valid absolute
    // path still works: the first two fall back to the other provider.
    for (key, home) in [
        ("codex_home", setup.fx.home().join(".codex")),
        ("antigravity_home", agy_home.clone()),
    ] {
        for transcripts in [None, Some(json!(""))] {
            let mut config = json!({"root": setup.fx.root(), key: home});
            if let Some(transcripts) = transcripts {
                config["transcripts"] = transcripts;
            }
            let reply = setup.reply("scribe.session-pass-prepare", json!({}), config);
            assert_eq!(reply["ok"], true, "{key}={home:?}: {reply}");
        }
    }
    let valid = json!({
        "root": setup.fx.root(),
        "transcripts": setup.fx.home().join(".claude/projects"),
    });
    let reply = setup.reply("scribe.session-pass-prepare", json!({}), valid);
    assert_eq!(reply["ok"], true, "{reply}");
}

#[test]
fn memory_refresh_prepares_under_the_provider_binding() {
    // The binding gates session distillation only (ORB-39042): under each
    // shipped package's defaults, which turn it on, memory refresh prepares
    // on its own crew exactly as with the binding off, and the model-free
    // tools still run.
    let setup = Setup::new();
    let root = setup.fx.root();
    for (package, defaults) in conformance::shipped_config_defaults() {
        assert_eq!(defaults["session_provider_only"], true, "{package}");
        let mut config = defaults;
        config["root"] = json!(root.to_str().unwrap());
        let mut unbound = config.clone();
        unbound["session_provider_only"] = json!(false);
        let tool = "scribe.memory-refresh-prepare";
        let reply = setup.reply(tool, json!({}), config.clone());
        assert_eq!(reply["ok"], true, "{package}: {reply}");
        assert_eq!(reply["output"]["nothing_new"], false, "{package}");
        assert_eq!(reply["output"]["crew"], "haiku", "{package}");
        let off = setup.reply(tool, json!({}), unbound);
        assert_eq!(reply, off, "{package}");
        // A malformed input is still invalid input.
        let reply = setup.reply(tool, json!({"limit": 1}), config.clone());
        assert_eq!(error_code(&reply), "invalid_input", "{package}: {reply}");
        let timeout = "cli subprocess exceeded 300s wall-clock timeout";
        let failover = setup.reply(
            "scribe.session-pass-failover",
            json!({"crew": "haiku", "errors": [timeout, null]}),
            config,
        );
        assert_eq!(failover["output"]["retry"], false, "{package}: {failover}");
        assert!(
            failover["output"]["crew"].is_null(),
            "{package}: {failover}"
        );
    }
    // The prepare the binding lets through still masks a configured secret:
    // here the user's name is the fixture's redacted token.
    let token = "ghp_testtoken1234567890";
    let seeded = std::fs::read_to_string(root.join("config.toml")).unwrap();
    setup
        .fx
        .config(&format!("{seeded}\n[user]\nname = \"{token}\"\n"));
    for (package, mut config) in conformance::shipped_config_defaults() {
        config["root"] = json!(root.to_str().unwrap());
        let reply = setup.reply("scribe.memory-refresh-prepare", json!({}), config);
        assert_eq!(reply["ok"], true, "{package}: {reply}");
        assert_eq!(
            reply["output"]["inputs"]["user_noun"], "[redacted:GITHUB_TOKEN]",
            "{package}: {reply}"
        );
        assert!(!reply.to_string().contains(token), "{package}: {reply}");
    }
}

#[test]
fn a_malformed_envelope_is_one_error_envelope() {
    let setup = Setup::new();
    assert_eq!(
        error_code(&setup.reply_raw(b"not json")),
        "invalid_envelope"
    );
    assert_eq!(
        error_code(
            &setup.reply_raw(
                br#"{"schema_version":2,"tool":"scribe.session-pass-prepare","input":{}}"#
            )
        ),
        "invalid_envelope"
    );
}

#[test]
fn an_envelope_over_one_mib_is_refused_not_truncated() {
    const CAP: usize = 1024 * 1024;
    let setup = Setup::new();
    let envelope = br#"{"schema_version":1,"tool":"scribe.delete-everything","input":{}}"#;
    let padded = |len: usize| {
        let mut raw = envelope.to_vec();
        raw.resize(len, b' ');
        raw
    };

    let at_cap = setup.reply_raw(&padded(CAP));
    assert_eq!(error_code(&at_cap), "unknown_tool", "{at_cap}");

    let over = setup.reply_raw(&padded(CAP + 1));
    assert_eq!(error_code(&over), "invalid_envelope", "{over}");
    assert_eq!(
        over["error"]["message"], "stdin is larger than 1 MiB",
        "{over}"
    );
    assert_eq!(over["error"]["retryable"], false, "{over}");
}
