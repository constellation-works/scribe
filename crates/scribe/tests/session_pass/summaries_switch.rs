// The summary switch of a provider (docs/design/worker/2_design.md §6, §9):
// only a yes turns summaries on, and once the switch is set Orbit's plugin
// is given no more work for that provider and its late answers are refused.

/// `scribe <args>`, with no terminal to ask on.
fn switched(setup: &Setup, args: &[&str]) -> Output {
    setup.run_any(args, b"")
}

/// Set Claude Code's switch through each command of `steps` (`on`, `off`).
fn set_summaries(setup: &Setup, steps: &[&str]) {
    for step in steps {
        let args: &[&str] = if *step == "on" {
            &["summaries", "on", "--yes"]
        } else {
            &["summaries", "off"]
        };
        let out = switched(setup, args);
        assert!(out.status.success(), "{step}: {}", text(&out.stderr));
    }
}

/// The audit line of each `summaries` command: command, target and error
/// code, which is empty for a success.
fn switch_audit(setup: &Setup) -> Vec<(String, String, String)> {
    let word = |line: &Value, key: &str| line[key].as_str().unwrap_or_default().to_owned();
    support::audit_lines(&setup.fx.root())
        .iter()
        .filter(|line| word(line, "command").starts_with("summaries"))
        .map(|line| {
            (
                word(line, "command"),
                word(line, "target"),
                word(line, "error_code"),
            )
        })
        .collect()
}

#[test]
fn only_a_yes_turns_summaries_on() {
    let setup = Setup::new();
    setup.scribe("/scribe on");

    // No terminal and no --yes: nothing is asked and nothing changes.
    let refused = switched(&setup, &["summaries", "on"]);
    assert_eq!(refused.status.code(), Some(2), "{}", text(&refused.stderr));
    assert!(
        text(&refused.stderr).contains("--yes"),
        "{}",
        text(&refused.stderr)
    );
    assert!(text(&refused.stdout).is_empty());
    // No other provider can be turned on yet, with a yes or without.
    for provider in ["codex", "antigravity"] {
        let refused = switched(
            &setup,
            &["--provider", provider, "summaries", "on", "--yes"],
        );
        assert_eq!(refused.status.code(), Some(2), "{provider}");
        let said = text(&refused.stderr);
        assert!(
            said.contains("not available") && said.contains(provider),
            "{said}"
        );
    }
    let ended = |command: &str, target: &str, code: &str| {
        (command.to_owned(), target.to_owned(), code.to_owned())
    };
    let refusals = [
        ended("summaries on", "codex", "usage_error"),
        ended("summaries on", "antigravity", "usage_error"),
    ];
    assert_eq!(switch_audit(&setup), refusals);
    // The switch was never set, so Orbit's plugin works as before.
    let prepared = plugin_pass(&setup, "prepare", json!({}));
    assert_eq!(prepared["needs_model"], true, "{prepared}");

    let on = switched(&setup, &["summaries", "on", "--yes"]);
    assert!(on.status.success(), "{}", text(&on.stderr));
    assert_eq!(text(&on.stdout), "claude-code\ton\n");
    assert!(
        text(&on.stderr).contains("`scribe work`"),
        "{}",
        text(&on.stderr)
    );
    let again = switched(&setup, &["summaries", "on", "--yes", "--json"]);
    let shown: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(
        shown,
        json!({"provider": "claude-code", "summaries": "on", "changed": false})
    );
    assert!(text(&again.stderr).contains("nothing changed"));

    let off = switched(&setup, &["summaries", "off"]);
    assert!(off.status.success(), "{}", text(&off.stderr));
    assert_eq!(text(&off.stdout), "claude-code\toff\n");
    let said = text(&off.stderr);
    assert!(
        said.contains("Orbit already holds") && said.contains("may still go out"),
        "{said}"
    );

    // One line for each change, none for the repeat.
    let mut expected = refusals.to_vec();
    expected.push(ended("summaries on", "claude-code", ""));
    expected.push(ended("summaries off", "claude-code", ""));
    assert_eq!(switch_audit(&setup), expected);
}

/// Once a provider's switch is set, on or off, the plugin's prepare answers
/// that there is nothing to do, in the form it always had, and a run of the
/// job prepares, sends and stores nothing. Another provider's switch does
/// not matter.
#[test]
fn the_plugin_is_given_no_work_once_the_switch_is_set() {
    for steps in [&["on"][..], &["off"], &["on", "off"], &["off", "on"]] {
        let setup = Setup::new();
        setup.scribe("/scribe on");
        set_summaries(&setup, steps);
        let control = setup.control_bytes();

        for selection in [json!({}), json!({"sessions": [ON]})] {
            let mut prepared = plugin_pass(&setup, "prepare", selection.clone());
            // A named chat is passed over; an automatic selection has none.
            if prepared["done"] == false {
                assert_eq!(prepared["needs_model"], false, "{steps:?}: {prepared}");
                let mut next = selection.clone();
                next["progress"] = json!([{"cursor": prepared["cursor"]}]);
                prepared = plugin_pass(&setup, "prepare", next);
            }
            assert_eq!(prepared["done"], true, "{steps:?}: {prepared}");
            assert_eq!(prepared["needs_model"], false, "{steps:?}");
            assert_eq!(prepared["settled"], json!([]), "{steps:?}");
            assert_eq!(prepared["basis"], Value::Null, "{steps:?}");
            assert_eq!(prepared["window_request"], Value::Null, "{steps:?}");
            assert_eq!(prepared["cursor"]["remaining"], 0, "{steps:?}");
        }
        let run = setup.run_pass(&["session", "pass", "--json"], &[]);
        assert!(run.status.success(), "{steps:?}: {}", text(&run.stderr));
        assert_eq!(setup.prompts().len(), 0, "{steps:?}: a request was made");
        assert!(
            setup.record(ON).is_none(),
            "{steps:?}: a summary was stored"
        );
        assert_eq!(
            setup.control_bytes(),
            control,
            "{steps:?}: the chat's switch changed"
        );
    }

    let setup = Setup::new();
    setup.scribe("/scribe on");
    let off = switched(&setup, &["--provider", "codex", "summaries", "off"]);
    assert!(off.status.success(), "{}", text(&off.stderr));
    let prepared = plugin_pass(&setup, "prepare", json!({}));
    assert_eq!(prepared["needs_model"], true, "{prepared}");
}

/// A request the plugin prepared before the switch was set may still be
/// answered. Its answer is refused, and so is its failure: nothing is
/// stored for the chat.
#[test]
fn a_late_answer_from_the_plugin_is_refused_once_the_switch_is_set() {
    for steps in [&["on"][..], &["off"]] {
        let setup = Setup::new();
        setup.scribe("/scribe on");
        let prepared = plugin_pass(&setup, "prepare", json!({}));
        assert_eq!(prepared["needs_model"], true, "{prepared}");
        let answer = setup
            .fixed_response(&prepared["window_request"], false)
            .unwrap();
        set_summaries(&setup, steps);
        let control = setup.control_bytes();

        let applied = plugin_pass(
            &setup,
            "apply",
            json!({"basis": prepared["basis"], "cursor": prepared["cursor"], "answer": answer}),
        );
        assert_eq!(applied["status"], "failed", "{steps:?}: {applied}");
        assert_eq!(applied["error_code"], "summaries_changed", "{steps:?}");
        assert_eq!(applied["pass"], Value::Null, "{steps:?}");
        let failed = plugin_pass(&setup, "fail", json!({"basis": prepared["basis"]}));
        assert_eq!(failed["pass"], Value::Null, "{steps:?}: {failed}");
        let moved = plugin_pass(
            &setup,
            "apply",
            json!({"basis": prepared["basis"], "cursor": prepared["cursor"]}),
        );
        assert_eq!(moved["status"], "failed", "{steps:?}: {moved}");

        assert!(
            setup.record(ON).is_none(),
            "{steps:?}: a summary was stored"
        );
        assert_eq!(
            setup.control_bytes(),
            control,
            "{steps:?}: a failure was recorded"
        );
    }
}
