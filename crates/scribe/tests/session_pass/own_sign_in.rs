/// A sign-in of a form no general pattern knows.
fn plain_sign_in() -> &'static str {
    "an-invented-sign-in-of-another-form-0123456789"
}

/// Words that quote `token` alone, directly after a letter, and inside an
/// address.
fn quoting(token: &str) -> String {
    format!(
        "Crews. {DEFINED}. It printed {token} and then key{token} and \
         https://example.invalid/?t%3D{token}&next=1"
    )
}

/// Put `content` where Scribe's own sign-in is kept, private.
fn save_sign_in(setup: &Setup, content: &str) -> PathBuf {
    let sign_in = setup.fx.root().join("sign-in/claude-code");
    support::private_dir_all(sign_in.parent().unwrap());
    std::fs::write(&sign_in, content).unwrap();
    make_private(&sign_in);
    sign_in
}

fn admin_key() -> String {
    api_key().replacen("sk-ant-api", "sk-ant-admin", 1)
}

/// Put a sign-in file that gives no sign-in in `setup`'s store.
fn unusable_sign_in(setup: &Setup, case: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let token = plain_sign_in();
    match case {
        "two lines" => {
            save_sign_in(setup, &format!("{token}\n{token}\n"));
        }
        "empty" => {
            save_sign_in(setup, "");
        }
        "an API key" => {
            save_sign_in(setup, &format!("{}\n", api_key()));
        }
        "an admin key" => {
            save_sign_in(setup, &admin_key());
        }
        "open to others" => {
            let file = save_sign_in(setup, &format!("{token}\n"));
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        "a link" => {
            let file = save_sign_in(setup, "");
            std::fs::remove_file(&file).unwrap();
            let target = setup.fx.elsewhere("token");
            std::fs::write(&target, format!("{token}\n")).unwrap();
            make_private(&target);
            std::os::unix::fs::symlink(&target, &file).unwrap();
        }
        // Opening a pipe for reading waits for a writer that never comes.
        "a pipe" => {
            let file = save_sign_in(setup, "");
            std::fs::remove_file(&file).unwrap();
            let made = std::process::Command::new("mkfifo")
                .args(["-m", "600"])
                .arg(&file)
                .status()
                .unwrap();
            assert!(made.success());
        }
        "a second name" => {
            let file = save_sign_in(setup, &format!("{token}\n"));
            std::fs::hard_link(&file, setup.fx.elsewhere("second-name")).unwrap();
        }
        other => panic!("no such case: {other}"),
    }
}

/// Every writer masks Scribe's own sign-in, as the worker does
/// (docs/design/worker/2_design.md §4): the hook that saves a typed
/// message, an entry added by hand, and the pass of Orbit's plugin, in
/// the request it prepares and in the record it writes. Nothing they print
/// or log holds it either.
#[test]
fn every_writer_masks_the_sign_in_wherever_text_quotes_it() {
    for token in [work_token(), plain_sign_in(), api_key()] {
        let setup = Setup::new();
        save_sign_in(&setup, &format!("{token}\n"));
        let said = quoting(token);
        setup.write(ON, &[line("user", "u-1", &said)]);
        let mut printed = setup.scribe("/scribe on");

        // A hook saves the typed message.
        let mut payload = setup.payload("UserPromptSubmit");
        payload["prompt"] = json!(format!("And again: {said}"));
        setup.append(ON, &[line("user", "u-2", &format!("And again: {said}"))]);
        let hook = setup.hook_with_env("user-prompt-submit", &payload, "SCRIBE_LOG", "trace");
        assert!(hook.status.success(), "{}", text(&hook.stderr));
        printed.push_str(&format!("{}{}", text(&hook.stdout), text(&hook.stderr)));
        let saved = stored(&setup);
        assert_eq!(saved.len(), 2, "{saved:?}");
        for (_, words) in &saved {
            assert!(
                words.contains("key[redacted:CLAUDE_CODE_OAUTH_TOKEN] and"),
                "{words}"
            );
        }

        // An entry added by hand.
        let added = setup.fx.check(
            setup
                .fx
                .cmd(&[
                    "entry",
                    "add",
                    "--tag",
                    "preferences",
                    "--author",
                    "opus",
                    "--json",
                ])
                .arg(format!("the queue stays short, said key{token}"))
                .env("SCRIBE_LOG", "trace"),
            Capture,
        );
        assert!(added.status.success(), "{}", text(&added.stderr));
        printed.push_str(&format!("{}{}", text(&added.stdout), text(&added.stderr)));

        // The pass of Orbit's plugin: what it sends and what it writes.
        let mut body = answer();
        body["summary"] = json!(format!("Crews were defined. It printed key{token}."));
        setup.answer(&body);
        let pass = setup.run_pass(&["session", "pass", "--json"], &[("SCRIBE_LOG", "trace")]);
        assert_eq!(pass.status.code(), Some(0), "{}", text(&pass.stderr));
        printed.push_str(&format!("{}{}", text(&pass.stdout), text(&pass.stderr)));
        let requests = setup.prompts();
        assert!(!requests.is_empty(), "the pass asked nothing");
        for request in &requests {
            assert!(!request.contains(token), "a request holds the sign-in");
        }
        assert!(
            requests
                .iter()
                .any(|request| request.contains("[redacted:CLAUDE_CODE_OAUTH_TOKEN]")),
            "no request holds the quoting words"
        );
        let record = setup.record(ON).unwrap().to_string();
        assert!(
            record.contains("key[redacted:CLAUDE_CODE_OAUTH_TOKEN]"),
            "{record}"
        );

        assert!(!printed.contains(token), "a writer printed the sign-in");
        // The store, its audit log included.
        assert!(!kept(&setup).contains(token), "the store holds the sign-in");
    }
}

/// A sign-in file that gives no sign-in stops no writer and makes none
/// wait: each saves as it did without the file, and `scribe status` names
/// the file, its code and the step. Nothing is wrong with a store that has
/// no such file.
#[test]
fn a_sign_in_file_that_gives_none_stops_no_writer_and_status_names_it() {
    let status = |setup: &Setup| -> Value {
        let out = setup.fx.check(Cli(&["status", "--json"]), Capture);
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let cases = [
        ("two lines", "signin_malformed"),
        ("empty", "signin_empty"),
        ("an API key", "signin_api_key"),
        ("an admin key", "signin_api_key"),
        ("open to others", "signin_permissions"),
        ("a link", "signin_link"),
        ("a pipe", "signin_not_regular"),
        ("a second name", "signin_not_regular"),
    ];
    for (case, code) in cases {
        let setup = Setup::new();
        setup.scribe("/scribe on");
        assert_eq!(status(&setup)["sign_in"], Value::Null, "{case}: no file");
        unusable_sign_in(&setup, case);
        let file = setup.fx.root().join("sign-in/claude-code");

        let mut payload = setup.payload("UserPromptSubmit");
        payload["prompt"] = json!("Keep the queue short.");
        setup.append(ON, &[line("user", "u-2", "Keep the queue short.")]);
        let mut hook = support::ChildGuard::new(
            setup
                .fx
                .cmd(&["hook", "user-prompt-submit"])
                .env("PATH", &setup.path)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        );
        {
            use std::io::Write as _;
            let mut stdin = hook.child().stdin.take().unwrap();
            stdin.write_all(payload.to_string().as_bytes()).unwrap();
        }
        let began = std::time::Instant::now();
        while hook.child().try_wait().unwrap().is_none() {
            assert!(
                began.elapsed() < std::time::Duration::from_secs(30),
                "{case}: the hook waits for the sign-in file"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let hook = hook.finish();
        assert!(hook.status.success(), "{case}: {}", text(&hook.stderr));
        assert_eq!(text(&hook.stderr), "", "{case}");
        assert_eq!(stored_ids(&setup), ["u-1", "u-2"], "{case}");

        let added = setup.fx.check(
            Cli(&[
                "entry",
                "add",
                "--tag",
                "preferences",
                "--author",
                "opus",
                "the queue stays short",
            ]),
            Capture,
        );
        assert!(added.status.success(), "{case}: {}", text(&added.stderr));

        let found = status(&setup);
        assert!(!found.to_string().contains(&admin_key()), "{case}");
        assert_eq!(found["sign_in"]["code"], code, "{case}");
        let detail = found["sign_in"]["detail"].as_str().unwrap();
        assert!(
            detail.contains(&file.display().to_string()),
            "{case}: {detail}"
        );
        let fix = found["sign_in"]["fix"].as_str().unwrap();
        assert!(
            found["next"]
                .as_array()
                .unwrap()
                .iter()
                .any(|step| step == fix),
            "{case}: {found}"
        );
        assert!(!found.to_string().contains(plain_sign_in()), "{case}");
        assert!(!found.to_string().contains(api_key()), "{case}");
        let shown = setup.fx.check(Cli(&["status"]), Capture);
        assert!(!text(&shown.stdout).contains(&admin_key()), "{case}");
        assert!(!text(&shown.stderr).contains(&admin_key()), "{case}");
        assert!(
            text(&shown.stdout).contains(&format!("sign-in:      not usable ({code}) · ")),
            "{case}: {}",
            text(&shown.stdout)
        );
        // A file that is usable again is no longer named.
        if std::fs::symlink_metadata(&file).is_ok() {
            std::fs::remove_file(&file).unwrap();
        }
        let _ = std::fs::remove_file(setup.fx.elsewhere("second-name"));
        save_sign_in(&setup, &format!("{}\n", plain_sign_in()));
        assert_eq!(status(&setup)["sign_in"], Value::Null, "{case}: repaired");
    }
}

/// `scribe summary off --forget-sign-in` deletes Scribe's own sign-in
/// file and nothing else (docs/design/worker/2_design.md §4): the folder
/// and a file beside it stay. It says that the token itself is not
/// cancelled, and succeeds where there is no file. Without the flag the
/// file stays. Nothing of the file is printed, stored or logged.
#[test]
fn summaries_off_forgets_the_sign_in_only_when_asked() {
    let setup = Setup::new();
    let token = plain_sign_in();
    let file = save_sign_in(&setup, &format!("{token}\n"));
    let beside = file.with_file_name("a-note-of-the-users");
    std::fs::write(&beside, "kept").unwrap();
    set_summaries(&setup, &["on"]);
    let off = |args: &[&str]| {
        let out = switched(&setup, args);
        let printed: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
        assert!(!all.contains(token), "{all}");
        (out.status.code(), printed, text(&out.stderr))
    };

    let (code, said, _) = off(&["summary", "off", "--json"]);
    assert_eq!((code, &said["sign_in"]), (Some(0), &Value::Null), "{said}");
    assert!(file.exists(), "off alone deleted the sign-in");

    // Scribe keeps no sign-in for another provider, and says that: not
    // that it holds none, while Claude Code's lies there.
    let (code, said, told) = off(&[
        "summary",
        "off",
        "--forget-sign-in",
        "--provider",
        "codex",
        "--json",
    ]);
    assert_eq!((code, &said["sign_in"]["state"]), (Some(0), &json!("none")));
    assert!(
        told.contains("Scribe keeps no sign-in for codex, so none was deleted"),
        "{told}"
    );
    assert!(!told.contains("the token"), "{told}");
    assert!(file.exists(), "another provider's off deleted the sign-in");

    // Nothing may stand in the way of an off, a config that is refused
    // included. Summaries are off already: the file goes all the same, and
    // that is a change.
    let config = setup.fx.root().join("config.toml");
    std::fs::write(&config, "[summaries]\ndaily_limit = 0\n").unwrap();
    make_private(&config);
    let (code, said, told) = off(&["summary", "off", "--forget-sign-in", "--json"]);
    assert_eq!(code, Some(0), "{told}");
    assert_eq!(
        said["sign_in"],
        json!({"state": "removed", "code": null, "detail": null, "fix": null}),
        "{said}"
    );
    assert_eq!(said["summaries"], "off", "{said}");
    assert!(file.symlink_metadata().is_err(), "the sign-in is left");
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "kept");
    assert!(told.contains("does not cancel the token"), "{told}");
    assert!(!told.contains("nothing changed"), "{told}");

    // None is left: a success that says so, and still what holds for the
    // token.
    let (code, said, told) = off(&["summary", "off", "--forget-sign-in", "--json"]);
    assert_eq!((code, &said["sign_in"]["state"]), (Some(0), &json!("none")));
    assert!(told.contains("nothing changed"), "{told}");
    assert!(told.contains("does not cancel the token"), "{told}");
    // One line for the off that changed the switch and one for the
    // removal, with the provider's name and nothing else.
    assert_eq!(
        switch_audit(&setup)
            .iter()
            .filter(|(command, target, _)| command == "summaries off" && target == "claude-code")
            .count(),
        2
    );
    assert!(!kept(&setup).contains(token), "the store holds the sign-in");
}

/// A sign-in that is not Scribe's own file is not deleted, and nothing is
/// deleted through a link: with a link at the file's place or at the
/// folder's, the link and what it leads to stay, and the command ends with
/// `signin_not_removed` after it said that summaries are off.
#[test]
fn forgetting_the_sign_in_deletes_nothing_that_is_not_scribes_own_file() {
    for place in ["the file", "the folder"] {
        let setup = Setup::new();
        set_summaries(&setup, &["on"]);
        let folder = setup.fx.root().join("sign-in");
        let outside = setup.fx.elsewhere("outside");
        support::private_dir_all(&outside);
        let other = outside.join("claude-code");
        std::fs::write(&other, "another file\n").unwrap();
        make_private(&other);
        let link = if place == "the file" {
            support::private_dir_all(&folder);
            folder.join("claude-code")
        } else {
            let _ = std::fs::remove_dir_all(&folder);
            folder.clone()
        };
        let leads_to = if place == "the file" {
            &other
        } else {
            &outside
        };
        std::os::unix::fs::symlink(leads_to, &link).unwrap();

        let out = switched(&setup, &["summary", "off", "--forget-sign-in", "--json"]);
        let said: Value = serde_json::from_slice(&out.stdout).unwrap();
        let told = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{place}: {told}");
        assert_eq!(
            (
                &said["summaries"],
                &said["sign_in"]["state"],
                &said["sign_in"]["code"]
            ),
            (&json!("off"), &json!("left"), &json!("signin_not_removed")),
            "{place}: {said}"
        );
        let detail = said["sign_in"]["detail"].as_str().unwrap();
        assert!(
            detail.contains(link.to_str().unwrap()) && detail.contains("link"),
            "{place}: {detail}"
        );
        assert!(told.contains("signin_not_removed"), "{place}: {told}");
        assert_eq!(std::fs::read_link(&link).unwrap(), *leads_to, "{place}");
        assert_eq!(
            std::fs::read_to_string(&other).unwrap(),
            "another file\n",
            "{place}"
        );
    }
}

/// A link at the sign-in folder is refused before anything looks through
/// it. The folder's existing guard names a directory that can be searched.
/// These two targets make that search fail: a regular file (`ENOTDIR`) and
/// a directory of mode `000` (`EACCES`). Both still end `signin_not_removed`
/// and name the link, and neither the link nor what it names is touched
/// (docs/design/worker/2_design.md §4, STD-05 §R7).
#[test]
fn forgetting_a_linked_sign_in_folder_is_refused_without_following_it() {
    use std::os::unix::fs::PermissionsExt as _;

    for (case, name) in [
        ("a regular file", "sign-in-file"),
        ("an unsearchable directory", "sign-in-locked"),
    ] {
        let setup = Setup::new();
        set_summaries(&setup, &["on"]);
        let folder = setup.fx.root().join("sign-in");
        if folder.symlink_metadata().is_ok() {
            std::fs::remove_dir_all(&folder).unwrap();
        }
        let target = setup.fx.elsewhere(name);
        let marker = target.join("kept");
        match case {
            "a regular file" => {
                std::fs::write(&target, "not a directory\n").unwrap();
                make_private(&target);
            }
            "an unsearchable directory" => {
                support::private_dir_all(&target);
                std::fs::write(&marker, "kept\n").unwrap();
                make_private(&marker);
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o000)).unwrap();
            }
            other => panic!("no such case: {other}"),
        }
        std::os::unix::fs::symlink(&target, &folder).unwrap();

        let out = switched(&setup, &["summary", "off", "--forget-sign-in", "--json"]);
        if case == "an unsearchable directory" {
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).unwrap();
        }

        let said: Value = serde_json::from_slice(&out.stdout).unwrap();
        let told = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{case}: {told}");
        assert_eq!(
            (
                &said["summaries"],
                &said["sign_in"]["state"],
                &said["sign_in"]["code"]
            ),
            (&json!("off"), &json!("left"), &json!("signin_not_removed")),
            "{case}: {said}"
        );
        let detail = said["sign_in"]["detail"].as_str().unwrap_or_default();
        assert!(
            detail.contains(folder.to_str().unwrap()) && detail.contains("link"),
            "{case}: {detail}"
        );
        assert!(told.contains("signin_not_removed"), "{case}: {told}");
        assert_eq!(std::fs::read_link(&folder).unwrap(), target, "{case}");
        match case {
            "a regular file" => {
                assert_eq!(
                    std::fs::read_to_string(&target).unwrap(),
                    "not a directory\n",
                    "{case}"
                );
            }
            "an unsearchable directory" => {
                assert_eq!(
                    std::fs::read_to_string(&marker).unwrap(),
                    "kept\n",
                    "{case}"
                );
            }
            _ => {}
        }
    }
}

/// What the prompt for the token ends with.
fn token_prompt() -> &'static str {
    "Token: "
}

/// The files under the store's root that hold `token`, by their path
/// under it. No link is followed.
fn holding(setup: &Setup, token: &str) -> Vec<String> {
    fn walk(dir: &std::path::Path, token: &str, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                walk(&path, token, found);
            } else if meta.is_file()
                && std::fs::read(&path)
                    .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(token))
            {
                found.push(path);
            }
        }
    }
    let root = setup.fx.root();
    let mut found = Vec::new();
    walk(&root, token, &mut found);
    found.sort();
    found
        .iter()
        .map(|path| {
            path.strip_prefix(&root)
                .unwrap_or(path)
                .display()
                .to_string()
        })
        .collect()
}

/// At a terminal with no sign-in, `summary on` asks for the token and
/// shows nothing of what is pasted (docs/design/worker/2_design.md §4).
/// The prompt says what setup promises: the command that makes the token,
/// a year, no known way to cancel it, a paid plan, no API key. The token
/// is saved as Scribe's own file, mode 600 in a folder of mode 700, and
/// stands nowhere else: not on the terminal, not in the audit log, in no
/// other file of the store. The echo is on again afterwards. A saved
/// sign-in is a change of its own, audited with the provider's name, also
/// where the switch was on already.
#[test]
fn summaries_on_asks_for_the_token_at_a_terminal_and_shows_nothing_of_it() {
    use std::os::unix::fs::PermissionsExt as _;
    use support::terminal::Terminal;

    let setup = Setup::new();
    let token = work_token();
    let file = setup.fx.root().join("sign-in/claude-code");
    // The switch is on already, without a sign-in.
    set_summaries(&setup, &["on"]);
    let lines_before = switch_audit(&setup).len();

    let mut terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on"#);
    terminal.wait_for("Summarise recorded chats? [y/N] ");
    terminal.send(b"y\n");
    terminal.wait_for(token_prompt());
    terminal.send(format!("{token}\n").as_bytes());
    let shown = terminal.finish();

    assert_eq!(shown.exit(), 0, "{}", shown.0);
    assert!(!shown.0.contains(token), "the terminal showed the token");
    for promised in [
        "`claude setup-token`",
        "What you paste is not shown",
        "valid for a year",
        "no documented way to cancel it",
        "a paid Claude plan",
        "An API key is not accepted",
        "Ctrl-C stops here and changes nothing.",
        &format!("It is saved in {}.", file.display()),
    ] {
        let said = shown.0.replace('\n', " ");
        assert!(said.contains(promised), "{promised}: {}", shown.0);
    }
    assert!(shown.echo_is_on(), "{}", shown.0);
    assert!(
        shown.0.contains("the token is saved in") && shown.0.contains("scribe status --check"),
        "{}",
        shown.0
    );
    assert!(!shown.0.contains("nothing changed"), "{}", shown.0);

    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        format!("{token}\n")
    );
    let mode = |path: &std::path::Path| path.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    assert_eq!(holding(&setup, token), ["sign-in/claude-code"]);
    let audit = switch_audit(&setup);
    assert_eq!(audit.len(), lines_before + 1, "{audit:?}");
    assert_eq!(
        (
            audit.last().unwrap().0.as_str(),
            audit.last().unwrap().1.as_str()
        ),
        ("summaries on", "claude-code")
    );
    assert!(!support::audit_text(&setup.fx.root()).contains(token));
}

/// Whether the store has a sign-in file, and where its summary switch
/// stands as a worker reads it.
fn after_prompt(setup: &Setup) -> (bool, String) {
    let file = setup.fx.root().join("sign-in/claude-code");
    let worker = switched(setup, &["summary", "run", "--json"]);
    let report: Value = serde_json::from_slice(&worker.stdout).unwrap_or(Value::Null);
    (
        file.symlink_metadata().is_ok(),
        report["status"].as_str().unwrap_or_default().to_owned(),
    )
}

/// The terminal shows what is typed again however the prompt ends
/// (docs/design/worker/2_design.md §4): after an answer that is refused,
/// the end of input, Ctrl-C, and a signal from another process. Each but
/// the answer of the test above leaves no file and the switch as it was.
/// The end of input is an error, never an empty token, and nothing is
/// asked twice (STD-01 R27). A process ended by a signal ends by that
/// signal, as it would have without the prompt.
#[test]
fn the_echo_is_back_however_the_prompt_ends() {
    use support::terminal::Terminal;

    for (case, exit) in [
        ("a refused answer", 1),
        ("the end of input", 1),
        ("Ctrl-C", 130),
        ("SIGTERM", 143),
        ("SIGHUP", 129),
    ] {
        let setup = Setup::new();
        let mut terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on --yes --json"#);
        terminal.wait_for(token_prompt());
        match case {
            "a refused answer" => terminal.send(b"\n"),
            "the end of input" => terminal.send(b"\x04"),
            "Ctrl-C" => terminal.send(b"\x03"),
            "SIGTERM" => terminal.signal("TERM"),
            "SIGHUP" => terminal.signal("HUP"),
            other => panic!("no such case: {other}"),
        }
        let shown = terminal.finish();

        assert_eq!(shown.exit(), exit, "{case}: {}", shown.0);
        assert!(shown.echo_is_on(), "{case}: {}", shown.0);
        assert_eq!(
            shown.0.matches(token_prompt()).count(),
            1,
            "{case}: {}",
            shown.0
        );
        match case {
            "a refused answer" => assert!(shown.0.contains("signin_empty"), "{}", shown.0),
            "the end of input" => {
                assert!(shown.0.contains("cannot read the token"), "{}", shown.0);
            }
            _ => {}
        }
        assert_eq!(
            after_prompt(&setup),
            (false, String::from("never_set")),
            "{case}"
        );
    }
}

/// The keys that stop a program do nothing while the token is asked for:
/// a stopped program would leave the terminal without its echo. Ctrl-Z
/// everywhere, and Ctrl-Y where the system has it. Typed there, the key
/// is one more character of a line that is no token.
#[test]
fn the_keys_that_stop_a_program_do_not_stop_the_prompt() {
    use support::terminal::Terminal;

    let keys: &[(&str, &[u8])] = if cfg!(target_os = "macos") {
        &[("Ctrl-Z", b"\x1a"), ("Ctrl-Y", b"\x19")]
    } else {
        &[("Ctrl-Z", b"\x1a")]
    };
    for (case, key) in keys {
        let setup = Setup::new();
        let mut terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on --yes --json"#);
        terminal.wait_for(token_prompt());
        terminal.send(key);
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(!terminal.stopped(), "{case} stopped the prompt");
        terminal.send(b"\n");
        let shown = terminal.finish();

        assert_eq!(shown.exit(), 1, "{case}: {}", shown.0);
        assert!(shown.0.contains("signin_malformed"), "{case}: {}", shown.0);
        assert!(shown.echo_is_on(), "{case}: {}", shown.0);
        assert!(!after_prompt(&setup).0, "{case}");
    }
}

/// What is pasted is saved only when it has a token's form: an empty
/// line, more than one line, an API key, and a line too short or with a
/// quote are refused with the code the file's reader has for them, and
/// nothing is saved, switched or asked again. A token copied from a
/// wrapped terminal line arrives as two lines, at once or the second a
/// little later: the first half has a token's form, and is refused all
/// the same. What is left of a paste is discarded before the echo
/// returns, so it reaches neither the terminal nor the shell. Nothing of
/// what was pasted is shown or kept.
#[test]
fn a_paste_that_is_no_token_is_refused_and_nothing_is_saved() {
    use support::terminal::Terminal;

    let token = work_token();
    let (first, second) = token.split_at(token.len() / 2);
    let quoted = format!("{token}\"\n");
    let two_lines = format!("{first}\n{second}\n");
    let admin = admin_key();
    let cases: [(&str, &str, &str); 8] = [
        ("an empty line", "\n", "signin_empty"),
        ("spaces", "   \n", "signin_empty"),
        ("two lines at once", &two_lines, "signin_malformed"),
        ("a second line later", "", "signin_malformed"),
        ("an API key", &format!("{}\n", api_key()), "signin_api_key"),
        ("an admin key", &format!("{admin}\n"), "signin_api_key"),
        ("too short", "short\n", "signin_malformed"),
        ("a quote", &quoted, "signin_malformed"),
    ];
    // After Scribe: whatever is still waiting on the terminal, as the
    // shell would read it next.
    let line = concat!(
        r#""$SCRIBE" summary on --yes --json; code=$?; "#,
        r#"stty -icanon min 0 time 5; rest=$(dd bs=1 count=64 2>/dev/null); stty icanon; "#,
        r#"echo "rest=[$rest]"; (exit $code)"#,
    );
    for (case, keys, code) in cases {
        let setup = Setup::new();
        let mut terminal = Terminal::start(&setup.fx, line);
        terminal.wait_for(token_prompt());
        if case == "a second line later" {
            terminal.send(format!("{first}\n").as_bytes());
            std::thread::sleep(std::time::Duration::from_millis(20));
            terminal.send(format!("{second}\n").as_bytes());
        } else {
            terminal.send(keys.as_bytes());
        }
        let shown = terminal.finish();

        assert!(!shown.0.contains(&admin), "{case} showed pasted text");
        assert_eq!(shown.exit(), 1, "{case}: {}", shown.0);
        assert!(shown.0.contains(code), "{case}: {}", shown.0);
        assert!(shown.0.contains("rest=[]"), "{case}: {}", shown.0);
        assert!(shown.echo_is_on(), "{case}: {}", shown.0);
        assert_eq!(shown.0.matches(token_prompt()).count(), 1, "{case}");
        for pasted in [token, first, second, api_key(), &admin, "short"] {
            assert!(!shown.0.contains(pasted), "{case} showed pasted text");
            assert!(
                holding(&setup, pasted).is_empty(),
                "{case} kept pasted text"
            );
        }
        assert_eq!(
            after_prompt(&setup),
            (false, String::from("never_set")),
            "{case}"
        );
    }
}

/// Where the prompt saves is checked again at the save, and nothing is
/// written through or over what is not the user's own private file
/// (docs/design/worker/2_design.md §4). Each case changes the place while
/// the prompt waits: a link at the file, a link at the folder, a folder
/// open to others, a second name for the file, a folder where the file
/// belongs, and a usable sign-in that was not there when the prompt
/// asked. The pasted token is refused with the reader's code for the
/// place, or `signin_not_saved` for the sign-in that appeared; what lies
/// there stays as it is, the link's target included, and nothing holds
/// the token afterwards.
#[test]
fn the_save_writes_nothing_where_the_place_is_not_the_users_own_file() {
    use std::os::unix::fs::PermissionsExt as _;
    use support::terminal::Terminal;

    for (case, code) in [
        ("a link at the file", "signin_link"),
        ("a link at the folder", "signin_link"),
        ("a folder open to others", "signin_permissions"),
        ("a regular file at the folder", "signin_not_regular"),
        (
            "a regular file at the folder behind a root symlink",
            "signin_not_regular",
        ),
        ("a second name", "signin_not_regular"),
        ("a folder at the file's place", "signin_not_regular"),
        ("a usable sign-in", "signin_not_saved"),
    ] {
        let setup = Setup::new();
        let token = work_token();
        let folder = setup.fx.root().join("sign-in");
        let file = folder.join("claude-code");
        let outside = setup.fx.elsewhere("outside");
        support::private_dir_all(&outside);
        let target = outside.join("target");
        std::fs::write(&target, "the user's own\n").unwrap();
        make_private(&target);
        let target_time = target.metadata().unwrap().modified().unwrap();
        if case == "a second name" {
            // An empty file of the user's own: the prompt would replace it.
            save_sign_in(&setup, "");
        }

        let mut terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on --yes --json"#);
        terminal.wait_for(token_prompt());
        match case {
            "a link at the file" => {
                support::private_dir_all(&folder);
                std::os::unix::fs::symlink(&target, &file).unwrap();
            }
            "a link at the folder" => {
                support::private_dir_all(&setup.fx.root());
                std::os::unix::fs::symlink(&outside, &folder).unwrap();
            }
            "a folder open to others" => {
                support::private_dir_all(&folder);
                std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            "a regular file at the folder" => {
                support::private_dir_all(&setup.fx.root());
                std::fs::write(&folder, "not a directory\n").unwrap();
                make_private(&folder);
            }
            "a regular file at the folder behind a root symlink" => {
                let real = setup.fx.elsewhere("real-root");
                support::private_dir_all(&real);
                std::os::unix::fs::symlink(&real, setup.fx.root()).unwrap();
                let real_folder = real.join("sign-in");
                std::fs::write(&real_folder, "not a directory\n").unwrap();
                make_private(&real_folder);
            }
            "a second name" => std::fs::hard_link(&file, outside.join("second-name")).unwrap(),
            "a folder at the file's place" => support::private_dir_all(&file),
            "a usable sign-in" => {
                save_sign_in(&setup, &format!("{}\n", plain_sign_in()));
            }
            other => panic!("no such case: {other}"),
        }
        terminal.send(format!("{token}\n").as_bytes());
        let shown = terminal.finish();
        if case == "a usable sign-in" {
            assert_eq!(
                std::fs::read_to_string(&file).unwrap(),
                format!("{}\n", plain_sign_in()),
                "{case}"
            );
        }
        if case.starts_with("a regular file at the folder") {
            assert_eq!(
                std::fs::read_to_string(&folder).unwrap(),
                "not a directory\n",
                "{case}"
            );
            let error_line = shown
                .0
                .lines()
                .find(|line| line.starts_with('{'))
                .unwrap_or_default();
            let error: Value = serde_json::from_str(error_line).unwrap();
            let message = error["error"].as_str().unwrap_or_default();
            assert_eq!(error["code"], code, "{case}: {error}");
            assert!(
                message.contains("remove ")
                    && message.contains("sign-in yourself")
                    && !message.contains("claude-code")
                    && !message.contains("can be written"),
                "{case}: {error}"
            );
        }

        assert_eq!(shown.exit(), 1, "{case}: {}", shown.0);
        assert!(shown.0.contains(code), "{case}: {}", shown.0);
        // What was found and the step stand apart, so the step is said once.
        let steps = usize::from(case == "a folder open to others");
        assert_eq!(
            shown.0.matches("chmod -- ").count(),
            steps,
            "{case}: {}",
            shown.0
        );
        assert!(shown.echo_is_on(), "{case}");
        assert!(!shown.0.contains(token), "{case} showed the token");
        assert!(holding(&setup, token).is_empty(), "{case} kept the token");
        assert_eq!(
            (
                std::fs::read_to_string(&target).unwrap().as_str(),
                target.metadata().unwrap().modified().unwrap()
            ),
            ("the user's own\n", target_time),
            "{case}"
        );
        let left: Vec<_> = std::fs::read_dir(&outside)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "target" && name != "second-name")
            .collect();
        assert!(left.is_empty(), "{case} wrote {left:?} beside the target");
        assert_eq!(after_prompt(&setup).1, "never_set", "{case}");
    }
}

/// Replacing the store root with a regular file (including one named
/// `sign-in`) while the token prompt waits fails with `signin_not_saved` and
/// does not offer sign-in-folder removal.
#[test]
fn the_save_refuses_an_invalid_store_root_without_folder_removal() {
    use support::terminal::Terminal;

    for (case, root_name) in [
        ("a regular file", "store-file"),
        ("a regular file named sign-in", "sign-in"),
    ] {
        let setup = Setup::new();
        let token = work_token();
        let root = setup.fx.elsewhere(root_name);
        let line = format!(
            "SCRIBE_ROOT='{}' \"$SCRIBE\" summary on --yes --json",
            root.display()
        );
        let mut terminal = Terminal::start(&setup.fx, &line);
        terminal.wait_for(token_prompt());
        std::fs::write(&root, "not a directory\n").unwrap();
        make_private(&root);
        terminal.send(format!("{token}\n").as_bytes());
        let shown = terminal.finish();

        assert_eq!(shown.exit(), 1, "{case}: {}", shown.0);
        assert!(shown.echo_is_on(), "{case}");
        assert!(!shown.0.contains(token), "{case} showed the token");
        assert_eq!(
            std::fs::read_to_string(&root).unwrap(),
            "not a directory\n",
            "{case}"
        );
        let error_line = shown
            .0
            .lines()
            .find(|line| line.starts_with('{'))
            .unwrap_or_default();
        let error: Value = serde_json::from_str(error_line).unwrap();
        let message = error["error"].as_str().unwrap_or_default();
        assert_eq!(error["code"], "io_error", "{case}: {error}");
        assert!(
            message.contains(&root.canonicalize().unwrap().display().to_string())
                && !message.contains(&root.join("sign-in").display().to_string())
                && !message.contains("remove ")
                && !message.contains("sign-in yourself"),
            "{case}: {error}"
        );
    }
}

/// Nothing is asked where Scribe would not save: with a usable sign-in,
/// with something at the file's place that is not the user's own file,
/// and before a `summary on` that is refused for another reason, so
/// nobody pastes a token into a command that then refuses. Where the
/// place is not the user's own, the switch is set as before and a notice
/// gives the sign-in's code and the step.
#[test]
fn nothing_is_asked_where_scribe_would_not_save() {
    use std::os::unix::fs::MetadataExt as _;
    use support::terminal::Terminal;

    for (case, exit, said) in [
        ("a usable sign-in", 0, ""),
        ("a link", 0, "signin_link"),
        ("open to others", 0, "signin_permissions"),
        ("a second name", 0, "signin_not_regular"),
        ("a refused config", 1, "config_invalid"),
    ] {
        let setup = Setup::new();
        let file = setup.fx.root().join("sign-in/claude-code");
        match case {
            "a usable sign-in" => {
                save_sign_in(&setup, &format!("{}\n", work_token()));
            }
            "a refused config" => setup.fx.config("[summaries]\ndaily_limit = 0\n"),
            other => unusable_sign_in(&setup, other),
        }
        let before = file
            .symlink_metadata()
            .ok()
            .map(|meta| (meta.ino(), meta.mtime(), meta.mtime_nsec()));

        let terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on --yes --json"#);
        let shown = terminal.finish();

        assert_eq!(shown.exit(), exit, "{case}: {}", shown.0);
        assert!(!shown.0.contains(token_prompt()), "{case}: {}", shown.0);
        assert!(shown.0.contains(said), "{case}: {}", shown.0);
        let after = file
            .symlink_metadata()
            .ok()
            .map(|meta| (meta.ino(), meta.mtime(), meta.mtime_nsec()));
        assert_eq!(before, after, "{case}: the file is another one");
        if exit == 1 {
            // A refusal keeps its line in the audit log.
            assert_eq!(
                switch_audit(&setup).last().map(|line| line.2.as_str()),
                Some(said),
                "{case}"
            );
        }
        if exit == 0 && !said.is_empty() {
            assert!(
                shown.0.contains("Scribe has no usable sign-in"),
                "{case}: {}",
                shown.0
            );
        }
    }
}

/// Without a terminal nothing is asked and nothing is read from stdin
/// (STD-01 R27): a token waiting on a pipe is still there afterwards. The
/// switch is set as before, and the answer names the code and the step by
/// hand, in its notices and in its JSON.
#[test]
fn without_a_terminal_nothing_is_asked_and_stdin_is_left_unread() {
    let setup = Setup::new();
    let token = work_token();
    let out = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            r#"printf '%s\n' "$PASTED" | { "$SCRIBE" summary on --yes --json > "$HOME/answer.json" 2> "$HOME/notices"; echo "exit=$?"; cat; }"#,
        ])
        .env_clear()
        .env("HOME", setup.fx.home())
        .env("SCRIBE_ROOT", setup.fx.root())
        .env(support::SERVICE_MANAGER, setup.fx.service_manager())
        .env("SCRIBE", support::BIN)
        .env("PASTED", token)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();

    assert_eq!(text(&out.stdout), format!("exit=0\n{token}\n"));
    let answer: Value =
        serde_json::from_slice(&std::fs::read(setup.fx.home().join("answer.json")).unwrap())
            .unwrap();
    let notices = std::fs::read_to_string(setup.fx.home().join("notices")).unwrap();
    assert_eq!(answer["summaries"], "on", "{answer}");
    assert_eq!(
        (&answer["sign_in"]["state"], &answer["sign_in"]["code"]),
        (&json!("unusable"), &json!("signin_missing")),
        "{answer}"
    );
    for text in [answer["sign_in"]["fix"].as_str().unwrap(), notices.as_str()] {
        assert!(
            text.contains("`claude setup-token`") && text.contains("mode 600"),
            "{text}"
        );
    }
    assert!(!notices.contains(token_prompt()), "{notices}");
    assert!(holding(&setup, token).is_empty());
}

/// With `--json` at a terminal the prompt is on the terminal and stdout
/// stays one JSON document: it says that the sign-in was saved and where,
/// and holds nothing of the token. A token saved while the timer's job
/// cannot be loaded stays saved, and the answer says so before the
/// command fails with the timer's code.
#[test]
fn the_json_answer_says_the_sign_in_was_saved_also_when_the_timer_fails() {
    use support::terminal::Terminal;

    // On macOS a job that launchd refuses is offered again for 25 seconds,
    // which this test would wait out: the failing timer is shown on Linux.
    let cases: &[bool] = if cfg!(target_os = "macos") {
        &[false]
    } else {
        &[false, true]
    };
    for &timer_fails in cases {
        let setup = Setup::new();
        let token = work_token();
        let file = setup.fx.root().join("sign-in/claude-code");
        if timer_fails {
            setup.fx.refuse(loading_word(), 5);
        }
        let mut terminal = Terminal::start(
            &setup.fx,
            r#""$SCRIBE" summary on --yes --json > "$HOME/answer.json""#,
        );
        terminal.wait_for(token_prompt());
        terminal.send(format!("{token}\n").as_bytes());
        let shown = terminal.finish();

        assert_eq!(shown.exit(), i32::from(timer_fails), "{}", shown.0);
        assert!(!shown.0.contains(token), "the terminal showed the token");
        let printed = std::fs::read_to_string(setup.fx.home().join("answer.json")).unwrap();
        assert!(!printed.contains(token), "{printed}");
        let answer: Value = serde_json::from_str(&printed).unwrap();
        assert_eq!(
            answer["sign_in"],
            json!({
                "state": "saved", "code": null, "fix": null,
                "detail": format!("the token is saved in {}", file.display()),
            }),
            "{answer}"
        );
        assert_eq!(answer["summaries"], "on", "{answer}");
        assert!(shown.0.contains("the token is saved in"), "{}", shown.0);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("{token}\n")
        );
        if timer_fails {
            assert!(shown.0.contains("timer_not_loaded"), "{}", shown.0);
        }
    }
}

/// A token is replaced with what exists: `summary off --forget-sign-in`,
/// then `summary on`, which asks again because the file is gone
/// (docs/design/worker/2_design.md §4). The new file is another file, so
/// a pause for the old one no longer shows. What an interrupted save left
/// in the folder goes with either command, by the kit's exact name form
/// and never through a link: a link of that form and a file of another
/// name stay, and so does what the link leads to. The next command that
/// stores a text holding the new token stores the mask.
#[test]
fn a_token_is_replaced_by_forgetting_it_and_turning_summaries_on_again() {
    use std::os::unix::fs::MetadataExt as _;
    use support::terminal::Terminal;

    let setup = Setup::new();
    let old = plain_sign_in();
    let new = work_token();
    let paused = work_ready(&setup);
    let file = save_sign_in(&setup, &format!("{old}\n"));
    set_summaries(&setup, &["on"]);
    if paused {
        provider(&setup, &failing(refused_token()));
        assert_eq!(work(&setup)["code"], "signin_expired");
        assert_eq!(status(&setup)["problem"], "signin_expired");
        let step = status(&setup)["next"][0].as_str().unwrap().to_owned();
        assert!(
            step.contains("`scribe summary off --forget-sign-in`")
                && step.contains("`scribe summary on`"),
            "{step}"
        );
    }
    // The file's identity as the store names it (`Store::claude_sign_in_file`):
    // device and inode with both times. The inode alone is not enough: a
    // freed inode can be handed to the staged file the save renames into
    // place, and the store's pause still ends because the times differ.
    let old_meta = file.metadata().unwrap();
    let old_file = (
        old_meta.dev(),
        old_meta.ino(),
        old_meta.ctime(),
        old_meta.ctime_nsec(),
        old_meta.mtime(),
        old_meta.mtime_nsec(),
    );

    // What saves that never finished left behind, and what only looks so.
    let folder = file.parent().unwrap();
    let outside = setup.fx.elsewhere("outside");
    support::private_dir_all(&outside);
    let target = outside.join("target");
    std::fs::write(&target, "the user's own\n").unwrap();
    let leftover = |name: &str| {
        let path = folder.join(name);
        std::fs::write(&path, format!("{old}\n")).unwrap();
        make_private(&path);
        path
    };
    let unfinished = leftover(".cw-fs-tmp-Ab12Cd");
    let other_names = [leftover(".cw-fs-tmp-Ab12Cd7"), leftover(".cw-fs-tmp-Ab1")];
    let link = folder.join(".cw-fs-tmp-LiNk00");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let stays = |when: &str| {
        for path in &other_names {
            assert!(path.exists(), "{when}: {} is gone", path.display());
        }
        assert!(link.symlink_metadata().is_ok(), "{when}: the link is gone");
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "the user's own\n",
            "{when}"
        );
    };

    let forgot = switched(&setup, &["summary", "off", "--forget-sign-in", "--json"]);
    assert_eq!(forgot.status.code(), Some(0), "{}", text(&forgot.stderr));
    assert!(file.symlink_metadata().is_err(), "the sign-in is left");
    assert!(
        unfinished.symlink_metadata().is_err(),
        "the leftover is left"
    );
    stays("after forgetting");
    // A second leftover, for the save.
    let unfinished = leftover(".cw-fs-tmp-Zz99Yy");

    let mut terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on --yes"#);
    terminal.wait_for(token_prompt());
    terminal.send(format!("{new}\n").as_bytes());
    let shown = terminal.finish();

    assert_eq!(shown.exit(), 0, "{}", shown.0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{new}\n"));
    let new_meta = file.metadata().unwrap();
    assert_ne!(
        (
            new_meta.dev(),
            new_meta.ino(),
            new_meta.ctime(),
            new_meta.ctime_nsec(),
            new_meta.mtime(),
            new_meta.mtime_nsec(),
        ),
        old_file
    );
    assert!(
        unfinished.symlink_metadata().is_err(),
        "the leftover is left"
    );
    stays("after the save");
    assert_ne!(status(&setup)["problem"], "signin_expired");

    // The next command masks it.
    let added = setup.fx.check(
        setup
            .fx
            .cmd(&["entry", "add", "--tag", "preferences", "--author", "opus"])
            .arg(format!("the queue stays short, said key{new}")),
        Capture,
    );
    assert!(added.status.success(), "{}", text(&added.stderr));
    assert_eq!(holding(&setup, new), ["sign-in/claude-code"]);
}

/// A save that cannot write leaves what was there whole: the token is
/// refused with `signin_not_saved`, the file that was to be replaced is
/// as it was, and no temporary file with the token stays behind.
#[test]
fn a_save_that_cannot_write_leaves_the_old_file_whole() {
    use std::os::unix::fs::PermissionsExt as _;
    use support::terminal::Terminal;

    let setup = Setup::new();
    let token = work_token();
    // An empty file of the user's own, which the prompt would replace, in
    // a folder that takes no new file.
    let file = save_sign_in(&setup, "");
    let folder = file.parent().unwrap();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o500)).unwrap();

    let mut terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on --yes --json"#);
    terminal.wait_for(token_prompt());
    terminal.send(format!("{token}\n").as_bytes());
    let shown = terminal.finish();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(shown.exit(), 1, "{}", shown.0);
    assert!(shown.0.contains("signin_not_saved"), "{}", shown.0);
    assert!(
        shown
            .0
            .contains("is empty: the token you paste replaces it"),
        "{}",
        shown.0
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
    assert!(holding(&setup, token).is_empty());
    assert_eq!(after_prompt(&setup).1, "never_set");
}

/// A switch that fails after the save leaves the token saved, and the
/// error says so in one sentence before it gives its own cause
/// (docs/design/worker/2_design.md §4): the next `summary on` does not
/// ask again. Here the store's database takes no write, which nothing
/// that `summary on` reads beforehand can tell.
#[test]
fn a_switch_that_fails_after_the_save_says_that_the_token_is_saved() {
    use std::os::unix::fs::PermissionsExt as _;
    use support::terminal::Terminal;

    let setup = Setup::new();
    let token = work_token();
    let file = setup.fx.root().join("sign-in/claude-code");
    set_summaries(&setup, &["on", "off"]);
    let db = setup.fx.root().join("scribe.db");
    let lines_before = switch_audit(&setup).len();
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o400)).unwrap();

    let mut terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on --yes"#);
    terminal.wait_for(token_prompt());
    terminal.send(format!("{token}\n").as_bytes());
    let shown = terminal.finish();
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();

    assert_eq!(shown.exit(), 1, "{}", shown.0);
    assert!(
        shown.0.contains(
            "the token you pasted is saved, so `scribe summary on` will not ask for it again, \
             but summaries were not turned on"
        ),
        "{}",
        shown.0
    );
    assert!(!shown.0.contains(token), "the terminal showed the token");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        format!("{token}\n")
    );
    assert_eq!(after_prompt(&setup).1, "off");
    // The audit log has the failed command with its code, and no success.
    let audit = switch_audit(&setup);
    assert_eq!(audit.len(), lines_before + 1, "{audit:?}");
    let (command, _, code) = audit.last().unwrap();
    assert_eq!(command, "summaries on");
    assert!(!code.is_empty(), "{audit:?}");

    // The next one asks for nothing and turns summaries on.
    let terminal = Terminal::start(&setup.fx, r#""$SCRIBE" summary on --yes"#);
    let shown = terminal.finish();
    assert_eq!(shown.exit(), 0, "{}", shown.0);
    assert!(!shown.0.contains(token_prompt()), "{}", shown.0);
    assert!(shown.0.contains("claude-code\ton"), "{}", shown.0);
}

/// The prompt ends whatever signals were ignored when it began. The
/// thread that waits for a signal is woken by one after the read, and
/// macOS discards an ignored signal even while it is blocked: the command
/// must not wait for that thread for ever, with the echo off.
#[test]
fn the_prompt_ends_where_the_signal_that_wakes_its_thread_is_ignored() {
    use support::terminal::Terminal;

    let setup = Setup::new();
    let token = work_token();
    let mut terminal = Terminal::start(&setup.fx, r#"trap '' USR1; "$SCRIBE" summary on --yes"#);
    terminal.wait_for(token_prompt());
    terminal.send(format!("{token}\n").as_bytes());
    let shown = terminal.finish();

    assert_eq!(shown.exit(), 0, "{}", shown.0);
    assert!(shown.echo_is_on(), "{}", shown.0);
    assert_eq!(
        std::fs::read_to_string(setup.fx.root().join("sign-in/claude-code")).unwrap(),
        format!("{token}\n")
    );
}

/// The echo is back before the prompt lets go of the signals that end a
/// program, so one that arrives as the prompt ends finds it on. After the
/// line the prompt waits 200 ms for more input and then a short time for
/// its thread, longest where the signal that wakes the thread is ignored:
/// macOS discards it, and the thread stays for the whole 100 ms. The
/// request to end is sent into that time. Where the prompt is over by
/// then, the request ends the command as it would any, or finds it ended.
/// Either way the terminal shows what is typed afterwards.
#[test]
fn a_request_to_end_as_the_prompt_ends_finds_the_echo_on() {
    use support::terminal::Terminal;

    let setup = Setup::new();
    let token = work_token();
    let mut terminal = Terminal::start(&setup.fx, r#"trap '' USR1; "$SCRIBE" summary on --yes"#);
    terminal.wait_for(token_prompt());
    let program = terminal.program().to_string();
    terminal.send(format!("{token}\n").as_bytes());
    std::thread::sleep(std::time::Duration::from_millis(240));
    // The command may have ended already.
    let _ = std::process::Command::new("kill")
        .args(["-TERM", &program])
        .stderr(std::process::Stdio::null())
        .status();
    let shown = terminal.finish();

    assert!(shown.echo_is_on(), "{}", shown.0);
    assert!([0, 143].contains(&shown.exit()), "{}", shown.0);
    assert!(!shown.0.contains(token), "the terminal showed the token");
}

/// A signal the command ignores does not hold up the line being read:
/// sent in the 200 ms that the prompt waits after the line, it leaves the
/// command to end with nothing more typed. macOS discards an ignored
/// signal before the prompt's thread sees it. Linux gives it to the
/// thread, which restores the terminal as for any signal that could end
/// the command and then puts back what the read had in force.
///
/// A signal that comes before the line is read discards the line, as it
/// discards all typed before a signal, and the prompt waits on. Only
/// then is the token typed again, so a slow machine fails nothing here.
#[test]
fn an_ignored_signal_does_not_hold_up_the_line_being_read() {
    use support::terminal::Terminal;

    let setup = Setup::new();
    let token = work_token();
    let mut terminal = Terminal::start(&setup.fx, r#"trap '' TERM; "$SCRIBE" summary on --yes"#);
    terminal.wait_for(token_prompt());
    let program = terminal.program().to_string();
    terminal.send(format!("{token}\n").as_bytes());
    std::thread::sleep(std::time::Duration::from_millis(120));
    let _ = std::process::Command::new("kill")
        .args(["-TERM", &program])
        .stderr(std::process::Stdio::null())
        .status();
    if !terminal.ends_within(std::time::Duration::from_secs(10)) {
        terminal.send(format!("{token}\n").as_bytes());
    }
    let shown = terminal.finish();

    assert_eq!(shown.exit(), 0, "{}", shown.0.replace(token, "<the token>"));
    assert!(shown.echo_is_on());
    assert_eq!(
        std::fs::read_to_string(setup.fx.root().join("sign-in/claude-code")).unwrap(),
        format!("{token}\n")
    );
}

/// After `--forget-sign-in` no file of the user's own with the name form
/// of an interrupted save is passed over with a token in it: it is gone,
/// or the answer is `left` with `signin_not_removed` and names it. The
/// kit removes no file that is open to others or lies in a folder that
/// is, the sign-in file included, and says which mode to set. The switch
/// is off either way.
#[test]
fn forgetting_the_sign_in_leaves_no_token_in_what_a_save_left() {
    use std::os::unix::fs::PermissionsExt as _;

    for (case, gone, named) in [
        ("a private leftover", true, ""),
        ("a folder open to others", false, "chmod -- 700 "),
        (
            "a leftover open to others",
            false,
            ".cw-fs-tmp-Ab12Cd: mode 644",
        ),
        ("a folder that takes no change", false, ".cw-fs-tmp-Ab12Cd"),
    ] {
        let setup = Setup::new();
        let token = plain_sign_in();
        set_summaries(&setup, &["on"]);
        let folder = setup.fx.root().join("sign-in");
        support::private_dir_all(&folder);
        let leftover = folder.join(".cw-fs-tmp-Ab12Cd");
        std::fs::write(&leftover, format!("{token}\n")).unwrap();
        make_private(&leftover);
        let mode = |path: &std::path::Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        match case {
            "a private leftover" => {}
            "a folder open to others" => mode(&folder, 0o755),
            "a leftover open to others" => mode(&leftover, 0o644),
            "a folder that takes no change" => mode(&folder, 0o500),
            other => panic!("no such case: {other}"),
        }

        let out = switched(&setup, &["summary", "off", "--forget-sign-in", "--json"]);
        mode(&folder, 0o700);

        let said: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(said["summaries"], "off", "{case}: {said}");
        assert_eq!(
            leftover.symlink_metadata().is_err(),
            gone,
            "{case}: {said} {}",
            text(&out.stderr)
        );
        if gone {
            assert_eq!(out.status.code(), Some(0), "{case}: {}", text(&out.stderr));
            assert_eq!(said["sign_in"]["state"], "removed", "{case}: {said}");
            assert!(holding(&setup, token).is_empty(), "{case}");
        } else {
            assert_eq!(out.status.code(), Some(1), "{case}: {}", text(&out.stderr));
            assert_eq!(
                (&said["sign_in"]["state"], &said["sign_in"]["code"]),
                (&json!("left"), &json!("signin_not_removed")),
                "{case}: {said}"
            );
            let detail = said["sign_in"]["detail"].as_str().unwrap_or_default();
            let fix = said["sign_in"]["fix"].as_str().unwrap_or_default();
            assert!(detail.contains(named), "{case}: {said}");
            assert!(fix.contains("`.cw-fs-tmp-`"), "{case}: {said}");
            assert!(!said.to_string().contains(token), "{case}: {said}");
        }
    }
}

/// A failed unload takes precedence at exit. Both steps must still reach the user.
#[test]
fn off_reports_both_failures_when_the_timer_and_sign_in_are_left() {
    for json in [true, false] {
        let setup = Setup::new();
        set_summaries(&setup, &["on"]);
        setup
            .fx
            .refuse_each(&[("bootout", 5, None), ("disable", 5, None)]);
        unusable_sign_in(&setup, "a link");
        let mut args = vec!["summary", "off", "--forget-sign-in"];
        if json {
            args.push("--json");
        }
        let out = switched(&setup, &args);
        let told = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1));
        if json {
            assert!(told.contains("timer_not_unloaded"), "{told}");
            let said: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(said["timer"]["code"], "timer_not_unloaded");
            assert_eq!(said["sign_in"]["code"], "signin_not_removed");
            for part in ["timer", "sign_in"] {
                for field in ["detail", "fix"] {
                    assert!(!said[part][field].as_str().unwrap().is_empty());
                }
            }
        } else {
            assert!(told.contains("the timer's job was not unloaded"), "{told}");
            assert!(told.contains("the stand-in refuses"), "{told}");
            assert!(told.contains("nothing to do"), "{told}");
            assert!(told.contains("is a link"), "{told}");
            assert!(
                told.contains("remove ") && told.contains("yourself"),
                "{told}"
            );
        }
    }
}
