/// What `scribe init` puts before a user it asks, word for word
/// (docs/design/worker/2_design.md §6): what is sent, where, how often at
/// most, who pays, what starts it, how to stop it, and the question.
fn init_asked() -> &'static str {
    "\
Scribe can summarise the chats you record with /scribe on. It sends their
text to Anthropic with a sign-in you create for Scribe, using a small model,
up to 200 times a day. It counts toward your plan. Once a week it also sends
your profile, saved preferences and recent summaries, with some of your
messages. A timer that Scribe installs for your account starts `scribe work`
every five minutes. Turn it off any time with `scribe summaries off`.
Summarise recorded chats? [y/N] "
}

/// A project for `scribe init` and a `PATH` that finds a stand-in for the
/// runtime of `provider`.
fn init_project(setup: &Setup, provider: &str) -> (PathBuf, String) {
    let project = setup.fx.elsewhere("project");
    setup.fx.create_private_dir_all(&project);
    let program = if provider == "codex" {
        "codex"
    } else {
        "claude"
    };
    let path = setup.fx.fake_program(program, "#!/bin/sh\nexit 0\n");
    (project, path.into_string().unwrap())
}

/// The shell line that runs `scribe init` for `provider` in the fixture's
/// project, with `more` after it. It ends the terminal's line, which a
/// Ctrl-C at the question leaves open, and keeps init's status.
fn init_line(setup: &Setup, provider: &str, more: &str) -> String {
    let (project, path) = init_project(setup, provider);
    format!(
        r#"PATH="{path}" "$SCRIBE" --provider {provider} init --target "{}" {more}; s=$?; echo; (exit $s)"#,
        project.display()
    )
}

/// `scribe init --json` with no terminal: its exit code, its report and
/// its stderr.
fn init_unasked(setup: &Setup, provider: &str, more: &[&str]) -> (Option<i32>, Value, String) {
    let (project, path) = init_project(setup, provider);
    let mut args = vec!["--provider", provider, "--json", "init", "--target"];
    args.push(project.to_str().unwrap());
    args.extend(more);
    let out = setup.fx.cmd(&args).env("PATH", &path).output().unwrap();
    (
        out.status.code(),
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
        text(&out.stderr),
    )
}

/// Whether init did its own work in the fixture's project: the receipt of
/// what it installed is there.
fn installed(setup: &Setup, provider: &str) -> bool {
    let config = if provider == "codex" {
        ".codex"
    } else {
        ".claude"
    };
    setup
        .fx
        .elsewhere("project")
        .join(config)
        .join("scribe-init.json")
        .exists()
}

/// Whether the timer's job is installed and the service manager was asked
/// to load it.
fn timer_installed(setup: &Setup) -> bool {
    let home = setup.fx.home();
    let asked = setup.fx.asked();
    let loaded = load_requests(&home, false)
        .iter()
        .all(|request| asked.contains(request));
    job_files(&home).iter().all(|file| file.exists()) && loaded
}

/// Whether init's own work is on record as done.
fn init_on_record(setup: &Setup) -> bool {
    support::audit_lines(&setup.fx.root())
        .iter()
        .any(|line| line["command"] == "init" && line["status"] == "success")
}

/// At a terminal `scribe init` does its own work and prints its report,
/// and only then prints the notice and asks (docs/design/worker/2_design.md
/// §6). Only a yes turns summaries on: then the switch is set and the
/// timer installed as `summaries on` does it, and the missing sign-in is
/// asked for at the hidden prompt, saved, and shown nowhere. Enter, a no
/// and the end of input leave the switch as nobody set it and install no
/// timer, and init does not ask a second time, but `--summaries` still
/// says yes. Ctrl-C at the question, or at the token after a yes, ends
/// init with its own work done and on record and is no answer: the next
/// init asks. Which words are a yes is `only_a_y_or_a_yes_is_a_yes`.
#[test]
fn init_asks_once_after_its_report_and_only_a_yes_turns_summaries_on() {
    use support::terminal::Terminal;

    const ASKED: &str = "Summarise recorded chats? [y/N] ";
    for (case, keys, exit) in [
        ("yes", &b"y\n"[..], 0),
        ("Enter", b"\n", 0),
        ("no", b"no\n", 0),
        ("the end of input", b"\x04", 0),
        ("Ctrl-C", b"\x03", 130),
        ("yes, then Ctrl-C at the token", b"y\n", 130),
    ] {
        let setup = Setup::new();
        let token = work_token();
        let file = setup.fx.root().join("sign-in/claude-code");
        let line = init_line(&setup, "claude-code", "");
        let mut terminal = Terminal::start(&setup.fx, &line);
        terminal.wait_for(ASKED);
        // By now the report is out and init's own work is on record.
        assert!(
            terminal.shown().contains("recorded\t") && init_on_record(&setup),
            "{case}: {}",
            terminal.shown()
        );
        terminal.send(keys);
        if case.starts_with("yes") {
            terminal.wait_for(token_prompt());
            let typed = format!("{token}\n");
            terminal.send(if exit == 0 { typed.as_bytes() } else { b"\x03" });
        }
        let shown = terminal.finish();

        assert_eq!(shown.exit(), exit, "{case}: {}", shown.0);
        assert_eq!(
            shown.0.matches(init_asked()).count(),
            1,
            "{case}: {}",
            shown.0
        );
        assert!(installed(&setup, "claude-code"), "{case}");
        assert!(shown.echo_is_on(), "{case}: {}", shown.0);
        if case == "yes" {
            assert!(!shown.0.contains(token), "the terminal showed the token");
            assert!(shown.0.contains("summaries are on"), "{}", shown.0);
            assert!(shown.0.contains("the token is saved in"), "{}", shown.0);
            assert_eq!(
                std::fs::read_to_string(&file).unwrap(),
                format!("{token}\n")
            );
            assert_eq!(holding(&setup, token), ["sign-in/claude-code"]);
            assert!(!support::audit_text(&setup.fx.root()).contains(token));
            assert!(timer_installed(&setup), "{:?}", setup.fx.asked());
            assert_eq!(stands(&setup), "on");
            assert_eq!(
                switch_audit(&setup),
                [(
                    String::from("summaries on"),
                    String::from("claude-code"),
                    String::new()
                )]
            );
            continue;
        }
        assert!(!file.exists(), "{case}");
        assert!(
            setup.fx.asked().is_empty(),
            "{case}: {:?}",
            setup.fx.asked()
        );
        assert!(
            job_files(&setup.fx.home())
                .iter()
                .all(|file| !file.exists()),
            "{case}"
        );
        assert_eq!(stands(&setup), "never_set", "{case}");
        assert!(
            switch_audit(&setup)
                .iter()
                .all(|(command, _, _)| command != "summaries on"),
            "{case}"
        );

        // The next init: an answer stands, and an interrupted one is none.
        let mut again = Terminal::start(&setup.fx, &line);
        if exit == 130 {
            again.wait_for(ASKED);
            again.send(b"\n");
            assert_eq!(again.finish().exit(), 0, "{case}");
            continue;
        }
        let told = "scribe summaries on` asks any time";
        assert!(shown.0.contains(told), "{case}: {}", shown.0);
        let shown = again.finish();
        assert_eq!(shown.exit(), 0, "{case}: {}", shown.0);
        assert!(!shown.0.contains("[y/N]"), "{case}: {}", shown.0);
        assert!(
            shown.0.contains("init asked once and does not ask again")
                && shown.0.contains("scribe summaries on"),
            "{case}: {}",
            shown.0
        );
        assert_eq!(stands(&setup), "never_set", "{case}");
        let (code, report, told) = init_unasked(&setup, "claude-code", &["--summaries"]);
        assert_eq!((code, stands(&setup).as_str()), (Some(0), "on"), "{told}");
        assert_eq!(report["summaries"]["changed"], true, "{case}: {report}");
    }
}

/// With no terminal to ask on `scribe init` asks nothing and changes
/// nothing about summaries, and says how they are turned on; that holds
/// where only its stderr is no terminal, and with `--json` also at a
/// terminal, as under `scribe update`, which starts init with it. That is
/// not an answer: a later init at a terminal asks. `--summaries` is the
/// only way for a script to say yes: the switch is then set as `summaries
/// on --yes` sets it, and the one report carries the switch's own answer.
/// Neither is the token asked for with `--json`.
#[test]
fn without_a_terminal_init_asks_nothing_and_only_the_flag_says_yes() {
    use support::terminal::Terminal;

    let setup = Setup::new();
    let (code, report, told) = init_unasked(&setup, "claude-code", &[]);
    assert_eq!(code, Some(0), "{told}");
    assert_eq!(
        report["summaries"],
        json!({"asked": false, "state": "never_set", "changed": false}),
        "{report}"
    );
    assert_eq!(report["changed"], true, "{report}");
    assert!(
        told.contains("it asks only at a terminal and without --json")
            && told.contains("scribe summaries on")
            && told.contains("--summaries"),
        "{told}"
    );
    assert!(!told.contains("[y/N]"), "{told}");
    assert!(installed(&setup, "claude-code"));
    assert!(setup.fx.asked().is_empty());
    assert_eq!(stands(&setup), "never_set");

    // Typing is possible, but what init says goes to a file; and one
    // document is asked for.
    for more in [
        r#"2> "$HOME/notices""#,
        r#"--json 2> "$HOME/notices""#,
        "--json",
    ] {
        let setup = Setup::new();
        let line = init_line(&setup, "claude-code", more);
        let shown = Terminal::start(&setup.fx, &line).finish();
        assert_eq!(shown.exit(), 0, "{more}: {}", shown.0);
        let notices = std::fs::read_to_string(setup.fx.home().join("notices"));
        let said = shown.0.clone() + &notices.unwrap_or_default();
        assert!(!said.contains("[y/N]"), "{more}: {said}");
        assert!(said.contains("asks only at a terminal"), "{more}: {said}");
        assert_eq!(stands(&setup), "never_set", "{more}");

        let mut asks = Terminal::start(&setup.fx, &init_line(&setup, "claude-code", ""));
        asks.wait_for("[y/N] ");
        asks.send(b"\n");
        assert_eq!(asks.finish().exit(), 0, "{more}");
    }

    let setup = Setup::new();
    let line = init_line(&setup, "claude-code", "--summaries --json");
    let shown = Terminal::start(&setup.fx, &line).finish();
    assert_eq!(shown.exit(), 0, "{}", shown.0);
    assert!(!shown.0.contains(token_prompt()), "{}", shown.0);
    assert_eq!(stands(&setup), "on");

    let setup = Setup::new();
    let (code, report, told) = init_unasked(&setup, "claude-code", &["--summaries"]);
    assert_eq!(code, Some(0), "{told}");
    let summaries = &report["summaries"];
    assert_eq!(
        (
            &summaries["asked"],
            &summaries["state"],
            &summaries["changed"]
        ),
        (&json!(false), &json!("on"), &json!(true)),
        "{report}"
    );
    assert_eq!(summaries["switch"]["summaries"], "on", "{report}");
    assert_eq!(summaries["switch"]["timer"]["state"], "loaded", "{report}");
    // No terminal: the sign-in is not asked for, and the step is named.
    assert_eq!(
        summaries["switch"]["sign_in"]["code"], "signin_missing",
        "{report}"
    );
    assert!(told.contains("`claude setup-token`"), "{told}");
    assert!(installed(&setup, "claude-code"));
    assert!(timer_installed(&setup), "{:?}", setup.fx.asked());
    assert_eq!(stands(&setup), "on");
    let audited: Vec<String> = support::audit_lines(&setup.fx.root())
        .iter()
        .filter(|line| line["status"] == "ok" || line["status"] == "success")
        .map(|line| line["command"].as_str().unwrap_or_default().to_owned())
        .filter(|command| command == "init" || command == "summaries on")
        .collect();
    assert_eq!(audited, ["init", "summaries on"]);
}

/// `scribe init` does not ask where an answer could change what works
/// (docs/design/worker/2_design.md §9): where the switch was set before,
/// on or off, and on a store that holds a summary of one of the
/// provider's chats, which Orbit's plugin wrote. There it names `scribe
/// summaries on`; where summaries are on it says nothing after its report.
/// Each row is at a terminal, where it would have asked. That init asked
/// before is in the test of the answers.
#[test]
fn init_does_not_ask_where_the_switch_was_set_or_summaries_exist() {
    use support::terminal::Terminal;

    for case in ["off", "on", "summarised"] {
        let setup = if case == "summarised" {
            let setup = memory_setup();
            setup.scribe("/scribe on");
            pass_on(&setup);
            setup
        } else {
            let setup = Setup::new();
            set_summaries(&setup, &[case]);
            setup
        };
        let before = stands(&setup);
        let asked_before = setup.fx.asked();

        let shown = Terminal::start(&setup.fx, &init_line(&setup, "claude-code", "")).finish();

        assert_eq!(shown.exit(), 0, "{case}: {}", shown.0);
        assert!(!shown.0.contains("[y/N]"), "{case}: {}", shown.0);
        assert!(!shown.0.contains(token_prompt()), "{case}: {}", shown.0);
        assert!(installed(&setup, "claude-code"), "{case}");
        assert_eq!(stands(&setup), before, "{case}");
        assert_eq!(setup.fx.asked(), asked_before, "{case}");
        let said = shown.0.replace('\n', " ");
        match case {
            "off" => assert!(
                said.contains("summaries are off") && said.contains("scribe summaries on"),
                "{}",
                shown.0
            ),
            // Only the report's own last sentence, which every init prints.
            "on" => {
                let (_, after) = said
                    .split_once("unless you turn summaries on.")
                    .expect("the report ends with the scheduler sentence");
                assert!(!after.contains("summaries"), "{}", shown.0);
            }
            _ => assert!(
                said.contains("holds summaries of this provider's chats already")
                    && said.contains("scribe summaries on"),
                "{}",
                shown.0
            ),
        }
    }
}

/// Scribe has no run of its own for Codex yet, so `scribe init` for it
/// asks nothing and says that summaries are not available, also at a
/// terminal. `--summaries` is refused there before anything is installed:
/// a script that says yes is not passed over in silence.
#[test]
fn init_for_a_provider_scribe_cannot_summarise_says_so() {
    use support::terminal::Terminal;

    let setup = Setup::new();
    let shown = Terminal::start(&setup.fx, &init_line(&setup, "codex", "")).finish();
    assert_eq!(shown.exit(), 0, "{}", shown.0);
    assert!(!shown.0.contains("[y/N]"), "{}", shown.0);
    assert!(
        shown
            .0
            .contains("summaries are not available for codex chats yet"),
        "{}",
        shown.0
    );
    assert!(installed(&setup, "codex"));

    let setup = Setup::new();
    let (code, report, told) = init_unasked(&setup, "codex", &["--summaries"]);
    assert_eq!((code, &report), (Some(2), &Value::Null), "{told}");
    assert!(
        told.contains("not available for codex chats yet")
            && told.contains("nothing was installed"),
        "{told}"
    );
    assert!(!installed(&setup, "codex"));
    assert!(support::audit_lines(&setup.fx.root()).is_empty());
    assert!(setup.fx.asked().is_empty());
}

/// A yes whose timer cannot be loaded leaves init's own work done and the
/// switch on, as after `summaries on`: init prints its report, which says
/// where the timer stands, and ends with the load's code, so a script
/// that passed `--summaries` sees it.
#[test]
fn a_timer_that_cannot_be_loaded_after_a_yes_is_inits_error_after_its_report() {
    // On macOS a job that launchd refuses is offered again for 25 seconds,
    // which this test would wait out: the failing timer is shown on Linux.
    if cfg!(target_os = "macos") {
        return;
    }
    let setup = Setup::new();
    setup.fx.refuse(loading_word(), 5);

    let (code, report, told) = init_unasked(&setup, "claude-code", &["--summaries"]);

    assert_eq!(code, Some(1), "{told}");
    assert_eq!(report["changed"], true, "{report}");
    assert!(installed(&setup, "claude-code"));
    let summaries = &report["summaries"];
    assert_eq!(
        (&summaries["state"], &summaries["switch"]["timer"]["code"]),
        (&json!("on"), &json!("timer_not_loaded")),
        "{report}"
    );
    let error: Value = serde_json::from_str(told.lines().last().unwrap()).unwrap();
    assert_eq!(error["code"], "timer_not_loaded", "{told}");
    assert_eq!(stands(&setup), "on");
}

/// A daily limit in the config that is none would refuse `summaries on`.
/// `--summaries` is refused for it before anything is installed. Without
/// the flag init does its own work, asks nothing, since the notice names
/// the limit, and says why: `scribe update` runs init in every project,
/// and this setting is no reason for it to fail.
#[test]
fn a_config_that_refuses_the_switch_refuses_the_flag_and_not_init() {
    let setup = Setup::new();
    setup.fx.config("[summaries]\ndaily_limit = 0\n");

    let (code, report, told) = init_unasked(&setup, "claude-code", &["--summaries"]);
    assert!(code != Some(0) && report == Value::Null, "{code:?} {told}");
    assert!(told.contains("daily_limit"), "{told}");
    assert!(!installed(&setup, "claude-code"));

    let (code, report, told) = init_unasked(&setup, "claude-code", &[]);
    assert_eq!(code, Some(0), "{told}");
    assert_eq!(report["summaries"]["asked"], false, "{report}");
    assert!(told.contains("daily_limit"), "{told}");
    assert!(installed(&setup, "claude-code"));
    assert_eq!(stands(&setup), "never_set");
}

/// A store from before the step reads as one where init never asked, and
/// no read upgrades it: an init with `--json` says nothing of a question,
/// and the first answer that is kept writes the table.
#[test]
fn a_store_from_before_the_question_reads_as_never_asked() {
    use support::terminal::Terminal;

    let setup = Setup::new();
    let line = init_line(&setup, "claude-code", "");
    let (code, _, told) = init_unasked(&setup, "claude-code", &[]);
    assert_eq!(code, Some(0), "{told}");
    support::sql(
        &setup.fx.root(),
        "DROP TABLE summary_questions; PRAGMA user_version = 37;",
    );
    let version = || {
        rusqlite::Connection::open(setup.fx.root().join("scribe.db"))
            .unwrap()
            .query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))
            .unwrap()
    };

    let mut terminal = Terminal::start(&setup.fx, &line);
    terminal.wait_for("[y/N] ");
    assert_eq!(version(), 37, "a read upgraded the store");
    terminal.send(b"\n");
    assert_eq!(terminal.finish().exit(), 0);
    assert_eq!(version(), 38);
    let shown = Terminal::start(&setup.fx, &line).finish();
    assert!(!shown.0.contains("[y/N]"), "{}", shown.0);
}
