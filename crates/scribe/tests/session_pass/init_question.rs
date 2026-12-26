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
/// project, with `more` after it.
fn init_line(setup: &Setup, provider: &str, more: &str) -> String {
    let (project, path) = init_project(setup, provider);
    format!(
        r#"PATH="{path}" "$SCRIBE" --provider {provider} init --target "{}" {more}"#,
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

/// At a terminal `scribe init` prints the notice and asks once, and only
/// a yes turns summaries on (docs/design/worker/2_design.md §6): then the
/// switch is set and the timer installed as `summaries on` does it, and
/// the missing sign-in is asked for at the hidden prompt, saved, and shown
/// nowhere. Enter, a no and the end of input leave the switch as nobody
/// set it and install no timer. Init's own work is done whatever the
/// answer. Which words are a yes is `only_a_y_or_a_yes_is_a_yes`.
#[test]
fn init_asks_at_a_terminal_and_only_a_yes_turns_summaries_on() {
    use support::terminal::Terminal;

    for (answer, yes) in [
        (&b"y\n"[..], true),
        (b"\n", false),
        (b"no\n", false),
        (b"\x04", false),
    ] {
        let case = String::from_utf8_lossy(answer).into_owned();
        let setup = Setup::new();
        let token = work_token();
        let mut terminal = Terminal::start(&setup.fx, &init_line(&setup, "claude-code", ""));
        terminal.wait_for("Summarise recorded chats? [y/N] ");
        terminal.send(answer);
        if yes {
            terminal.wait_for(token_prompt());
            terminal.send(format!("{token}\n").as_bytes());
        }
        let shown = terminal.finish();

        assert_eq!(shown.exit(), 0, "{case:?}: {}", shown.0);
        assert!(shown.0.contains(init_asked()), "{case:?}: {}", shown.0);
        assert_eq!(shown.0.matches("[y/N]").count(), 1, "{case:?}: {}", shown.0);
        assert!(installed(&setup, "claude-code"), "{case:?}");
        assert!(!shown.0.contains(token), "the terminal showed the token");
        assert!(shown.echo_is_on(), "{case:?}: {}", shown.0);
        let file = setup.fx.root().join("sign-in/claude-code");
        if yes {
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
        } else {
            assert!(
                shown.0.contains("summaries were not turned on")
                    && shown.0.contains("scribe summaries on"),
                "{case:?}: {}",
                shown.0
            );
            assert!(!shown.0.contains(token_prompt()), "{case:?}: {}", shown.0);
            assert!(!file.exists(), "{case:?}");
            assert!(
                setup.fx.asked().is_empty(),
                "{case:?}: {:?}",
                setup.fx.asked()
            );
            assert!(
                job_files(&setup.fx.home())
                    .iter()
                    .all(|file| !file.exists())
            );
            assert_eq!(stands(&setup), "never_set", "{case:?}");
            assert!(switch_audit(&setup).is_empty(), "{case:?}");
        }
    }
}

/// With no terminal to ask on `scribe init` asks nothing and changes
/// nothing about summaries, and says how they are turned on; that holds
/// where only its stderr is no terminal, as under `scribe update`, which
/// keeps the output of the init it starts. `--summaries` is the only way
/// for a script to say yes: the switch is then set as `summaries on
/// --yes` sets it, and the report carries the switch's own answer.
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
        told.contains("no terminal to ask on")
            && told.contains("scribe summaries on")
            && told.contains("--summaries"),
        "{told}"
    );
    assert!(!told.contains("[y/N]"), "{told}");
    assert!(installed(&setup, "claude-code"));
    assert!(setup.fx.asked().is_empty());
    assert_eq!(stands(&setup), "never_set");

    // Typing is possible, but what init says goes to a file.
    let setup = Setup::new();
    let line = init_line(&setup, "claude-code", r#"2> "$HOME/notices""#);
    let shown = Terminal::start(&setup.fx, &line).finish();
    assert_eq!(shown.exit(), 0, "{}", shown.0);
    let notices = std::fs::read_to_string(setup.fx.home().join("notices")).unwrap();
    assert!(!(shown.0.clone() + &notices).contains("[y/N]"), "{notices}");
    assert!(notices.contains("no terminal to ask on"), "{notices}");
    assert_eq!(stands(&setup), "never_set");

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
/// summaries on`; where summaries are on it says nothing of them. Each
/// row is at a terminal, where it would have asked.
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
            "on" => assert!(!said.contains("summaries"), "{}", shown.0),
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
