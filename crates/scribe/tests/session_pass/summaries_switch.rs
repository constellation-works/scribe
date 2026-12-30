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
            &["summary", "on", "--yes"]
        } else {
            &["summary", "off"]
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
    let refused = switched(&setup, &["summary", "on"]);
    assert_eq!(refused.status.code(), Some(2), "{}", text(&refused.stderr));
    assert!(
        text(&refused.stderr).contains("--yes"),
        "{}",
        text(&refused.stderr)
    );
    assert!(text(&refused.stdout).is_empty());
    // No other provider can be turned on yet, with a yes or without, and
    // that is said before anything is asked: the answer names the provider
    // and not the missing terminal.
    for provider in ["codex", "antigravity"] {
        for yes in [&["--yes"][..], &[]] {
            let args = [&["--provider", provider, "summary", "on"], yes].concat();
            let refused = switched(&setup, &args);
            assert_eq!(refused.status.code(), Some(2), "{provider}");
            let said = text(&refused.stderr);
            assert!(
                said.contains("not available") && said.contains(provider),
                "{said}"
            );
            assert!(!said.contains("terminal"), "{said}");
        }
    }
    let ended = |command: &str, target: &str, code: &str| {
        (command.to_owned(), target.to_owned(), code.to_owned())
    };
    let refusals = [
        ended("summaries on", "codex", "usage_error"),
        ended("summaries on", "codex", "usage_error"),
        ended("summaries on", "antigravity", "usage_error"),
        ended("summaries on", "antigravity", "usage_error"),
    ];
    assert_eq!(switch_audit(&setup), refusals);
    // The switch was never set, so Orbit's plugin works as before.
    let prepared = plugin_pass(&setup, "prepare", json!({}));
    assert_eq!(prepared["needs_model"], true, "{prepared}");

    let on = switched(&setup, &["summary", "on", "--yes"]);
    assert!(on.status.success(), "{}", text(&on.stderr));
    assert_eq!(text(&on.stdout), "claude-code\ton\n");
    assert!(
        text(&on.stderr).contains("`scribe summary run`"),
        "{}",
        text(&on.stderr)
    );
    let again = switched(&setup, &["summary", "on", "--yes", "--json"]);
    let shown: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(shown, support::switched_on(&setup.fx, false, false));
    assert!(text(&again.stderr).contains("nothing changed"));

    let off = switched(&setup, &["summary", "off"]);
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
            for package in ["", "orbit-codex"] {
                let schema = schema::shipped(package, "schemas/session-pass-prepare.output.json");
                assert_eq!(schema::violations(&schema, &prepared), Vec::<String>::new());
            }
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

        // Orbit's catalog job, still installed, gets no window either.
        let job = setup.run_catalog(&["session", "catalog", NEVER, "--author", "opus"]);
        assert!(job.status.success(), "{steps:?}: {}", text(&job.stderr));
        assert_eq!(setup.prompts().len(), 0, "{steps:?}: a request was made");
        assert!(
            setup.record(NEVER).is_none(),
            "{steps:?}: a summary was stored"
        );
    }

    let setup = Setup::new();
    setup.scribe("/scribe on");
    let off = switched(&setup, &["--provider", "codex", "summary", "off"]);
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

/// Orbit's weekly profile job, still installed after a switch was set, is
/// given nothing to send, in a reply its released steps take as nothing to
/// do. An answer it already holds is refused, and the profile stays as it
/// was. A switch that was never set leaves the job its work.
#[test]
fn the_plugins_profile_job_gets_nothing_once_a_switch_is_set() {
    let setup = memory_setup();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let config = pass::claude_config(&setup.fx);
    let job = |tool: &str, input: Value| pass::plugin_tool(&setup.fx, &[], tool, input, &config);
    let held = job("memory-refresh-prepare", json!({})).unwrap();
    assert_eq!(held["nothing_new"], false, "never set: {held}");
    let before = memory_text(&setup);

    // Off is set too: it would not mean off if the job went on sending.
    set_summaries(&setup, &["on", "off"]);

    let prepared = job("memory-refresh-prepare", json!({})).unwrap();
    assert_eq!(prepared["nothing_new"], true, "{prepared}");
    assert_eq!(prepared["inputs"], Value::Null, "{prepared}");
    for package in ["", "orbit-codex"] {
        let schema = schema::shipped(package, "schemas/memory-refresh-prepare.output.json");
        assert_eq!(schema::violations(&schema, &prepared), Vec::<String>::new());
    }
    // The answer to what the job read before the switch was set.
    let answer_to = |held: &Value| {
        json!({
            "basis": held["basis"], "cursor_to": held["cursor_to"],
            "session_ids": held["session_ids"], "backlog": held["backlog"],
            "passed_stems": held["passed_stems"],
            "answer": profile_answer("scribe, a memory store."), "allow_retry": true,
        })
    };
    let refused = job("memory-refresh-apply", answer_to(&held)).unwrap_err();
    let reply: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(reply["error"]["code"], "summaries_changed", "{reply}");
    assert_eq!(memory_text(&setup), before);
    assert!(!before.contains("a memory store"), "{before}");

    // Without the switch the same answer is stored.
    let twin = memory_setup();
    twin.scribe("/scribe on");
    pass_on(&twin);
    let twin_config = pass::claude_config(&twin.fx);
    let twin_job =
        |tool: &str, input: Value| pass::plugin_tool(&twin.fx, &[], tool, input, &twin_config);
    let twin_held = twin_job("memory-refresh-prepare", json!({})).unwrap();
    let stored = twin_job("memory-refresh-apply", answer_to(&twin_held)).unwrap();
    assert_eq!(stored["status"], "written", "{stored}");
    assert!(memory_text(&twin).contains("a memory store"));
}

/// Every row of every table but the summary family's, as text, by table.
fn rows_outside_the_summary_family(
    setup: &Setup,
) -> std::collections::BTreeMap<String, Vec<String>> {
    let conn = rusqlite::Connection::open_with_flags(
        setup.fx.root().join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'summary_%'",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut all = std::collections::BTreeMap::new();
    for table in tables {
        let mut statement = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns = statement.column_count();
        let mut rows: Vec<String> = statement
            .query_map([], |row| {
                Ok((0..columns)
                    .map(|at| format!("{:?}", row.get_unwrap::<_, rusqlite::types::Value>(at)))
                    .collect::<Vec<_>>()
                    .join("|"))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.sort();
        all.insert(table, rows);
    }
    all
}

/// The store's schema version and the summary family's tables.
fn version_and_summary_tables(setup: &Setup) -> (i64, Vec<String>) {
    let conn = rusqlite::Connection::open_with_flags(
        setup.fx.root().join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let version = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    let tables = conn
        .prepare("SELECT name FROM sqlite_master WHERE name LIKE 'summary_%' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    (version, tables)
}

/// A store written before the switch existed, version 33, with a recorded
/// chat and its summary in it. It reads as never set and no read upgrades
/// it. The first change of the switch upgrades it to the current version,
/// adds the summary family's tables and changes no row that was there.
#[test]
fn a_store_from_before_the_switch_keeps_its_rows_through_the_upgrade() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    let config = pass::claude_config(&setup.fx);
    let passed = pass::run(
        |step, input| pass::plugin_step(&setup.fx, &[], step, input, &config),
        json!({}),
        |_, _| Ok(work_answer()),
    )
    .unwrap();
    assert_eq!(passed["passes"][0]["result"], "written", "{passed}");
    support::sql(
        &setup.fx.root(),
        "DROP TABLE summary_switches; DROP TABLE summary_calls; DROP TABLE summary_refusals;
         DROP TABLE summary_setups; DROP TABLE summary_setup_paths; DROP TABLE summary_ends;
         DROP TABLE summary_looks; DROP TABLE summary_profile;
         DROP TABLE summary_questions;
         PRAGMA user_version = 33;",
    );
    let before = rows_outside_the_summary_family(&setup);
    assert!(
        ["sessions", "messages", "segments"]
            .iter()
            .all(|table| before.get(*table).is_some_and(|rows| !rows.is_empty())),
        "{:?}",
        before.keys().collect::<Vec<_>>()
    );

    // Reads: never set, and the store stays as it was.
    let worker = switched(&setup, &["summary", "run", "--json"]);
    let report: Value = serde_json::from_slice(&worker.stdout).unwrap();
    assert_eq!(report["status"], "never_set", "{report}");
    let asked = switched(&setup, &["summary", "on"]);
    assert_eq!(asked.status.code(), Some(2), "{}", text(&asked.stderr));
    let prepared = plugin_pass(&setup, "prepare", json!({}));
    assert_eq!(prepared["done"], true, "{prepared}");
    assert_eq!(version_and_summary_tables(&setup), (33, Vec::new()));

    set_summaries(&setup, &["off"]);

    assert_eq!(
        version_and_summary_tables(&setup),
        (
            42,
            vec![
                String::from("summary_calls"),
                String::from("summary_ends"),
                String::from("summary_looks"),
                String::from("summary_profile"),
                String::from("summary_questions"),
                String::from("summary_refusals"),
                String::from("summary_setup_paths"),
                String::from("summary_setups"),
                String::from("summary_switches")
            ]
        )
    );
    assert_eq!(rows_outside_the_summary_family(&setup), before);
    let shown = switched(&setup, &["summary", "on", "--yes", "--json"]);
    let shown: Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(shown, support::switched_on(&setup.fx, true, false));
    assert_eq!(said(&setup)["title"], "Defining crew levels");
}

/// A store written before a refused sign-in was kept, version 34, with a
/// switch that is on and a counted call. It reads as not paused and no read
/// upgrades it. The next write upgrades it to the current version, adds the
/// tables that came after and keeps the switch, its counter and the day's
/// count.
#[test]
fn a_store_from_before_the_pause_keeps_its_switch_through_the_upgrade() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    set_summaries(&setup, &["on", "off", "on"]);
    support::sql(
        &setup.fx.root(),
        "INSERT INTO summary_calls (day, calls) VALUES ('2026-12-01', 7);
         DROP TABLE summary_refusals; DROP TABLE summary_setups;
         DROP TABLE summary_setup_paths; DROP TABLE summary_ends;
         DROP TABLE summary_looks; DROP TABLE summary_profile;
         DROP TABLE summary_questions;
         PRAGMA user_version = 34;",
    );
    let family = |setup: &Setup| -> Vec<String> {
        let conn = rusqlite::Connection::open_with_flags(
            setup.fx.root().join("scribe.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let rows = |query: &str| -> Vec<String> {
            conn.prepare(query)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        let mut all =
            rows("SELECT provider || '|' || state || '|' || changes FROM summary_switches");
        all.extend(rows("SELECT day || '|' || calls FROM summary_calls"));
        all
    };
    let before = (rows_outside_the_summary_family(&setup), family(&setup));
    assert_eq!(before.1, ["claude-code|on|3", "2026-12-01|7"]);
    let two = vec![
        String::from("summary_calls"),
        String::from("summary_switches"),
    ];

    // Reads: not paused, and the store stays as it was. What it has no
    // record of is what its job was written from.
    assert_eq!(status(&setup)["problem"], "timer_missing");
    assert!(!brief(&setup).contains("signin_expired"));
    assert_eq!(version_and_summary_tables(&setup), (34, two));

    set_summaries(&setup, &["off"]);

    let (version, tables) = version_and_summary_tables(&setup);
    assert_eq!(version, 42);
    assert!(
        tables.contains(&String::from("summary_refusals")),
        "{tables:?}"
    );
    assert_eq!(rows_outside_the_summary_family(&setup), before.0);
    assert_eq!(family(&setup), ["claude-code|off|4", "2026-12-01|7"]);
}

/// Once a provider's switch is set, Orbit's plugin answers that there is
/// nothing to do for it, so no hand-off sends the user to one of its jobs
/// (docs/design/worker/2_design.md §9). With summaries on the texts name
/// Scribe's own worker, and with them off the command that turns them on.
/// While the switch was never set every text is as it was.
#[test]
fn a_hand_off_names_whoever_writes_the_windows() {
    for (steps, names, other) in [
        (
            &[][..],
            "orbit run job scribe-",
            ["scribe summary run", "scribe summary on"],
        ),
        (
            &["on"][..],
            "scribe summary run",
            ["orbit run", "scribe summary on"],
        ),
        (
            &["on", "off"][..],
            "scribe summary on",
            ["orbit run", "scribe summary run"],
        ),
    ] {
        let setup = memory_setup();
        setup.scribe("/scribe on");
        pass_on(&setup);
        set_summaries(&setup, steps);
        let said = |what: &str, out: &str, whole: bool| {
            assert!(out.contains(names), "{steps:?} {what}: {out}");
            for other in other {
                assert!(!out.contains(other), "{steps:?} {what}: {out}");
            }
            assert_eq!(
                out.contains("orbit run job scribe-memory-refresh"),
                whole && steps.is_empty(),
                "{steps:?} {what}: {out}"
            );
        };

        // The profile: new material needs a model, and by hand it still works.
        let refresh = setup.run_any(&["memory", "refresh", "--json"], b"");
        assert_eq!(refresh.status.code(), Some(2));
        let refresh = text(&refresh.stderr);
        assert!(
            refresh.contains("memory refresh needs a model run"),
            "{refresh}"
        );
        assert!(
            refresh.contains("scribe memory prepare --json"),
            "{refresh}"
        );
        if steps.is_empty() {
            said("memory refresh", &refresh, true);
        } else {
            assert!(!refresh.contains("orbit run"), "{steps:?}: {refresh}");
        }

        // A chat with new words, due again. Named by hand its windows are
        // found ready in every position. Without a name a pass by hand
        // leaves out a provider whose switch is set, and says who passes
        // its sessions instead of only that none is due.
        setup.append(ON, &[line("user", "u-more", "And then the caterer.")]);
        support::set_switch(&setup.fx.root(), ON, "due", "1");
        let named = setup.run_any(&["session", "pass", "--session", ON, "--json"], b"");
        let named = text(&named.stderr);
        assert!(named.contains("session windows are ready"), "{named}");
        said("session pass by name", &named, false);
        let pass = setup.run_any(&["session", "pass", "--json"], b"");
        let pass = text(&pass.stderr);
        assert_eq!(
            pass.contains("session windows are ready"),
            steps.is_empty(),
            "{steps:?}: {pass}"
        );
        said("session pass", &pass, false);

        // A past chat, cataloged by hand and then named again in a chat.
        let catalog = setup.run_any(&["session", "catalog", NEVER, "--author", "opus"], b"");
        let catalog = text(&catalog.stderr);
        assert!(catalog.contains("the catalog switch is on"), "{catalog}");
        said("session catalog", &catalog, false);
        let reply = setup.scribe(&format!("/scribe catalog {NEVER}"));
        assert!(reply.contains("already being cataloged"), "{reply}");
        said("/scribe catalog", &reply, false);

        // A chat that has a record already is refused, with its own step.
        let recorded = setup.run_any(&["session", "catalog", ON, "--author", "opus"], b"");
        let recorded = text(&recorded.stderr);
        assert!(recorded.contains("already has a record"), "{recorded}");
        said("a recorded chat", &recorded, false);
    }
}

/// Whoever turns summaries on is told, at that moment, what holds for
/// summaries written earlier: the worker sends a chat's earlier summary on
/// with it. Only where the store holds a summary of one of this provider's
/// chats; the store does not say who wrote one.
#[test]
fn summaries_on_says_that_earlier_summaries_are_sent_on_with_their_chat() {
    let said = "Summaries that Orbit's plugin wrote earlier are sent on with their chat. If the \
                plugin was ever set to another provider's crew for these chats, they may hold \
                words of other providers' chats.";
    let setup = Setup::new();
    setup.scribe("/scribe on");
    let none = switched(&setup, &["summary", "on", "--yes"]);
    assert!(none.status.success(), "{}", text(&none.stderr));
    assert!(!text(&none.stderr).contains("Orbit's plugin"));
    set_summaries(&setup, &["off"]);

    // The same store once a chat of this provider has a summary. A record
    // of another provider's chat alone does not count.
    let setup = Setup::new();
    setup.scribe("/scribe on");
    setup.answer(&answer());
    setup.pass_session(ON);
    support::sql(&setup.fx.root(), "UPDATE sessions SET provider = 'codex'");
    let other = switched(&setup, &["summary", "on", "--yes"]);
    assert!(!text(&other.stderr).contains("Orbit's plugin"));
    set_summaries(&setup, &["off"]);
    support::sql(
        &setup.fx.root(),
        "UPDATE sessions SET provider = 'claude-code'",
    );

    let on = switched(&setup, &["summary", "on", "--yes"]);

    assert!(on.status.success(), "{}", text(&on.stderr));
    assert!(text(&on.stderr).contains(said), "{}", text(&on.stderr));
    // Off says nothing of it.
    let off = switched(&setup, &["summary", "off"]);
    assert!(!text(&off.stderr).contains("Orbit's plugin"));
}

/// A switch on one provider does not change the writer of another provider's chat.
#[test]
fn pass_names_the_writer_of_the_ready_codex_chat() {
    for steps in [&["on"][..], &["off"][..]] {
        let setup = Setup::new();
        let chat = codex_chat(&setup);
        set_summaries(&setup, steps);
        for args in [
            vec!["session", "pass"],
            vec!["session", "pass", "--session", chat],
        ] {
            let out = setup.run_any(&args, b"");
            let said = text(&out.stderr);
            assert!(
                said.contains("orbit run job scribe-session-pass"),
                "{steps:?}: {said}"
            );
            assert!(!said.contains("scribe summary run"), "{steps:?}: {said}");
        }
    }
}

/// Every provider's switch disables the plugin's profile, and the off notice
/// describes only that provider.
#[test]
fn each_provider_off_stops_the_plugin_profile_and_names_its_scope() {
    for provider in ["claude-code", "codex", "antigravity"] {
        let setup = memory_setup();
        setup.scribe("/scribe on");
        pass_on(&setup);
        let off = switched(&setup, &["--provider", provider, "summary", "off"]);
        assert!(off.status.success(), "{}", text(&off.stderr));
        let said = text(&off.stderr);
        assert!(
            said.contains(&format!("summaries are off for {provider}")),
            "{said}"
        );
        assert!(said.contains("nothing more is prepared or sent"), "{said}");
        assert!(said.contains("Other providers go on"), "{said}");
        let config = pass::claude_config(&setup.fx);
        let prepared =
            pass::plugin_tool(&setup.fx, &[], "memory-refresh-prepare", json!({}), &config)
                .unwrap();
        assert_eq!(prepared["nothing_new"], true, "{provider}: {prepared}");
    }
}

/// The profile is written from all recorded chats
/// (docs/design/worker/2_design.md §6), so the off of one provider does not
/// promise that nothing of its chats is sent while another provider, chosen
/// to write the profile, is on: it names that provider and what stops it.
/// Where nobody is chosen, or the chosen provider is the one turned off or
/// is off itself, nothing of these chats is sent and the notice says so.
#[test]
fn an_off_names_the_provider_that_still_reads_these_chats_for_the_profile() {
    for (writer, claude, off, corrupt_ran, reads) in [
        ("claude-code", "on", "codex", false, Some(true)),
        ("claude-code", "off", "codex", false, Some(false)),
        ("none", "on", "codex", false, Some(false)),
        ("claude-code", "on", "claude-code", false, Some(false)),
        ("claude-code", "on", "codex", true, None),
    ] {
        let case = format!(
            "{writer} writes, claude-code {claude}, {off} is turned off, corrupt_ran={corrupt_ran}"
        );
        let setup = Setup::new();
        set_summaries(&setup, &[claude]);
        let chosen = switched(&setup, &["summary", "profile", "--writer", writer]);
        assert!(chosen.status.success(), "{case}: {}", text(&chosen.stderr));
        if corrupt_ran {
            support::sql(
                &setup.fx.root(),
                "UPDATE summary_profile SET ran = 'not-a-timestamp' WHERE id = 1",
            );
        }

        let out = switched(&setup, &["--provider", off, "summary", "off", "--json"]);

        assert!(out.status.success(), "{case}: {}", text(&out.stderr));
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["provider"], off, "{case}: {json}");
        assert_eq!(json["summaries"], "off", "{case}: {json}");
        let said = text(&out.stderr);
        match reads {
            Some(reads) => {
                assert_eq!(
                    said.contains("claude-code still reads some of their text")
                        && said.contains("scribe summary profile --writer none"),
                    reads,
                    "{case}: {said}"
                );
                assert_eq!(
                    said.contains("nothing more is prepared or sent"),
                    !reads,
                    "{case}: {said}"
                );
                if reads {
                    let attempt = switched(&setup, &["summary", "profile", "--writer", "none"]);
                    assert!(
                        attempt.status.success(),
                        "{case}: {}",
                        text(&attempt.stderr)
                    );
                }
            }
            None => {
                assert!(said.contains("could not check"), "{case}: {said}");
                assert!(
                    said.contains("Repair the store before relying on the profile setting"),
                    "{case}: {said}"
                );
                assert!(
                    !said.contains("scribe summary profile --writer none"),
                    "{case}: {said}"
                );
                let attempt = switched(&setup, &["summary", "profile", "--writer", "none"]);
                assert!(
                    !attempt.status.success(),
                    "{case}: {}",
                    text(&attempt.stderr)
                );
                assert!(
                    !said.contains("nothing more is prepared or sent"),
                    "{case}: {said}"
                );
            }
        }
    }

    // Turning claude-code off with --forget-sign-in and an unreadable profile
    // timestamp still reports the committed switch and the sign-in removal.
    let setup = Setup::new();
    set_summaries(&setup, &["on"]);
    let sign_in_dir = setup.fx.root().join("sign-in");
    support::private_dir_all(&sign_in_dir);
    let sign_in = sign_in_dir.join("claude-code");
    std::fs::write(&sign_in, "not-a-real-token\n").unwrap();
    make_private(&sign_in);
    let chosen = switched(&setup, &["summary", "profile", "--writer", "claude-code"]);
    assert!(chosen.status.success(), "{}", text(&chosen.stderr));
    support::sql(
        &setup.fx.root(),
        "UPDATE summary_profile SET ran = 'not-a-timestamp' WHERE id = 1",
    );
    let out = switched(&setup, &["summary", "off", "--forget-sign-in", "--json"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["summaries"], "off", "{json}");
    assert_eq!(json["sign_in"]["state"], "removed", "{json}");
    let said = text(&out.stderr);
    assert!(said.contains("could not check"), "{said}");
    assert!(!said.contains("nothing more is prepared or sent"), "{said}");
    assert!(said.contains("deleted"), "{said}");
}

/// A `memory apply` conflict names `prepare`/`apply` once any provider's
/// summary switch is set, and Orbit's job while none is set
/// (docs/design/worker/2_design.md §9): basis mismatch, forgotten session,
/// stale `passed_stems` and mismatched derived fields all name the same
/// rebuild.
#[test]
fn memory_apply_conflicts_name_prepare_and_apply_once_a_switch_is_set() {
    let apply_req = |prepared: &Value, mutate: &dyn Fn(&mut Value)| {
        let mut request = json!({
            "basis": prepared["basis"],
            "cursor_to": prepared["cursor_to"],
            "session_ids": prepared["session_ids"],
            "backlog": prepared["backlog"],
            "passed_stems": prepared["passed_stems"],
            "answer": profile_answer("scribe, a memory store."),
            "allow_retry": false,
        });
        mutate(&mut request);
        request.to_string().into_bytes()
    };
    let failed_said = |setup: &Setup, body: Vec<u8>| {
        let out = setup.run_any(&["memory", "apply", "--json"], &body);
        assert_ne!(out.status.code(), Some(0), "{}", text(&out.stderr));
        text(&out.stdout) + &text(&out.stderr)
    };
    let check = |steps: &[&str], said: &str, what: &str| {
        assert!(said.contains("memory_changed"), "{steps:?} {what}: {said}");
        if steps.is_empty() {
            assert!(
                said.contains("orbit run job scribe-memory-refresh"),
                "{steps:?} {what}: {said}"
            );
        } else {
            assert!(
                !said.contains("orbit run job scribe-memory-refresh"),
                "{steps:?} {what}: {said}"
            );
            assert!(
                said.contains("scribe memory prepare --json"),
                "{steps:?} {what}: {said}"
            );
            assert!(
                said.contains("scribe memory apply"),
                "{steps:?} {what}: {said}"
            );
        }
    };

    for steps in [&[][..], &["on"][..], &["off"][..]] {
        // Forged derived fields and a stale stem: the store does not move,
        // so each refusal names the rebuild from the same prepared basis.
        let setup = memory_setup();
        setup.scribe("/scribe on");
        pass_on(&setup);
        let prepared = memory_json(&setup, &["prepare"]);
        assert_eq!(prepared["nothing_new"], false, "{steps:?}: {prepared}");
        set_summaries(&setup, steps);
        let forged_ids = apply_req(&prepared, &|request| {
            request["session_ids"]
                .as_array_mut()
                .unwrap()
                .push(json!("does-not-exist"));
        });
        check(steps, &failed_said(&setup, forged_ids), "session_ids");
        let stale_stem = apply_req(&prepared, &|request| {
            request["passed_stems"]
                .as_array_mut()
                .unwrap()
                .push(json!("2099-01-01-no-such-item"));
        });
        check(steps, &failed_said(&setup, stale_stem), "passed_stems");

        // A session forgotten after `prepare` was read.
        let setup = memory_setup();
        setup.scribe("/scribe on");
        pass_on(&setup);
        let prepared = memory_json(&setup, &["prepare"]);
        assert_eq!(prepared["nothing_new"], false, "{steps:?}: {prepared}");
        set_summaries(&setup, steps);
        support::sql(
            &setup.fx.root(),
            &format!(
                "UPDATE sessions SET forgotten = '2026-12-28T00:00:00Z' WHERE provider_session = '{ON}'"
            ),
        );
        let forgotten = apply_req(&prepared, &|_| {});
        check(steps, &failed_said(&setup, forgotten), "forgotten session");

        // A concurrent write: the first apply commits, the stale retry
        // meets the changed basis. `prepare` and `apply` by hand go on
        // working once a switch is set.
        let setup = memory_setup();
        setup.scribe("/scribe on");
        pass_on(&setup);
        set_summaries(&setup, steps);
        let prepared = memory_json(&setup, &["prepare"]);
        assert_eq!(prepared["nothing_new"], false, "{steps:?}: {prepared}");
        let body = apply_req(&prepared, &|_| {});
        setup.run(&["memory", "apply", "--json"], &body);
        check(steps, &failed_said(&setup, body), "basis mismatch");
    }
}

/// Orbit's profile job has nothing to do once any provider's switch has
/// been set, so `memory refresh` does not send the user to it, also for
/// Antigravity, whose own switch was never set.
#[test]
fn a_refresh_for_antigravity_names_no_orbit_job_once_another_switch_is_set() {
    let refresh = |setup: &Setup| {
        let out = setup.run_any(&["--provider", "antigravity", "memory", "refresh"], b"");
        text(&out.stdout) + &text(&out.stderr)
    };
    let setup = Setup::new();
    let before = refresh(&setup);
    assert!(before.contains("scribe-memory-refresh"), "{before}");
    set_summaries(&setup, &["off"]);
    let after = refresh(&setup);
    assert!(!after.contains("scribe-memory-refresh"), "{after}");
}
