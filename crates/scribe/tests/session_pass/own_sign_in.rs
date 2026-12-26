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
        assert_eq!(found["sign_in"]["code"], code, "{case}: {found}");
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

/// `scribe summaries off --forget-sign-in` deletes Scribe's own sign-in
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

    let (code, said, _) = off(&["summaries", "off", "--json"]);
    assert_eq!((code, &said["sign_in"]), (Some(0), &Value::Null), "{said}");
    assert!(file.exists(), "off alone deleted the sign-in");

    // Scribe keeps no sign-in for another provider, and says that: not
    // that it holds none, while Claude Code's lies there.
    let (code, said, told) = off(&[
        "summaries",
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
    let (code, said, told) = off(&["summaries", "off", "--forget-sign-in", "--json"]);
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
    let (code, said, told) = off(&["summaries", "off", "--forget-sign-in", "--json"]);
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

        let out = switched(&setup, &["summaries", "off", "--forget-sign-in", "--json"]);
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
