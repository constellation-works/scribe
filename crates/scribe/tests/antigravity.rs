//! Binary-level Antigravity lifecycle hooks (ORB-29934) on synthetic
//! conversation logs: `scribe --provider antigravity hook ...` decodes the
//! plugin's camelCase payloads and prints Antigravity hook JSON.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/antigravity.rs"]
mod subject;
mod support;

use serde_json::{Value, json};

use crate::support::command::Exit::{Capture, Code, Success};
use crate::support::command::Text;
use subject::*;
use support::text;

#[test]
fn session_start_shows_the_start_lines_to_the_user_or_prints_an_empty_object() {
    let fixture = support::Fixture::new();
    let agy = Agy::new(&fixture);
    agy.write();
    let empty = Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", ""));
    assert_eq!(empty, json!({}));

    open_proposal(&fixture);
    let reply = Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", ""));
    // The count reaches the user, never the model: a claim alone injects
    // no context.
    assert_eq!(
        user_markdown(&reply),
        "scribe: 1 proposal to review — scribe proposal list",
        "{reply}"
    );
    assert_eq!(injected_system(&reply), "", "{reply}");
    assert!(reply.get("terminationBehavior").is_none(), "{reply}");

    // A payload for another event is refused at this entry point.
    let wrong = Agy::hook(&fixture, "session-start", &agy.payload("Stop", ""));
    assert!(user_markdown(&wrong).contains("hookEventName"), "{wrong}");
}

#[test]
fn session_start_keeps_a_full_claim_queue_out_of_the_model_context() {
    // The preferences tag at its cap (10), then the store at its cap (20).
    for (extra, total) in [(0, 10), (10, 20)] {
        let fixture = support::Fixture::new();
        let agy = Agy::new(&fixture);
        agy.write();
        support::seed_open_claims(&fixture.root(), 1, 10, "preferences");
        if extra > 0 {
            support::seed_open_claims(&fixture.root(), 11, extra, "decisions");
        }
        let reply = Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", ""));
        assert_eq!(
            user_markdown(&reply),
            format!("scribe: {total} proposals to review — scribe proposal list"),
            "{reply}"
        );
        assert_eq!(injected_system(&reply), "", "{reply}");
    }
}

#[test]
fn scribe_controls_terminate_cleanly_once_per_turn() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.typed("/scribe on");
    agy.write();
    let on = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("/scribe on", 1),
    );
    assert_eq!(on["terminationBehavior"], "terminate", "{on}");
    assert_eq!(injected_system(&on), "");
    assert!(user_markdown(&on).contains("scribe: on"), "{on}");
    let state = support::control(&fixture.root());
    assert_eq!(state["sessions"][ID]["on"], true);
    assert_eq!(state["sessions"][ID]["provider"], "antigravity");

    // A later invocation of the same turn is a no-op.
    let before = support::snapshot(&fixture.root());
    let again = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("/scribe on", 2),
    );
    assert_eq!(again, json!({}));
    assert_eq!(
        support::snapshot(&fixture.root()),
        before,
        "replayed a turn"
    );
    // Nor does Stop replay it.
    let stop = Agy::hook(&fixture, "stop", &agy.stop("/scribe on", false));
    assert_eq!(stop, json!({}));
    assert_eq!(
        support::control(&fixture.root())["sessions"][ID]["on"],
        true
    );

    for (line, said) in [
        ("/scribe status", "scribe:"),
        ("/scribe group demo", "group"),
        (
            "/scribe catalog 99999999-2222-4333-8444-555555555555",
            "scribe",
        ),
        ("/scribe continue h-404", "continue"),
        ("/scribe off", "scribe: off"),
    ] {
        agy.reply("Done.");
        agy.typed(line);
        agy.write();
        let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
        assert_eq!(reply["terminationBehavior"], "terminate", "{line}: {reply}");
        assert!(user_markdown(&reply).contains(said), "{line}: {reply}");
        let repeat = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 2));
        assert_eq!(repeat, json!({}), "{line}");
    }
    assert_eq!(
        support::control(&fixture.root())["sessions"][ID]["on"],
        false
    );
}

#[test]
fn unverified_or_missing_transcripts_are_refused_and_stop_applies_verified_turns() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    // No log yet: a scribe line waits for Stop, an ordinary prompt is silent.
    let waiting = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("/scribe on", 1),
    );
    assert!(
        injected_system(&waiting).contains("waiting for the Antigravity transcript"),
        "{waiting}"
    );
    assert!(waiting.get("terminationBehavior").is_none(), "{waiting}");
    let plain = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation("hello", 1));
    assert_eq!(plain, json!({}));

    // The claimed input is not the log's last typed turn: forged.
    agy.typed("hello");
    agy.write();
    let forged = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("/scribe on", 1),
    );
    assert!(
        user_markdown(&forged).contains("not yet verified"),
        "{forged}"
    );
    assert!(forged.get("terminationBehavior").is_none(), "{forged}");
    // A request inside a skill wrapper is not typed either.
    agy.injected("/scribe on");
    agy.write();
    let skill = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("/scribe on", 1),
    );
    assert!(
        user_markdown(&skill).contains("not yet verified"),
        "{skill}"
    );
    assert!(
        !support::has_control(&fixture.root()),
        "an unverified line wrote"
    );

    // A log outside the configured roots fails the transcript check.
    let mut outside = agy.invocation("/scribe on", 1);
    outside["transcriptPath"] = json!(fixture.elsewhere("transcript.jsonl"));
    let refused = Agy::hook(&fixture, "user-prompt-submit", &outside);
    assert!(
        user_markdown(&refused).contains("not recorded"),
        "{refused}"
    );
    // A payload without a conversation id changes nothing.
    let mut anonymous = agy.invocation("/scribe on", 1);
    anonymous.as_object_mut().unwrap().remove("conversationId");
    let anonymous = Agy::hook(&fixture, "user-prompt-submit", &anonymous);
    assert!(
        user_markdown(&anonymous).contains("conversationId"),
        "{anonymous}"
    );
    assert!(!support::has_control(&fixture.root()));

    // Once the log has the typed line, Stop applies it and reports the answer.
    agy.typed("/scribe on");
    agy.write();
    let stop = Agy::hook(&fixture, "stop", &agy.stop("/scribe on", false));
    assert!(user_markdown(&stop).contains("scribe: on"), "{stop}");
    assert!(
        stop.get("decision").is_none(),
        "a control answer never asks to continue: {stop}"
    );
    assert_eq!(
        support::control(&fixture.root())["sessions"][ID]["on"],
        true
    );
}

#[test]
fn refused_stops_report_the_reason_without_asking_to_continue() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    // No log yet: the refusal reaches the user and never continues the turn.
    let waiting = Agy::hook(&fixture, "stop", &agy.stop("/scribe on", false));
    assert!(
        user_markdown(&waiting).contains("waiting for the Antigravity transcript"),
        "{waiting}"
    );
    for key in ["decision", "reason", "terminationBehavior"] {
        assert!(waiting.get(key).is_none(), "{key}: {waiting}");
    }

    agy.typed("hello");
    agy.write();
    // A log outside the configured roots fails the transcript check.
    let mut outside = agy.stop("hello", false);
    outside["transcriptPath"] = json!(fixture.elsewhere("transcript.jsonl"));
    let refused = Agy::hook(&fixture, "stop", &outside);
    assert!(
        user_markdown(&refused).contains("not recorded"),
        "{refused}"
    );
    assert!(refused.get("decision").is_none(), "{refused}");

    // A payload without a conversation id is refused too, and writes nothing.
    let mut anonymous = agy.stop("hello", false);
    anonymous.as_object_mut().unwrap().remove("conversationId");
    let anonymous = Agy::hook(&fixture, "stop", &anonymous);
    assert!(
        user_markdown(&anonymous).contains("conversationId"),
        "{anonymous}"
    );
    assert!(anonymous.get("decision").is_none(), "{anonymous}");
    assert!(
        !support::has_control(&fixture.root()),
        "a refused Stop wrote"
    );
}

#[test]
fn markers_echo_once_and_stop_hands_them_off_unless_continuing() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.typed(MARKED);
    agy.write();
    let first = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(MARKED, 1));
    assert!(first.get("terminationBehavior").is_none(), "{first}");
    assert!(user_markdown(&first).contains("scribe: marked"), "{first}");
    assert!(
        injected_system(&first).contains("record nothing for it before then"),
        "{first}"
    );
    let second = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(MARKED, 2));
    assert_eq!(second, json!({}));
    agy.reply("Short updates it is.");
    agy.write();

    // A continuation's Stop hands nothing over and records nothing.
    let continuing = Agy::hook(&fixture, "stop", &agy.stop(MARKED, true));
    assert_eq!(continuing, json!({}));
    assert!(marks_json(&fixture).is_empty());

    let stop = Agy::hook(&fixture, "stop", &agy.stop(MARKED, false));
    assert_eq!(stop["decision"], "continue", "{stop}");
    let reason = stop["reason"].as_str().unwrap();
    assert!(
        reason.contains("scribe entry add --tag preferences "),
        "{reason}"
    );
    assert!(reason.contains("short status updates"), "{reason}");
    assert!(reason.contains("--provider antigravity"), "{reason}");

    // Execute the command the handoff gave the agent. It must verify the
    // quote against Antigravity's transcript and record the marked preference.
    let command = reason
        .split("scribe entry add ")
        .nth(1)
        .and_then(|command| command.split(". If it marks nothing").next())
        .unwrap()
        .replace("<name>", "antigravity-test")
        .replace("<their words>", "I always want short status updates")
        .replace("<statement>", "The user prefers concise status updates.");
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
        entry.contains("The user prefers concise status updates."),
        "{entry}"
    );

    let marks = marks_json(&fixture);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0]["code"], "agent_handoff");

    // The continuation it asked for, and any later Stop, never loop.
    assert_eq!(
        Agy::hook(&fixture, "stop", &agy.stop(MARKED, true)),
        json!({})
    );
    assert_eq!(
        Agy::hook(&fixture, "stop", &agy.stop(MARKED, false)),
        json!({})
    );
}

#[test]
fn settling_lines_apply_once_across_invocations() {
    let fixture = support::Fixture::new();
    open_proposal(&fixture);
    let mut agy = Agy::new(&fixture);
    let line = "#scribe reject p-1";
    agy.typed(line);
    agy.write();
    let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
    assert!(reply.get("terminationBehavior").is_none(), "{reply}");
    assert!(user_markdown(&reply).contains("p-1"), "{reply}");
    assert_eq!(
        support::proposals_doc(&fixture.root())["proposals"][0]["state"],
        "rejected"
    );
    let before = support::snapshot(&fixture.root());
    let again = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 2));
    assert_eq!(again, json!({}));
    let stop = Agy::hook(&fixture, "stop", &agy.stop(line, false));
    assert_eq!(stop, json!({}));
    assert_eq!(support::snapshot(&fixture.root()), before, "settled twice");
}

#[test]
fn stop_marks_a_switched_on_session_due() {
    let fixture = support::Fixture::new();
    fixture.config("[catalog]\nevery_turns = 1\n");
    let mut agy = Agy::new(&fixture);
    agy.typed("/scribe on");
    agy.write();
    Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("/scribe on", 1),
    );
    support::set_switch(&fixture.root(), ID, "due", "0");
    assert_eq!(
        support::control(&fixture.root())["sessions"][ID]["due"],
        false
    );
    agy.typed("Let us keep going.");
    agy.reply("Going.");
    agy.write();
    assert_eq!(
        Agy::hook(&fixture, "stop", &agy.stop("Let us keep going.", false)),
        json!({})
    );
    assert_eq!(
        support::control(&fixture.root())["sessions"][ID]["due"],
        true
    );
}

#[test]
fn session_end_is_refused_and_the_plugin_bundle_is_valid() {
    let fixture = support::Fixture::new();
    let agy = Agy::new(&fixture);
    let out = fixture.check(
        &["hook", "session-end"],
        Code(2).stdin(agy.payload("SessionEnd", "").to_string().as_bytes()),
    );
    assert!(
        text(&out.stderr).contains("Antigravity has no SessionEnd hook"),
        "{}",
        text(&out.stderr)
    );

    let plugin = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugin/antigravity");
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(plugin.join("plugin.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["name"], "scribe");
    let hooks: Value =
        serde_json::from_str(&std::fs::read_to_string(plugin.join("hooks.json")).unwrap()).unwrap();
    let set = hooks["scribe"].as_object().unwrap();
    let events: Vec<&str> = set.keys().map(String::as_str).collect();
    assert_eq!(events, ["PreInvocation", "SessionStart", "Stop"]);
    for (event, verb) in [
        ("SessionStart", "session-start"),
        ("PreInvocation", "user-prompt-submit"),
        ("Stop", "stop"),
    ] {
        assert_eq!(
            set[event][0]["command"],
            format!("sh ./bin/scribe-hook {verb}"),
            "{event}"
        );
    }

    // Without a binary the wrapper answers `{}`; with one it runs the hook.
    let script = plugin.join("bin/scribe-hook");
    let wrapper = |path: &str| {
        let mut command = std::process::Command::new("/bin/sh");
        command
            .arg(&script)
            .arg("session-start")
            .env_clear()
            .env("PATH", path)
            .env("HOME", fixture.home())
            .env("SCRIBE_ROOT", fixture.root());
        command
    };
    let payload = agy.payload("SessionStart", "").to_string();
    let missing = fixture.check(
        &mut wrapper("/usr/bin:/bin"),
        Success.stdin(payload.as_bytes()),
    );
    assert_eq!(text(&missing.stdout).trim(), "{}");
    let bin = fixture.home().join(".cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(support::BIN, bin.join("scribe")).unwrap();
    agy.write();
    let ran = fixture.check(
        &mut wrapper("/usr/bin:/bin"),
        Capture.stdin(payload.as_bytes()),
    );
    assert_eq!(ran.status.code(), Some(0), "{}", text(&ran.stderr));
    assert_eq!(text(&ran.stdout).trim(), "{}");
}

#[test]
fn skill_handoff_quote_verifies_against_an_antigravity_only_transcript() {
    // The shipped handoff example, run with the provider its references name:
    // the quote is read from this Antigravity conversation and the write lands.
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.typed("please hand this session off to the next one");
    agy.write();
    let related = format!("session:{ID}");
    let body = concat!(
        "## State\n",
        "(none)\n",
        "## In flight\n",
        "(none)\n",
        "## Next\n",
        "(none)\n",
        "## Waiting on you\n",
        "(none)\n",
        "## Do not touch\n",
        "(none)\n",
        "## Pointers\n",
        "(none)",
    );
    let args = [
        "entry",
        "add",
        "--tag",
        "handoff",
        "--author",
        "antigravity-test",
        "--project",
        "scribe",
        "--related",
        related.as_str(),
        "--quote",
        "hand this session off",
        body,
    ];
    let out = fixture.check(&args, Text);
    assert!(out.contains("handoff-1"), "{out}");
}

#[test]
fn shipped_antigravity_examples_name_the_provider_for_transcript_checks() {
    // A quote, an instruction or a session reference is checked against the
    // transcripts of `--provider`, which defaults to Claude Code. Each example
    // the Antigravity mirror ships for those commands must name the provider.
    let references = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugin/antigravity/skills/scribe/references");
    let mut checked = 0;
    for file in std::fs::read_dir(&references).unwrap() {
        let path = file.unwrap().path();
        let markdown = std::fs::read_to_string(&path).unwrap();
        for command in shell_commands(&markdown) {
            let checks = ["--quote", "--instruction", "session:"];
            if !checks.iter().any(|needle| command.contains(needle)) {
                continue;
            }
            checked += 1;
            assert!(
                command.contains("--provider "),
                "{}: {command}",
                path.display()
            );
        }
    }
    assert!(
        checked >= 8,
        "only {checked} transcript-checked examples were found"
    );
}

#[test]
fn public_entry_points_name_the_shipped_antigravity_routes() {
    // The README, the Antigravity guide page and the design's entry table send an Antigravity
    // user to the package this checkout ships: the install commands name its
    // folder, the events the guide names run the hook verbs its hooks.json
    // calls, and the typed controls the guide lists are the ones answered above.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let doc = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    let readme = doc("README.md");
    let guide = doc("docs/guide/antigravity.md");
    let design = doc("docs/design/0-scribe/2_design.md");
    let makefile = doc("Makefile");

    let package = root.join("plugin/antigravity");
    for file in [
        "plugin.json",
        "hooks.json",
        "bin/scribe-hook",
        "skills/scribe/SKILL.md",
    ] {
        assert!(
            package.join(file).is_file(),
            "plugin/antigravity/{file} is not shipped"
        );
    }
    for route in [
        "agy plugin validate plugin/antigravity --strict",
        "agy plugin install ./plugin/antigravity",
    ] {
        assert!(guide.contains(route), "the guide lacks `{route}`");
    }
    assert!(
        makefile.contains("agy plugin install ./plugin/antigravity"),
        "make update-plugins does not install the Antigravity package"
    );

    let hooks: Value =
        serde_json::from_str(&std::fs::read_to_string(package.join("hooks.json")).unwrap())
            .unwrap();
    for (event, verb) in [
        ("SessionStart", "session-start"),
        ("PreInvocation", "user-prompt-submit"),
        ("Stop", "stop"),
    ] {
        let route = format!("`{event}` runs `hook {verb}`");
        assert!(guide.contains(&route), "the guide lacks `{route}`");
        assert_eq!(
            hooks["scribe"][event][0]["command"],
            format!("sh ./bin/scribe-hook {verb}"),
            "{event}"
        );
    }

    assert!(
        guide.contains("`/scribe on|off|status|group|catalog|continue`"),
        "the guide does not list the Antigravity typed controls"
    );
    assert!(
        guide.lines().any(|line| line == "## Antigravity package"),
        "the guide has no Antigravity package section for the links to name"
    );
    assert!(
        readme.contains("install the Claude Code, Codex or Antigravity package"),
        "the README quick start omits the Antigravity package"
    );
    assert!(
        design
            .lines()
            .any(|line| line.starts_with("| `scribe hook <event>` |")
                && line.contains("`plugin/antigravity/`")),
        "the design entry table omits the Antigravity hook package"
    );
}

/// The commands in the `sh` fences of one reference, with `\` continuations joined.
fn shell_commands(markdown: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut in_shell = false;
    let mut open: Option<String> = None;
    for line in markdown.lines() {
        if line.trim_start().starts_with("```") {
            in_shell = line.trim() == "```sh";
            open = None;
            continue;
        }
        if !in_shell {
            continue;
        }
        let text = line.trim();
        let command = match open.take() {
            Some(head) => format!("{head} {text}"),
            None if text.starts_with("scribe ") => text.to_owned(),
            None => continue,
        };
        if let Some(head) = command.strip_suffix('\\') {
            open = Some(head.trim_end().to_owned());
        } else {
            commands.push(command);
        }
    }
    commands
}
