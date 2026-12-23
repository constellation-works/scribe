// Scribe's own worker (docs/design/worker/2_design.md §2, §3, §9), through
// `scribe work` and a substitute `claude` on PATH. The sign-in is invented
// and no test reaches the network or a real provider. A run is confined, so
// the substitute keeps nothing between calls: it answers from its request.

/// An invented sign-in: the shape of a token, and no account behind it.
fn work_token() -> &'static str {
    "sk-ant-oat01-invented-for-tests-0123456789abcdefghij"
}

/// The summary of the `ON` chat's one window.
fn work_answer() -> Value {
    let mut body = answer();
    body["new"][0]["starts_at"] = json!("u-1");
    body
}

/// The shell line that prints `body` as `claude --output-format json` does.
fn printed(body: &Value) -> String {
    let record = json!({
        "type": "result", "subtype": "success", "is_error": false, "result": "",
        "structured_output": body,
    });
    format!(
        "printf '%s\\n' '{}'",
        record.to_string().replace('\'', "'\\''")
    )
}

/// Put `lines` on PATH as `claude`. `$request` holds what it was sent.
fn provider(setup: &Setup, lines: &str) {
    setup
        .fx
        .fake_program("claude", &format!("#!/bin/sh\nrequest=$(cat)\n{lines}\n"));
}

/// A sign-in, and the `ON` chat recorded and due. `false`, after saying so,
/// when this machine cannot confine a run: there is nothing to run.
#[expect(clippy::print_stderr, reason = "a test that could not run says so")]
fn work_ready(setup: &Setup) -> bool {
    if !support::confines() {
        eprintln!("SKIPPED: this machine cannot confine a run (sandbox_unavailable)");
        return false;
    }
    let sign_in = setup.fx.root().join("sign-in/claude-code");
    support::private_dir_all(sign_in.parent().unwrap());
    std::fs::write(&sign_in, format!("{}\n", work_token())).unwrap();
    make_private(&sign_in);
    support::private_dir_all(&setup.fx.elsewhere("tmp"));
    setup.scribe("/scribe on");
    true
}

/// `scribe work --json`, not yet started.
fn work_command(setup: &Setup) -> std::process::Command {
    let mut command = setup.fx.cmd(&["work", "--json"]);
    command
        .env("PATH", &setup.path)
        .env("TMPDIR", setup.fx.elsewhere("tmp"));
    command
}

/// What one worker reports.
fn work(setup: &Setup) -> Value {
    let out = work_command(setup).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The calls counted so far, over every day.
fn calls_counted(setup: &Setup) -> i64 {
    let db = setup.fx.root().join("scribe.db");
    if !db.exists() {
        return 0;
    }
    rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .query_row(
            "SELECT coalesce(sum(calls), 0) FROM summary_calls",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0)
}

/// What a record says, without when it was written.
fn said(setup: &Setup) -> Value {
    let mut record = setup.record(ON).expect("the ON record");
    for key in ["created", "updated", "on_since"] {
        record.as_object_mut().unwrap().remove(key);
    }
    record
}

/// Wait until a worker has counted `calls` calls: it is then in, or past,
/// that call.
fn wait_for_calls(setup: &Setup, calls: i64) {
    let started = std::time::Instant::now();
    while calls_counted(setup) < calls {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "no worker counted call {calls}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// A provider that marks its process with `marker` and does not answer.
fn silent_provider(setup: &Setup, marker: &str) {
    provider(
        setup,
        &format!("exec /bin/sh -c 'sleep 60; :' {marker} >/dev/null 2>&1"),
    );
}

/// Whether a process marked `marker` is still alive.
fn alive(marker: &str) -> bool {
    let found = std::process::Command::new("pgrep")
        .args(["-f", marker])
        .output()
        .unwrap();
    !text(&found.stdout).trim().is_empty()
}

/// End the processes marked `marker`, which a killed worker left behind.
fn end_marked(marker: &str) {
    let _ = std::process::Command::new("pkill")
        .args(["-9", "-f", marker])
        .status();
}

#[test]
fn a_due_chat_gets_the_summary_the_orbit_pass_would_store() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    provider(&setup, &printed(&work_answer()));

    let report = work(&setup);

    assert_eq!(
        report,
        json!({
            "provider": "claude-code", "status": "done", "code": null, "detail": null,
            "windows": 1, "written": 1, "failed": 0, "calls": 1, "calls_today": 1,
            "waiting": 0,
        })
    );
    // The same answer through Orbit's plugin, in a store whose switch was
    // never set, gives the same record.
    let twin = Setup::new();
    twin.scribe("/scribe on");
    let config = pass::claude_config(&twin.fx);
    let passed = pass::run(
        |step, input| pass::plugin_step(&twin.fx, &[], step, input, &config),
        json!({}),
        |_, _| Ok(work_answer()),
    )
    .unwrap();
    assert_eq!(passed["passes"][0]["result"], "written", "{passed}");
    assert_eq!(said(&setup), said(&twin));
    assert_eq!(said(&setup)["title"], "Defining crew levels");
    // Nothing is due any more: the next worker makes no call.
    let again = work(&setup);
    assert_eq!(
        (&again["windows"], &again["calls"]),
        (&json!(0), &json!(0)),
        "{again}"
    );
    assert_eq!(calls_counted(&setup), 1);
}

/// No call starts unless the switch is on. A switch that was never set
/// leaves Orbit's plugin its work; one that is off gives it none.
#[test]
fn a_worker_makes_no_call_unless_summaries_are_on() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    provider(&setup, &printed(&work_answer()));
    let idle = json!({
        "provider": "claude-code", "status": "off", "code": null, "detail": null,
        "windows": 0, "written": 0, "failed": 0, "calls": 0, "calls_today": 0, "waiting": 0,
    });

    // Never set is not off: Orbit's plugin may still be summarising.
    let mut never_set = idle.clone();
    never_set["status"] = json!("never_set");
    let unset = work(&setup);
    assert!(
        unset["detail"].as_str().unwrap().contains("Orbit's plugin"),
        "{unset}"
    );
    never_set["detail"] = unset["detail"].clone();
    assert_eq!(unset, never_set);
    let prepared = plugin_pass(&setup, "prepare", json!({}));
    assert_eq!(prepared["needs_model"], true, "{prepared}");

    set_summaries(&setup, &["on", "off"]);
    assert_eq!(work(&setup), idle, "off");
    let prepared = plugin_pass(&setup, "prepare", json!({}));
    assert_eq!(
        (&prepared["done"], &prepared["needs_model"]),
        (&json!(true), &json!(false)),
        "{prepared}"
    );
    assert_eq!(calls_counted(&setup), 0);
    assert!(setup.record(ON).is_none());

    // A provider with no run of Scribe's own gets no worker at all.
    set_summaries(&setup, &["on"]);
    let mut other = work_command(&setup);
    let refused = other.args(["--provider", "codex"]).output().unwrap();
    assert_eq!(refused.status.code(), Some(2), "{}", text(&refused.stderr));
    assert!(
        text(&refused.stderr).contains("not available for codex"),
        "{}",
        text(&refused.stderr)
    );
    assert_eq!(calls_counted(&setup), 0);
}

/// While one worker is in a call a second one ends at once, having counted
/// and called nothing. The window is summarised once.
#[test]
fn two_workers_never_run_together() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    provider(&setup, &format!("sleep 3\n{}", printed(&work_answer())));
    let first = work_command(&setup)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    wait_for_calls(&setup, 1);

    let second = work(&setup);

    assert_eq!(second["status"], "busy", "{second}");
    assert_eq!(
        (&second["calls"], &second["windows"]),
        (&json!(0), &json!(0))
    );
    let holder = second["detail"].as_str().unwrap();
    assert!(
        holder.contains(&first.id().to_string()) && holder.contains("scribe work"),
        "{holder}"
    );
    let first = first.wait_with_output().unwrap();
    assert!(first.status.success(), "{}", text(&first.stderr));
    let report: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(
        (&report["status"], &report["written"], &report["calls"]),
        (&json!("done"), &json!(1), &json!(1)),
        "{report}"
    );
    assert_eq!(calls_counted(&setup), 1);
    assert_eq!(setup.record(ON).unwrap()["passes"], 1);
}

/// A worker killed outright during a call holds nothing afterwards: the
/// next one starts, runs the same window, and the lost call stays counted.
#[test]
fn a_killed_worker_loses_only_its_call() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    let marker = format!("scribe-lost-call-{}", std::process::id());
    silent_provider(&setup, &marker);
    let mut worker = work_command(&setup)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    wait_for_calls(&setup, 1);

    worker.kill().unwrap();
    worker.wait().unwrap();
    // Its provider may run on without it; that process is not the test's.
    end_marked(&marker);

    assert!(setup.record(ON).is_none());
    assert_eq!(setup.control()["retry_after"], Value::Null);
    provider(&setup, &printed(&work_answer()));
    let next = work(&setup);
    assert_eq!(
        (
            &next["status"],
            &next["written"],
            &next["calls"],
            &next["calls_today"]
        ),
        (&json!("done"), &json!(1), &json!(1), &json!(2)),
        "{next}"
    );
    assert_eq!(setup.record(ON).unwrap()["scribed_through"], "a-1");
}

/// Turning summaries off stops a call in progress: the worker says why,
/// stops its provider and ends by the stop signal, which reaches no parent
/// and no shell. The call stays counted, nothing is stored for it, and
/// after an on the next worker runs the same window.
#[test]
fn summaries_off_stops_a_call_in_progress() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    let marker = format!("scribe-stopped-call-{}", std::process::id());
    silent_provider(&setup, &marker);
    // A shell starts the worker and goes on after it, as a scheduler's would.
    let inner = work_command(&setup);
    let mut shell = std::process::Command::new("/bin/sh");
    shell
        .args(["-c", "\"$@\"; echo \"after:$?\"", "sh"])
        .arg(inner.get_program())
        .args(inner.get_args())
        .env_clear()
        .envs(
            inner
                .get_envs()
                .filter_map(|(name, value)| value.map(|value| (name, value))),
        )
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let shell = shell.spawn().unwrap();
    wait_for_calls(&setup, 1);
    let started = std::time::Instant::now();

    set_summaries(&setup, &["off"]);

    let out = shell.wait_with_output().unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    // The shell outlived the signal and saw the worker end by it (128 + 15).
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "after:143\n");
    assert!(
        text(&out.stderr).contains("scribe work: summaries for claude-code changed during a call"),
        "{}",
        text(&out.stderr)
    );
    assert!(!alive(&marker), "the provider outlived the worker");
    // Counted, and nothing stored: no record and no backoff.
    assert_eq!(calls_counted(&setup), 1);
    assert!(setup.record(ON).is_none());
    assert_eq!(setup.control()["retry_after"], Value::Null);

    set_summaries(&setup, &["on"]);
    provider(&setup, &printed(&work_answer()));
    let next = work(&setup);
    assert_eq!(
        (&next["written"], &next["calls_today"]),
        (&json!(1), &json!(2)),
        "{next}"
    );
}

/// A refused answer gets one correction. A corrected answer is stored; a
/// second refusal backs the chat off, and the next worker leaves it alone.
#[test]
fn a_refused_answer_gets_one_correction_then_the_chat_backs_off() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    // An answer no repair can mend: it has no summary.
    let mut refused = work_answer();
    refused["summary"] = json!("");
    provider(&setup, &printed(&refused));

    let report = work(&setup);

    assert_eq!(
        (
            &report["windows"],
            &report["calls"],
            &report["written"],
            &report["failed"]
        ),
        (&json!(1), &json!(2), &json!(0), &json!(1)),
        "{report}"
    );
    assert!(setup.record(ON).is_none());
    assert_ne!(setup.control()["retry_after"], Value::Null);
    let waiting = work(&setup);
    assert_eq!(waiting["calls"], 0, "{waiting}");

    // The correction names the refusal; an answer to it is stored.
    setup.expire_retry();
    provider(
        &setup,
        &format!(
            "case \"$request\" in\n*'\"correction\":\"'*) {} ;;\n*) {} ;;\nesac",
            printed(&work_answer()),
            printed(&refused)
        ),
    );
    let corrected = work(&setup);
    assert_eq!(
        (
            &corrected["calls"],
            &corrected["written"],
            &corrected["failed"]
        ),
        (&json!(2), &json!(1), &json!(0)),
        "{corrected}"
    );
    assert_eq!(setup.record(ON).unwrap()["title"], "Defining crew levels");
}

/// A sign-in the provider refuses ends the worker at once: the call is
/// counted, the chat does not back off, and nothing the provider wrote is
/// printed or stored. Any other failure is the window's: the chat backs
/// off, again without the provider's words.
#[test]
fn a_refused_sign_in_ends_the_worker_and_another_failure_backs_off() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    let record = |error: &str| {
        format!(
            "echo '{}'\necho 'PROVIDER-WORDS on stderr' >&2\nexit 1",
            json!({"is_error": true, "api_error": error, "result": "PROVIDER-WORDS in the record"})
        )
    };
    provider(&setup, &record("no_credential"));

    let out = work_command(&setup).output().unwrap();

    assert!(out.status.success(), "{}", text(&out.stderr));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        (&report["code"], &report["calls"], &report["failed"]),
        (&json!("signin_expired"), &json!(1), &json!(0)),
        "{report}"
    );
    assert_eq!(setup.control()["retry_after"], Value::Null);

    // The same for a token the provider itself refuses: HTTP 401, an
    // authentication error.
    provider(
        &setup,
        &format!(
            "echo '{}'\necho 'PROVIDER-WORDS on stderr' >&2\nexit 1",
            json!({
                "is_error": true, "api_error_status": 401,
                "api_error_type": "authentication_error",
                "result": "PROVIDER-WORDS in the record",
            })
        ),
    );
    let refused = work_command(&setup).output().unwrap();
    let report: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(
        (&report["code"], &report["calls"], &report["failed"]),
        (&json!("signin_expired"), &json!(1), &json!(0)),
        "{report}"
    );
    assert_eq!(setup.control()["retry_after"], Value::Null);
    assert!(
        !format!("{}{}", text(&refused.stdout), text(&refused.stderr)).contains("PROVIDER-WORDS"),
        "{}",
        text(&refused.stderr)
    );

    provider(&setup, &record("overloaded"));
    let failed = work_command(&setup).output().unwrap();
    let report: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(
        (&report["code"], &report["calls"], &report["failed"]),
        (&Value::Null, &json!(1), &json!(1)),
        "{report}"
    );
    assert_ne!(setup.control()["retry_after"], Value::Null);
    let everything = format!(
        "{}{}{}{}{}{}",
        text(&out.stdout),
        text(&out.stderr),
        text(&failed.stdout),
        text(&failed.stderr),
        setup.control(),
        support::audit_text(&setup.fx.root())
    );
    assert!(!everything.contains("PROVIDER-WORDS"), "{everything}");
    assert!(!everything.contains(work_token()), "{everything}");
}
