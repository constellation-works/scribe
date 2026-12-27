// A due chat with nothing to read waits, and does not keep its place in
// front of the chats that can be read (docs/design/0-scribe/2_design.md
// §5.3). The wait is a time on the chat's switch that only an automatic
// selection writes and keeps to; no failure is counted.

/// `count` chats that are on and due and have no transcript any more, each
/// switched on before whatever the caller switches on next. Returns their
/// ids, oldest first.
fn gone_chats(setup: &Setup, count: usize) -> Vec<String> {
    (1..=count)
        .map(|chat| {
            let id = format!("00000000-0000-4000-8000-{chat:012}");
            setup.write(&id, &[line("user", "g-1", "Nothing that stays.")]);
            let reason = setup.scribe_in(&id, "/scribe on");
            assert!(reason.contains("on"), "{reason}");
            std::fs::remove_file(setup.transcript(&id)).unwrap();
            id
        })
        .collect()
}

/// One run of Orbit's plugin over whatever is due, with the fixture's answer.
fn plugin_run(setup: &Setup) -> Value {
    let config = pass::claude_config(&setup.fx);
    pass::run(
        |step, input| pass::plugin_step(&setup.fx, &[], step, input, &config),
        json!({}),
        |request, header| setup.fixed_response(request, header),
    )
    .unwrap()
}

/// Write the `ON` chat's transcript again as `said`, the user's own and
/// private, as the provider keeps it: a pass refuses one that others can
/// write.
fn put_back(setup: &Setup, said: &[u8]) {
    std::fs::write(setup.transcript(ON), said).unwrap();
    make_private(&setup.transcript(ON));
}

/// A time a switch holds.
fn switch_time(at: &Value) -> time::OffsetDateTime {
    let format = time::format_description::well_known::Rfc3339;
    time::OffsetDateTime::parse(at.as_str().unwrap(), &format).unwrap()
}

/// The session and result of each pass a run reports, by session.
fn results(run: &Value) -> Vec<(String, String)> {
    run["passes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pass| {
            (
                pass["session"].as_str().unwrap().to_owned(),
                pass["result"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// A run of the plugin takes five chats, oldest first. Five without a
/// transcript used to keep those places in every run, so the chat behind
/// them was never summarised. Now they wait, and the next run takes it.
#[test]
fn the_plugin_reaches_the_chat_behind_five_without_a_transcript() {
    let setup = Setup::new();
    let gone = gone_chats(&setup, 5);
    setup.scribe("/scribe on");

    let first = plugin_run(&setup);

    let waiting: Vec<_> = gone
        .iter()
        .map(|id| (id.clone(), String::from("waiting")))
        .collect();
    assert_eq!(results(&first), waiting, "{first}");
    assert_eq!(first["remaining"], 6, "{first}");
    assert!(setup.record(ON).is_none());
    // The five have not failed: a pass by hand finds the chat behind them
    // ready and names no backoff.
    let by_hand = setup.run_any(&["session", "pass", "--json"], b"");
    let notice = text(&by_hand.stderr);
    assert!(notice.contains("session windows are ready"), "{notice}");
    assert!(!notice.contains("backoff"), "{notice}");
    for id in &gone {
        let switch = setup.switch_of(id);
        assert_eq!(
            (&switch["due"], &switch["consecutive_failures"]),
            (&json!(true), &json!(0)),
            "{switch}"
        );
        assert!(switch["retry_after"].is_string(), "{switch}");
    }

    let second = plugin_run(&setup);

    assert_eq!(
        results(&second),
        [(ON.to_owned(), String::from("written"))],
        "{second}"
    );
    assert_eq!(second["remaining"], 5, "{second}");
    assert!(setup.record(ON).is_some());
}

/// A due chat with no transcript counts in `remaining` on the very first
/// `scribe session pass` run that makes it wait, not only on later runs.
#[test]
fn a_cli_pass_counts_newly_waiting_unread_chats_as_remaining() {
    let setup = Setup::new();
    let [gone] = gone_chats(&setup, 1).try_into().unwrap();

    let out = setup.run_any(&["session", "pass", "--json"], b"");

    assert!(out.status.success(), "{}", text(&out.stderr));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        (
            &report["passes"][0]["session"],
            &report["passes"][0]["result"]
        ),
        (&json!(gone), &json!("waiting")),
        "{report}"
    );
    assert_eq!(report["remaining"], 1, "{report}");
    assert!(setup.switch_of(&gone)["retry_after"].is_string());
}

/// `/scribe on` marks a chat due at once, so a pass can meet it before its
/// first message, with no transcript yet or an empty one. It then waits
/// five minutes, not longer: within them no automatic pass takes it and
/// nothing calls it failing, and the next pass after them summarises it.
#[test]
fn a_chat_met_before_its_first_message_is_summarised_five_minutes_later() {
    for transcript in ["none", "empty"] {
        let setup = Setup::new();
        let said = std::fs::read(setup.transcript(ON)).unwrap();
        if transcript == "none" {
            std::fs::remove_file(setup.transcript(ON)).unwrap();
        } else {
            setup.write(ON, &[]);
        }
        setup.scribe("/scribe on");

        let met = plugin_pass(&setup, "prepare", json!({}));

        assert_eq!(
            (
                &met["needs_model"],
                &met["settled"][0]["result"],
                &met["cursor"]["remaining"]
            ),
            (&json!(false), &json!("waiting"), &json!(1)),
            "{transcript}: {met}"
        );
        let switch = setup.control();
        assert_eq!(
            (&switch["due"], &switch["consecutive_failures"]),
            (&json!(true), &json!(0)),
            "{transcript}: {switch}"
        );
        // The pass's clock counts whole seconds, so the wait may read a
        // second short of five minutes.
        let wait = switch_time(&switch["retry_after"]) - switch_time(&switch["since"]);
        assert!(
            (299..=305).contains(&wait.whole_seconds()),
            "{transcript}: {switch}"
        );

        // The first message comes.
        put_back(&setup, &said);
        let held = plugin_pass(&setup, "prepare", json!({}));
        assert_eq!(
            (&held["done"], &held["cursor"]["remaining"]),
            (&json!(true), &json!(1)),
            "{transcript}: {held}"
        );
        let by_hand = setup.run_any(&["session", "pass", "--json"], b"");
        let report: Value = serde_json::from_slice(&by_hand.stdout).unwrap();
        assert_eq!(
            (&report["passes"], &report["remaining"]),
            (&json!([]), &json!(1)),
            "{transcript}: {report}"
        );
        let notice = text(&by_hand.stderr);
        assert!(
            notice.contains("1 due session pass(es) waiting for a transcript with a message"),
            "{transcript}: {notice}"
        );
        let shown = status(&setup);
        assert_eq!(
            (&shown["problem"], &shown["failing"]),
            (&Value::Null, &json!([])),
            "{transcript}: {shown}"
        );

        // Five minutes later.
        setup.expire_retry();
        let run = plugin_run(&setup);
        assert_eq!(
            results(&run),
            [(ON.to_owned(), String::from("written"))],
            "{transcript}: {run}"
        );
        let switch = setup.control();
        assert_eq!(
            (&switch["due"], &switch["retry_after"]),
            (&json!(false), &Value::Null),
            "{transcript}: {switch}"
        );
    }
}

/// A chat that ended is final only once it was read. With its transcript
/// out of reach at the end, it stays on and due and waits as any unread
/// chat does, and no pass settles it as final; once the transcript can be
/// read, the next pass after the wait writes its record and that record is
/// final. That a worker and `scribe status` count it among the waiting is
/// in `chats_without_a_transcript_do_not_block_the_one_behind_them`.
#[test]
fn an_ended_chat_that_could_not_be_read_waits_and_is_final_once_read() {
    let setup = Setup::new();
    let said = std::fs::read(setup.transcript(ON)).unwrap();
    setup.scribe("/scribe on");
    std::fs::remove_file(setup.transcript(ON)).unwrap();
    setup.hook("session-end", &setup.payload("SessionEnd"));
    assert_eq!(setup.control()["final"], true);

    let met = plugin_pass(&setup, "prepare", json!({}));

    assert_eq!(
        (&met["needs_model"], &met["settled"][0]["result"]),
        (&json!(false), &json!("waiting")),
        "{met}"
    );
    let switch = setup.control();
    assert_eq!(
        (
            &switch["on"],
            &switch["due"],
            &switch["final"],
            &switch["consecutive_failures"]
        ),
        (&json!(true), &json!(true), &json!(true), &json!(0)),
        "{switch}"
    );
    assert!(switch["retry_after"].is_string(), "{switch}");
    assert!(setup.record(ON).is_none());
    assert_eq!(status(&setup)["failing"], json!([]));
    // Named by hand it is read at once, finds nothing and stays as it is.
    let named = setup.pass_session(ON);
    let report: Value = serde_json::from_slice(&named.stdout).unwrap();
    assert_eq!(report["passes"][0]["result"], "waiting", "{report}");
    assert_eq!(setup.control()["final"], true);

    // The transcript can be read again.
    put_back(&setup, &said);
    setup.expire_retry();
    let run = plugin_run(&setup);

    assert_eq!(
        results(&run),
        [(ON.to_owned(), String::from("written"))],
        "{run}"
    );
    assert_eq!(setup.record(ON).unwrap()["status"], "final");
    let switch = setup.control();
    assert_eq!(
        (&switch["due"], &switch["final"], &switch["retry_after"]),
        (&json!(false), &json!(false), &Value::Null),
        "{switch}"
    );
}

/// The wait is as long again as the chat has been switched on: at least
/// five minutes, at most a day, and a day where the switch has no time. A
/// chat that failed before keeps its count of failures.
#[test]
fn a_wait_is_as_long_as_the_chat_has_been_on_between_five_minutes_and_a_day() {
    let setup = Setup::new();
    let gone = gone_chats(&setup, 4);
    let root = setup.fx.root();
    let now = time::OffsetDateTime::now_utc();
    let ago = |hours: i64| {
        let at = now - time::Duration::hours(hours);
        let format = time::format_description::well_known::Rfc3339;
        format!("'{}'", at.format(&format).unwrap())
    };
    support::set_switch(&root, &gone[0], "since", &ago(2));
    support::set_switch(&root, &gone[1], "since", &ago(72));
    support::set_switch(&root, &gone[2], "since", "NULL");
    support::set_switch(&root, &gone[3], "consecutive_failures", "2");
    support::set_switch(&root, &gone[3], "retry_after", "'2026-01-01T00:00:00Z'");

    let run = plugin_run(&setup);

    assert_eq!(results(&run).len(), 4, "{run}");
    for (id, minutes, failures) in [
        (&gone[0], 120, 0),
        (&gone[1], 1440, 0),
        (&gone[2], 1440, 0),
        (&gone[3], 5, 2),
    ] {
        let switch = setup.switch_of(id);
        // Within a minute: the pass ran a moment after `now`.
        let wait = (switch_time(&switch["retry_after"]) - now).whole_minutes();
        assert!(
            (minutes - 1..=minutes + 1).contains(&wait),
            "{minutes}: {switch}"
        );
        assert_eq!(switch["consecutive_failures"], failures, "{switch}");
        assert_eq!(switch["due"], true, "{switch}");
    }
}

/// Only an automatic selection makes a chat wait and keeps to a wait. A
/// chat named by hand gets none, and is read at once in spite of one.
#[test]
fn a_chat_named_by_hand_gets_no_wait_and_ignores_one() {
    let setup = Setup::new();
    let said = std::fs::read(setup.transcript(ON)).unwrap();
    std::fs::remove_file(setup.transcript(ON)).unwrap();
    setup.scribe("/scribe on");

    let named = setup.pass_session(ON);

    let report: Value = serde_json::from_slice(&named.stdout).unwrap();
    assert_eq!(report["passes"][0]["result"], "waiting", "{report}");
    assert_eq!(setup.control()["retry_after"], Value::Null);

    plugin_pass(&setup, "prepare", json!({}));
    assert!(setup.control()["retry_after"].is_string());
    put_back(&setup, &said);
    let named = setup.pass_session(ON);
    let report: Value = serde_json::from_slice(&named.stdout).unwrap();
    assert_eq!(report["passes"][0]["result"], "written", "{report}");
    assert_eq!(setup.control()["retry_after"], Value::Null);
}

/// A recorded chat whose transcript went missing waits like any other, and
/// nothing reads its wait as a failure: `session show` keeps `retry_after`
/// for a failing chat, and status names none.
#[test]
fn a_recorded_chat_that_waits_is_not_shown_as_failing() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    std::fs::remove_file(setup.transcript(ON)).unwrap();
    support::set_switch(&setup.fx.root(), ON, "due", "1");

    let met = plugin_pass(&setup, "prepare", json!({}));

    assert_eq!(met["settled"][0]["result"], "waiting", "{met}");
    assert!(setup.control()["retry_after"].is_string());
    let shown: Value = setup
        .fx
        .check(Cli(&["session", "show", ON, "--json"]), Json);
    assert_eq!(
        (
            &shown["due"],
            &shown["failures"],
            &shown["retry_after"],
            &shown["last_error"]
        ),
        (&json!(true), &json!(0), &Value::Null, &Value::Null),
        "{shown}"
    );
    let health = status(&setup);
    assert_eq!(
        (&health["problem"], &health["failing"]),
        (&Value::Null, &json!([])),
        "{health}"
    );
}

/// In a store where one provider's summary switch is `on` or `off` and
/// another's is `never_set`, `scribe session pass` leaves out both the
/// other provider's sessions and forgotten sessions when counting unread
/// waits and formatting retry backoff notices.
#[test]
fn mixed_provider_switches_and_forgotten_sessions_keep_notices_scoped() {
    let claude_fail = "00000000-0000-4000-8000-000000000101";
    let codex_fail = "00000000-0000-4000-8000-000000000102";
    let codex_unread = "00000000-0000-4000-8000-000000000103";
    let forgotten_unread = "00000000-0000-4000-8000-000000000104";
    let forgotten_fail = "00000000-0000-4000-8000-000000000105";
    let retry_at = "2099-01-01T00:00:00Z";
    let copy_session = |root: &std::path::Path, id: &str, assignments: &str| {
        support::sql(
            root,
            &format!(
                "CREATE TEMP TABLE copy AS SELECT * FROM sessions WHERE provider_session = '{ON}';
                 UPDATE copy SET id = (SELECT max(id) + 1 FROM sessions),
                     provider_session = '{id}', {assignments};
                 INSERT INTO sessions SELECT * FROM copy; DROP TABLE copy;"
            ),
        );
    };
    let record_failure = |root: &std::path::Path, id: &str, code: &str| {
        support::sql(
            root,
            &format!(
                "INSERT INTO pass_failures (session, code, at)
                 VALUES ('{id}', '{code}', '2026-12-20T00:00:00Z');"
            ),
        );
    };

    for steps in [&["on"][..], &["off"][..]] {
        let setup = Setup::new();
        setup.scribe("/scribe on");
        let root = setup.fx.root();
        // Claude Code: one waiting unread session (`ON`) and one failing session.
        support::set_switch(&root, ON, "consecutive_failures", "0");
        support::set_switch(&root, ON, "retry_after", &format!("'{retry_at}'"));
        copy_session(
            &root,
            claude_fail,
            &format!("sw_consecutive_failures = 2, sw_retry_after = '{retry_at}'"),
        );
        record_failure(&root, claude_fail, "claude_backoff");
        // Codex (`never_set`): one active failing session, plus two forgotten sessions.
        copy_session(
            &root,
            codex_fail,
            &format!(
                "provider = 'codex', sw_provider = 'codex', sw_consecutive_failures = 1,
                 sw_retry_after = '{retry_at}'"
            ),
        );
        record_failure(&root, codex_fail, "model_failed");
        copy_session(
            &root,
            forgotten_unread,
            &format!(
                "provider = 'codex', sw_provider = 'codex', sw_consecutive_failures = 0,
                 sw_retry_after = '{retry_at}', forgotten = '2026-12-01T00:00:00Z'"
            ),
        );
        copy_session(
            &root,
            forgotten_fail,
            &format!(
                "provider = 'codex', sw_provider = 'codex', sw_consecutive_failures = 3,
                 sw_retry_after = '{retry_at}', forgotten = '2026-12-01T00:00:00Z'"
            ),
        );
        record_failure(&root, forgotten_fail, "forgotten_backoff");
        set_summaries(&setup, steps);

        // Only the active Codex failing session is in scope.
        let out = setup.run_any(&["session", "pass", "--json"], b"");
        assert!(out.status.success(), "{steps:?}: {}", text(&out.stderr));
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            (&report["passes"], &report["remaining"]),
            (&json!([]), &json!(1)),
            "{steps:?}: {report}"
        );
        let notice = text(&out.stderr);
        assert!(
            notice.contains(&format!(
                "1 due session pass(es) waiting for retry backoff: \
                 {codex_fail} model_failed after 1 failure(s), retry at {retry_at}"
            )),
            "{steps:?}: {notice}"
        );
        assert!(
            !notice.contains("transcript with a message"),
            "{steps:?}: {notice}"
        );
        assert!(!notice.contains(claude_fail), "{steps:?}: {notice}");
        assert!(!notice.contains("claude_backoff"), "{steps:?}: {notice}");
        assert!(!notice.contains(forgotten_unread), "{steps:?}: {notice}");
        assert!(!notice.contains(forgotten_fail), "{steps:?}: {notice}");
        assert!(!notice.contains("forgotten_backoff"), "{steps:?}: {notice}");

        // Add one active Codex unread session: unread must be 1, not 3.
        copy_session(
            &root,
            codex_unread,
            &format!(
                "provider = 'codex', sw_provider = 'codex', sw_consecutive_failures = 0,
                 sw_retry_after = '{retry_at}'"
            ),
        );
        let out = setup.run_any(&["session", "pass", "--json"], b"");
        assert!(out.status.success(), "{steps:?}: {}", text(&out.stderr));
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            (&report["passes"], &report["remaining"]),
            (&json!([]), &json!(2)),
            "{steps:?}: {report}"
        );
        let notice = text(&out.stderr);
        assert!(
            notice.contains(&format!(
                "2 due session pass(es) waiting, 1 of them for a transcript with a message; \
                 retry backoff: {codex_fail} model_failed after 1 failure(s), retry at {retry_at}"
            )),
            "{steps:?}: {notice}"
        );
        assert!(!notice.contains(claude_fail), "{steps:?}: {notice}");
        assert!(!notice.contains("claude_backoff"), "{steps:?}: {notice}");
        assert!(!notice.contains(forgotten_unread), "{steps:?}: {notice}");
        assert!(!notice.contains(forgotten_fail), "{steps:?}: {notice}");
        assert!(!notice.contains("forgotten_backoff"), "{steps:?}: {notice}");
    }
}
