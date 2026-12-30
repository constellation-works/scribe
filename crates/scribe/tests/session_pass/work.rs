// Scribe's own worker (docs/design/worker/2_design.md §2, §3, §9), through
// `scribe summary run` and a substitute `claude` on PATH. The sign-in is invented
// and no test reaches the network or a real provider. A run is confined, so
// the substitute keeps nothing between calls: it answers from its request.

/// The seven places of a window's request that the store fills from other
/// chats, each as the made-up word a chat puts there: its record's title,
/// summary, topic and term, an idea a pass wrote as an entry, a preference
/// waiting as a candidate, and an open `now` item.
fn places() -> [&'static str; 7] {
    ["title", "summary", "topic", "term", "idea", "pref", "now"]
}

/// An opt-in tag whose ideas a pass writes itself, as entries.
fn work_idea_tag() -> &'static str {
    r#"[tags.idea]
action = true
description = "a future consideration worth revisiting"
[tags.idea.capture]
from = "user"
route = "write"
triggers = ["what if we"]
criteria = "The user proposes something that could be built, changed or tried."
not = "A direction to act now; a preference; a question of fact."
"#
}

/// An invented sign-in: the shape of a token, and no account behind it.
fn work_token() -> &'static str {
    "sk-ant-oat01-invented-for-tests-0123456789abcdefghij"
}

/// An invented line in the form of an API key, which is no sign-in.
fn api_key() -> &'static str {
    "sk-ant-api03-invented-for-tests-0123456789abcdefghij"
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
///
/// Nobody writes the profile, so a worker makes the calls of its windows
/// and no other. The tests of the weekly profile choose otherwise.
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
    // A `/scribe` line saves what was typed before it, so switching on over
    // the seeded transcript would save its message here and leave a
    // worker's catch-up with nothing. Switch on over an empty transcript
    // and put the seeded one back: the chat is on, its message unsaved,
    // as these tests had it.
    let seeded = std::fs::read(setup.transcript(ON)).unwrap_or_default();
    setup.write(ON, &[]);
    setup.scribe("/scribe on");
    std::fs::write(setup.transcript(ON), &seeded).unwrap();
    make_private(&setup.transcript(ON));
    profile_writer(setup, "none");
    true
}

/// `scribe summary profile --writer <writer>`.
fn profile_writer(setup: &Setup, writer: &str) {
    let out = switched(setup, &["summary", "profile", "--writer", writer]);
    assert!(out.status.success(), "{}", text(&out.stderr));
}

/// `scribe summary run --json`, not yet started.
fn work_command(setup: &Setup) -> std::process::Command {
    let mut command = setup.fx.cmd(&["summary", "run", "--json"]);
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

/// Wait until the provider marked `marker` runs: the call is under way, in
/// its working folder.
fn wait_for_provider(marker: &str) {
    let started = std::time::Instant::now();
    while !alive(marker) {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "no provider marked {marker} started"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// End the processes marked `marker`, which a killed worker left behind.
fn end_marked(marker: &str) {
    let _ = std::process::Command::new("pkill")
        .args(["-9", "-f", marker])
        .status();
}

/// The working folders in the temporary folder the workers of `setup` use.
fn working_folders(setup: &Setup) -> Vec<std::path::PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(setup.fx.elsewhere("tmp"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("scribe-run-")
        })
        .collect();
    found.sort();
    found
}

/// The store's records of working folders that were not removed.
fn working_folder_records(setup: &Setup) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(setup.fx.root().join("runs")) else {
        return Vec::new();
    };
    entries.map(|entry| entry.unwrap().path()).collect()
}

/// Make every working folder on record as old as one made last year: older
/// than a worker's 30-minute limit, which no test can wait for.
fn age_working_folders(setup: &Setup) {
    for record in working_folder_records(setup) {
        let mut run: Value = serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
        run["made"] = json!("2025-12-24T00:00:00Z");
        std::fs::write(&record, run.to_string()).unwrap();
    }
}

/// The one working folder of a worker in a call, or of one that was
/// killed: on record, and its owner's alone.
fn left_working_folder(setup: &Setup) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let left = working_folders(setup);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(working_folder_records(setup).len(), 1);
    let mode = std::fs::symlink_metadata(&left[0])
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o700, "{mode:o}");
    left[0].clone()
}

/// A later worker removes the folder `left` and its record, and not before
/// the folder is older than a worker's limit: until then a provider that
/// outlived its worker may still be in it.
fn a_later_worker_removes(setup: &Setup, left: &std::path::Path) {
    assert!(left.is_dir(), "the next worker removed a young folder");
    age_working_folders(setup);
    work(setup);
    assert!(!left.exists(), "the folder outlived the next worker");
    assert_eq!(working_folders(setup), Vec::<std::path::PathBuf>::new());
    assert_eq!(
        working_folder_records(setup),
        Vec::<std::path::PathBuf>::new()
    );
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
            "waiting": 0, "caught_up": {"chats": 1, "messages": 1, "failed": 0},
            "profile": null,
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
        "caught_up": null, "profile": null,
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
        holder.contains(&first.id().to_string()) && holder.contains("scribe summary run"),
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
/// The working folder it could not remove is removed by a later worker.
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
    wait_for_provider(&marker);

    worker.kill().unwrap();
    worker.wait().unwrap();
    // Its provider may run on without it; that process is not the test's.
    end_marked(&marker);
    let left = left_working_folder(&setup);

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
    a_later_worker_removes(&setup, &left);
}

/// Turning summaries off stops a call in progress: the worker says why,
/// stops its provider and ends by the stop signal, which reaches no parent
/// and no shell. The call stays counted, nothing is stored for it, and
/// after an on the next worker runs the same window. The working folder is
/// its owner's alone though the worker began with no umask at all. The
/// off waits for the worker to end and removes the folder and its record
/// itself: with summaries off no later worker would.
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
        .args(["-c", "umask 000; \"$@\"; echo \"after:$?\"", "sh"])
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
    wait_for_provider(&marker);
    let left = left_working_folder(&setup);
    let started = std::time::Instant::now();

    let off = switched(&setup, &["summary", "off"]);

    assert!(off.status.success(), "{}", text(&off.stderr));
    assert!(
        !text(&off.stderr).contains("is left"),
        "{}",
        text(&off.stderr)
    );
    assert!(!left.exists(), "the folder outlived the off");
    assert_eq!(working_folders(&setup), Vec::<std::path::PathBuf>::new());
    assert_eq!(
        working_folder_records(&setup),
        Vec::<std::path::PathBuf>::new()
    );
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
        text(&out.stderr)
            .contains("scribe summary run: summaries for claude-code changed during a call"),
        "{}",
        text(&out.stderr)
    );
    assert!(!alive(&marker), "the provider outlived the worker");
    // Counted, and nothing stored: no record and no backoff.
    assert_eq!(calls_counted(&setup), 1);
    assert!(setup.record(ON).is_none());
    assert_eq!(setup.control()["retry_after"], Value::Null);

    set_summaries(&setup, &["on"]);
    // A worker that its own signal ended printed no report and kept no
    // end: status knows of none.
    assert_eq!(status(&setup)["worker"]["last_end"], Value::Null);
    provider(&setup, &printed(&work_answer()));
    let next = work(&setup);
    assert_eq!(
        (&next["written"], &next["calls_today"]),
        (&json!(1), &json!(2)),
        "{next}"
    );
    let kept = status(&setup);
    assert_eq!(kept["worker"]["last_end"]["code"], Value::Null, "{kept}");
    assert!(kept["worker"]["last_end"]["since"].is_string(), "{kept}");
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

/// Save `token` as Scribe's sign-in in place of the one there, as the fix
/// says: remove the file and save a token there again.
fn new_sign_in(setup: &Setup, token: &str) {
    let sign_in = setup.fx.root().join("sign-in/claude-code");
    std::fs::remove_file(&sign_in).unwrap();
    std::fs::write(&sign_in, format!("{token}\n")).unwrap();
    make_private(&sign_in);
}

/// The shell lines of a provider that fails with `record`, and with words
/// of its own that no worker may print or store.
fn failing(mut record: Value) -> String {
    record["is_error"] = json!(true);
    record["result"] = json!("PROVIDER-WORDS in the record");
    format!("echo '{record}'\necho 'PROVIDER-WORDS on stderr' >&2\nexit 1")
}

/// The provider's answer when it is given no sign-in.
fn no_credential() -> Value {
    json!({"api_error": "no_credential"})
}

/// The provider's answer when it refuses the sign-in it was given.
fn refused_token() -> Value {
    json!({"api_error_status": 401, "api_error_type": "authentication_error"})
}

/// Whether the store holds a refused sign-in.
fn refusal_on_record(setup: &Setup) -> bool {
    let db = setup.fx.root().join("scribe.db");
    rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM summary_refusals)",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// Everything Scribe keeps under its root, the sign-in file itself left
/// out, with the audit log: where a token or a provider's words must
/// never be.
fn kept(setup: &Setup) -> String {
    let root = setup.fx.root();
    let mut all = String::new();
    for (path, bytes, _) in support::snapshot(&root) {
        if path != root.join("sign-in/claude-code") {
            all.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    // The shared-memory index is not in a snapshot.
    let shm = root.join("scribe.db-shm");
    if shm.exists() {
        all.push_str(&String::from_utf8_lossy(&std::fs::read(shm).unwrap()));
    }
    all
}

/// The first refusal pauses the provider: no later worker makes a call
/// with the refused sign-in, however often it runs, each a process of its
/// own. The brief and `scribe status` say `signin_expired` with the step
/// that fixes it, by reading only. Anything that makes the file another
/// one ends the pause without a call or a command: rewriting it in place,
/// touching it, and replacing it by a rename. A sign-in refused again
/// brings the pause back. Nothing of the token is kept.
#[test]
fn a_refused_sign_in_pauses_the_provider_until_the_file_is_replaced() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    let path = setup.fx.root().join("sign-in/claude-code");
    let path = path.to_str().unwrap();
    provider(&setup, &failing(refused_token()));

    let refused = work_command(&setup).output().unwrap();

    assert!(refused.status.success(), "{}", text(&refused.stderr));
    let report: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(
        (&report["code"], &report["calls"], &report["failed"]),
        (&json!("signin_expired"), &json!(1), &json!(0)),
        "{report}"
    );
    // The chat does not back off: the cause is not the chat's.
    assert_eq!(setup.control()["retry_after"], Value::Null);

    // A provider that would answer now is not asked.
    provider(&setup, &printed(&work_answer()));
    let mut outputs = format!("{}{}", text(&refused.stdout), text(&refused.stderr));
    for _ in 0..2 {
        let paused = work_command(&setup).output().unwrap();
        assert!(paused.status.success(), "{}", text(&paused.stderr));
        let report: Value = serde_json::from_slice(&paused.stdout).unwrap();
        let detail = report["detail"].as_str().unwrap_or_default().to_owned();
        assert!(
            detail.contains(path) && detail.contains("`claude setup-token`"),
            "{report}"
        );
        assert_eq!(
            report,
            json!({
                "provider": "claude-code", "status": "done", "code": "signin_expired",
                "detail": detail, "windows": 0, "written": 0, "failed": 0, "calls": 0,
                "calls_today": 1, "waiting": 1, "caught_up": null, "profile": null,
            })
        );
        outputs.push_str(&text(&paused.stdout));
        outputs.push_str(&text(&paused.stderr));
    }
    assert_eq!(calls_counted(&setup), 1);
    assert!(setup.record(ON).is_none());

    // The brief and the status tell it, and write nothing to do so.
    let before = support::snapshot(&setup.fx.root());
    let (line, shown) = (brief(&setup), status(&setup));
    let plain = text(&setup.run(&["status"], b"").stdout);
    assert!(
        support::snapshot(&setup.fx.root()) == before,
        "a read wrote to the store"
    );
    assert!(
        line.contains("Scribe summaries are paused (signin_expired)")
            && line.contains(path)
            && line.contains("`claude setup-token`"),
        "{line}"
    );
    assert_eq!(shown["problem"], "signin_expired", "{shown}");
    let next = shown["next"][0].as_str().unwrap_or_default();
    assert!(
        next.contains(path) && next.contains("`claude setup-token`"),
        "{shown}"
    );
    let other = shown["next"][1].as_str().unwrap_or_default();
    assert!(
        other.contains("`scribe status --check`") && other.contains("scribe summary on"),
        "{shown}"
    );
    assert_eq!(shown["next"].as_array().map(Vec::len), Some(2), "{shown}");
    assert!(plain.contains("paused (signin_expired)"), "{plain}");
    outputs.push_str(&format!("{line}{shown}{plain}"));

    // Rewriting the same file in place ends the pause as well: the next
    // worker calls once, is refused, and the pause is back.
    provider(&setup, &failing(no_credential()));
    std::fs::write(path, format!("{}\n", work_token())).unwrap();
    assert_eq!(status(&setup)["problem"], Value::Null);
    let again = work(&setup);
    assert_eq!(
        (&again["code"], &again["calls"]),
        (&json!("signin_expired"), &json!(1)),
        "{again}"
    );
    assert_eq!(status(&setup)["problem"], "signin_expired");
    assert_eq!(work(&setup)["calls"], 0);
    assert_eq!(calls_counted(&setup), 2);

    // So does a touch, which changes nothing in the file.
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(std::time::SystemTime::now())
        .unwrap();
    assert_eq!(status(&setup)["problem"], Value::Null);
    assert_eq!(work(&setup)["calls"], 1);
    assert_eq!(status(&setup)["problem"], "signin_expired");
    assert_eq!(work(&setup)["calls"], 0);
    assert_eq!(calls_counted(&setup), 3);

    // Nothing of the token, and nothing the provider wrote, is kept or
    // printed.
    outputs.push_str(&kept(&setup));
    assert!(!outputs.contains("PROVIDER-WORDS"), "{outputs}");
    assert!(!outputs.contains(work_token()), "{outputs}");
    assert!(!outputs.contains(&work_token()[..16]), "{outputs}");

    // The fix: a new sign-in in place of the old one, here by a rename
    // over it. No command is needed, and the brief and the status stop
    // telling of it at once.
    let renewed = "sk-ant-oat01-a-second-invented-one-zyxwvutsrqponmlk";
    let beside = format!("{path}.new");
    std::fs::write(&beside, format!("{renewed}\n")).unwrap();
    make_private(std::path::Path::new(&beside));
    std::fs::rename(&beside, path).unwrap();
    provider(&setup, &printed(&work_answer()));
    let (line, shown) = (brief(&setup), status(&setup));
    assert!(!line.contains("signin_expired"), "{line}");
    assert_eq!(shown["problem"], Value::Null, "{shown}");
    let report = work(&setup);
    assert_eq!(
        (&report["code"], &report["calls"], &report["written"]),
        (&Value::Null, &json!(1), &json!(1)),
        "{report}"
    );
    assert!(!refusal_on_record(&setup));
    assert!(!kept(&setup).contains(renewed));
}

/// Each exact form of a refused sign-in pauses the provider. Any other
/// failure is the window's: the chat backs off as before, and the provider
/// is not paused.
#[test]
fn either_form_of_a_refusal_pauses_and_another_failure_backs_off() {
    for form in [no_credential(), refused_token()] {
        let setup = Setup::new();
        if !work_ready(&setup) {
            return;
        }
        set_summaries(&setup, &["on"]);
        provider(&setup, &failing(form.clone()));
        let report = work(&setup);
        assert_eq!(
            (&report["code"], &report["calls"], &report["failed"]),
            (&json!("signin_expired"), &json!(1), &json!(0)),
            "{form}: {report}"
        );
        assert_eq!(setup.control()["retry_after"], Value::Null, "{form}");
        assert_eq!(status(&setup)["problem"], "signin_expired", "{form}");
        provider(&setup, &printed(&work_answer()));
        let report = work(&setup);
        assert_eq!(
            (&report["code"], &report["calls"]),
            (&json!("signin_expired"), &json!(0)),
            "{form}: {report}"
        );
    }

    // A refused permission, a busy provider and a failure of another kind
    // are not a refused sign-in.
    for other in [
        json!({"api_error": "overloaded"}),
        json!({"api_error_status": 401, "api_error_type": "permission_error"}),
        json!({"api_error_status": 403, "api_error_type": "authentication_error"}),
        json!({"api_error_status": 529, "api_error_type": "overloaded_error"}),
    ] {
        let setup = Setup::new();
        if !work_ready(&setup) {
            return;
        }
        set_summaries(&setup, &["on"]);
        provider(&setup, &failing(other.clone()));
        let failed = work_command(&setup).output().unwrap();
        let report: Value = serde_json::from_slice(&failed.stdout).unwrap();
        assert_eq!(
            (&report["code"], &report["calls"], &report["failed"]),
            (&Value::Null, &json!(1), &json!(1)),
            "{other}: {report}"
        );
        assert_ne!(setup.control()["retry_after"], Value::Null, "{other}");
        assert!(!refusal_on_record(&setup), "{other}");
        assert_ne!(status(&setup)["problem"], "signin_expired", "{other}");
        assert!(!brief(&setup).contains("signin_expired"), "{other}");
        let everything = format!(
            "{}{}{}{}",
            text(&failed.stdout),
            text(&failed.stderr),
            setup.control(),
            kept(&setup)
        );
        assert!(!everything.contains("PROVIDER-WORDS"), "{everything}");
        assert!(!everything.contains(work_token()), "{everything}");
    }
}

/// A chat switched on before whatever the caller switches on next, whose
/// one typed message is `said`. Returns its id; its message is `e-<number>`.
fn earlier_chat(setup: &Setup, number: usize, said: &str) -> String {
    let id = format!("00000000-0000-4000-8000-{number:012}");
    setup.write(&id, &[line("user", &format!("e-{number}"), said)]);
    let reason = setup.scribe_in(&id, "/scribe on");
    assert!(reason.contains("on"), "{reason}");
    id
}

/// The summary of the one window of [`earlier_chat`] `number`.
fn earlier_answer(number: usize) -> Value {
    let mut body = answer();
    body["new"][0]["starts_at"] = json!(format!("e-{number}"));
    body
}

/// The shell lines of a provider that does `then` for a request that holds
/// `words`, and `otherwise` for any other.
fn when(words: &str, then: &str, otherwise: &str) -> String {
    format!("case \"$request\" in\n*'{words}'*)\n{then}\n;;\n*)\n{otherwise}\n;;\nesac")
}

/// The failed pass each chat has on record: its chat and its stored code.
fn failures_kept(setup: &Setup) -> Vec<(String, String)> {
    scribe_core::Store::open(setup.fx.root())
        .read()
        .sessions()
        .pass_failures()
        .unwrap()
        .into_iter()
        .map(|(chat, failure)| (chat.to_string(), failure.code))
        .collect()
}

/// A window whose call fails backs its chat off under the code the pass
/// records, and the worker goes on to the next chat (§3): a provider that
/// ends without an answer is `model_failed`, an answer without the fields
/// asked for `model_malformed`. The chat behind it is summarised by the
/// same worker.
#[test]
fn a_failed_window_keeps_its_code_and_the_worker_goes_on_to_the_next_chat() {
    let ends = String::from("echo 'PROVIDER-WORDS on stderr' >&2\nexit 3");
    let lacks_fields = printed(&json!({"title": "An answer with one field"}));
    for (code, fails) in [("model_failed", ends), ("model_malformed", lacks_fields)] {
        let setup = Setup::new();
        let first = earlier_chat(&setup, 1, "Words of the first chat.");
        if !work_ready(&setup) {
            return;
        }
        set_summaries(&setup, &["on"]);
        provider(
            &setup,
            &when("Words of the first chat.", &fails, &printed(&work_answer())),
        );

        let report = work(&setup);

        assert_eq!(
            (
                &report["code"],
                &report["windows"],
                &report["calls"],
                &report["written"],
                &report["failed"]
            ),
            (&Value::Null, &json!(2), &json!(2), &json!(1), &json!(1)),
            "{code}: {report}"
        );
        assert_eq!(
            failures_kept(&setup),
            [(first.clone(), code.to_owned())],
            "{code}"
        );
        let switch = setup.switch_of(&first);
        assert_eq!(
            (&switch["due"], &switch["consecutive_failures"]),
            (&json!(true), &json!(1)),
            "{code}: {switch}"
        );
        assert!(switch["retry_after"].is_string(), "{code}: {switch}");
        assert_eq!(setup.record(ON).unwrap()["title"], "Defining crew levels");
        assert_eq!(setup.control()["retry_after"], Value::Null, "{code}");
    }
}

/// A provider that ends a call without an answer may be busy, out of its
/// plan or refusing a flag, which is no chat's own (§3). The first such
/// call backs its chat off as any failed window does. The second in a row
/// ends the worker under `provider_failing`: its chat does not back off,
/// and the chats behind it are not called for. `scribe status` names the
/// end and the check as its step, and nothing the provider wrote is
/// printed or stored. The next worker, with a provider that answers,
/// summarises the chats that did not back off.
#[test]
fn the_second_call_in_a_row_that_the_provider_ends_ends_the_worker() {
    let setup = Setup::new();
    let first = earlier_chat(&setup, 1, "Words of the first chat.");
    let second = earlier_chat(&setup, 2, "Words of the second chat.");
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    let busy = json!({"api_error_status": 529, "api_error_type": "overloaded_error"});
    provider(&setup, &failing(busy));

    let out = work_command(&setup).output().unwrap();

    assert!(out.status.success(), "{}", text(&out.stderr));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        (
            &report["code"],
            &report["windows"],
            &report["calls"],
            &report["written"],
            &report["failed"]
        ),
        (
            &json!("provider_failing"),
            &json!(2),
            &json!(2),
            &json!(0),
            &json!(1)
        ),
        "{report}"
    );
    let detail = report["detail"].as_str().unwrap();
    assert!(detail.contains("2 calls in a row"), "{detail}");
    assert_eq!(calls_counted(&setup), 2);
    // One chat has backed off, not two.
    assert_eq!(
        failures_kept(&setup),
        [(first.clone(), String::from("model_failed"))]
    );
    assert!(setup.switch_of(&first)["retry_after"].is_string());
    for left in [second.as_str(), ON] {
        let switch = setup.switch_of(left);
        assert_eq!(
            (
                &switch["due"],
                &switch["consecutive_failures"],
                &switch["retry_after"]
            ),
            (&json!(true), &json!(0), &Value::Null),
            "{left}: {switch}"
        );
    }
    let shown = status(&setup);
    assert_eq!(shown["problem"], "provider_failing", "{shown}");
    assert_eq!(shown["worker"]["last_end"]["code"], "provider_failing");
    let next = shown["next"].to_string();
    assert!(
        next.contains("with one call of the check: scribe status --check"),
        "{next}"
    );
    let everything = format!(
        "{}{}{}{}",
        text(&out.stdout),
        text(&out.stderr),
        support::control(&setup.fx.root()),
        kept(&setup)
    );
    assert!(!everything.contains("PROVIDER-WORDS"), "{everything}");

    provider(
        &setup,
        &when(
            "Words of the second chat.",
            &printed(&earlier_answer(2)),
            &printed(&work_answer()),
        ),
    );
    let report = work(&setup);
    assert_eq!(
        (&report["code"], &report["calls"], &report["written"]),
        (&Value::Null, &json!(2), &json!(2)),
        "{report}"
    );
    assert!(setup.record(&second).is_some());
    assert!(setup.record(&first).is_none());
    assert_eq!(status(&setup)["problem"], Value::Null);
}

/// A call that the provider answers starts the count again: with every
/// other call ended by the provider, each of those chats backs off as its
/// own, the others are summarised, and the worker ends without a code.
#[test]
fn a_call_the_provider_answers_starts_the_count_again() {
    let setup = Setup::new();
    let first = earlier_chat(&setup, 1, "Words of the first chat.");
    let second = earlier_chat(&setup, 2, "Words of the second chat.");
    let third = earlier_chat(&setup, 3, "Words of the third chat.");
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    let ends = "exit 3";
    provider(
        &setup,
        &when(
            "Words of the first chat.",
            ends,
            &when(
                "Words of the second chat.",
                &printed(&earlier_answer(2)),
                &when("Words of the third chat.", ends, &printed(&work_answer())),
            ),
        ),
    );

    let report = work(&setup);

    assert_eq!(
        (
            &report["code"],
            &report["calls"],
            &report["written"],
            &report["failed"]
        ),
        (&Value::Null, &json!(4), &json!(2), &json!(2)),
        "{report}"
    );
    assert_eq!(
        failures_kept(&setup),
        [
            (first.clone(), String::from("model_failed")),
            (third.clone(), String::from("model_failed")),
        ]
    );
    assert!(setup.record(&second).is_some());
    assert!(setup.record(ON).is_some());
}

/// A summary's call names the form of its answer to the provider (§3):
/// the program is started with `--json-schema` and a schema that holds the
/// fields of a summary. The provider here answers only when it was.
#[test]
fn a_summarys_call_carries_the_schema_of_its_answer() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    let fields = "title summary goals open next topics related terms new starts_at heading text";
    provider(
        &setup,
        &format!(
            "schema=\n\
             while [ $# -gt 0 ]; do\n\
             if [ \"$1\" = --json-schema ]; then schema=$2; fi\n\
             shift\n\
             done\n\
             case \"$schema\" in '{{'*'\"required\"'*) ;; *) exit 7 ;; esac\n\
             for name in {fields}; do\n\
             case \"$schema\" in *\"\\\"$name\\\"\"*) ;; *) exit 8 ;; esac\n\
             done\n\
             {}",
            printed(&work_answer())
        ),
    );

    let report = work(&setup);

    assert_eq!(
        (&report["calls"], &report["written"], &report["failed"]),
        (&json!(1), &json!(1), &json!(0)),
        "{report}"
    );
}

/// A pause is told only where summaries are on: off or never set shows no
/// warning and starts no call. Off alone does not end a pause. `scribe
/// summary on` does, as the user's own word to try again, whether
/// summaries were off or on; it asks as before, and without a yes the pause
/// stays. A sign-in that is still refused then costs one call, and the
/// pause is back.
#[test]
fn a_pause_is_told_only_while_on_and_summaries_on_ends_it() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    provider(&setup, &failing(refused_token()));
    assert_eq!(work(&setup)["code"], "signin_expired");
    assert_eq!(status(&setup)["problem"], "signin_expired");
    let untold = |case: &str| {
        let (line, shown) = (brief(&setup), status(&setup));
        assert!(!line.contains("signin_expired"), "{case}: {line}");
        assert_ne!(shown["problem"], "signin_expired", "{case}: {shown}");
    };
    let on = |args: &[&str]| -> (Option<i32>, Value) {
        let out = switched(&setup, args);
        (
            out.status.code(),
            serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
        )
    };

    // Off: nothing is told, nothing is called, and the pause is kept.
    set_summaries(&setup, &["off"]);
    untold("off");
    let off = work(&setup);
    assert_eq!((&off["status"], &off["calls"]), (&json!("off"), &json!(0)));
    assert!(refusal_on_record(&setup));

    // On again, without a yes and with no terminal to ask on: refused, and
    // the pause is still there.
    let (code, _) = on(&["summary", "on", "--json"]);
    assert_eq!(code, Some(2));
    assert!(refusal_on_record(&setup));

    // On again with a yes ends the pause. The sign-in is still refused:
    // one call, and the pause is back.
    let (code, said) = on(&["summary", "on", "--yes", "--json"]);
    assert_eq!(code, Some(0));
    assert_eq!(said, support::switched_on(&setup.fx, true, true));
    assert!(!refusal_on_record(&setup));
    assert_eq!(status(&setup)["problem"], Value::Null);
    let again = work(&setup);
    assert_eq!(
        (&again["code"], &again["calls"]),
        (&json!("signin_expired"), &json!(1)),
        "{again}"
    );
    assert_eq!(status(&setup)["problem"], "signin_expired");
    assert_eq!(work(&setup)["calls"], 0);

    // The same while summaries are on: the switch does not change, the
    // pause ends, and the command leaves its line in the audit log.
    let lines = switch_audit(&setup).len();
    let (code, _) = on(&["summary", "on", "--json"]);
    assert_eq!(code, Some(2));
    assert_eq!(status(&setup)["problem"], "signin_expired");
    let (code, said) = on(&["summary", "on", "--yes", "--json"]);
    assert_eq!(code, Some(0));
    assert_eq!(said, support::switched_on(&setup.fx, false, true));
    assert_eq!(
        switch_audit(&setup)[lines..],
        [(
            String::from("summaries on"),
            String::from("claude-code"),
            String::new()
        )]
    );
    // With no pause to end, on while on changes nothing and logs nothing.
    let (_, said) = on(&["summary", "on", "--yes", "--json"]);
    assert_eq!(
        (&said["changed"], &said["pause_ended"]),
        (&json!(false), &json!(false)),
        "{said}"
    );
    assert_eq!(switch_audit(&setup).len(), lines + 1);
    provider(&setup, &printed(&work_answer()));
    let report = work(&setup);
    assert_eq!(
        (&report["code"], &report["written"]),
        (&Value::Null, &json!(1)),
        "{report}"
    );

    // Never set: a store whose switch has no row, as before any choice,
    // with a refusal of the file in place.
    let fresh = Setup::new();
    assert!(work_ready(&fresh));
    set_summaries(&fresh, &["on"]);
    provider(&fresh, &failing(no_credential()));
    assert_eq!(work(&fresh)["code"], "signin_expired");
    support::sql(&fresh.fx.root(), "DELETE FROM summary_switches");
    let (line, shown) = (brief(&fresh), status(&fresh));
    assert!(!line.contains("signin_expired"), "never set: {line}");
    assert_ne!(shown["problem"], "signin_expired", "never set: {shown}");
    let never = work(&fresh);
    assert_eq!(
        (&never["status"], &never["calls"]),
        (&json!("never_set"), &json!(0)),
        "{never}"
    );
    assert_eq!(calls_counted(&fresh), 1);
}

/// A refused sign-in pauses the provider only while the file it refused is
/// the one in place. `summary on --yes` ends the pause only then. A file
/// replaced or removed since ended it already: the command ends nothing,
/// says `nothing changed` where the switch was on already, and writes no
/// audit line for it, yet still removes the stale row. The refusal is
/// seeded as a worker writes it, with the file's identity, so no provider
/// run and no confinement is needed.
#[cfg(unix)]
#[test]
fn summaries_on_ends_a_pause_only_while_the_refused_sign_in_is_in_place() {
    let renewed = "sk-ant-oat01-a-second-invented-one-zyxwvutsrqponmlk";
    // (case, what happens to the refused file, whether summaries are on)
    for (case, change, on) in [
        ("replaced while on", "replaced", true),
        ("removed while on", "removed", true),
        ("replaced while off", "replaced", false),
        ("in place while on", "kept", true),
        ("in place while off", "kept", false),
    ] {
        let setup = Setup::new();
        let sign_in = setup.fx.root().join("sign-in/claude-code");
        support::private_dir_all(sign_in.parent().unwrap());
        std::fs::write(&sign_in, format!("{}\n", work_token())).unwrap();
        make_private(&sign_in);
        let steps: &[&str] = if on { &["on"] } else { &["on", "off"] };
        set_summaries(&setup, steps);
        support::sql(
            &setup.fx.root(),
            &format!(
                "INSERT INTO summary_refusals (provider, refused, file)
                 VALUES ('claude-code', '2026-12-23T10:00:00Z', '{}')",
                on_disk(&sign_in)
            ),
        );
        match change {
            "replaced" => {
                // Beside the file, then renamed over it: another file.
                let beside = sign_in.with_extension("new");
                std::fs::write(&beside, format!("{renewed}\n")).unwrap();
                make_private(&beside);
                std::fs::rename(&beside, &sign_in).unwrap();
            }
            "removed" => std::fs::remove_file(&sign_in).unwrap(),
            _ => {}
        }
        let kept = change == "kept";
        // The pause is told exactly while it is on and the file is in place.
        assert_eq!(
            status(&setup)["problem"] == "signin_expired",
            kept && on,
            "{case}"
        );
        let lines = switch_audit(&setup).len();

        let out = switched(&setup, &["summary", "on", "--yes", "--json"]);
        assert_eq!(out.status.code(), Some(0), "{case}: {}", text(&out.stderr));
        let said: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(said, support::switched_on(&setup.fx, !on, kept), "{case}");
        let told = text(&out.stderr);
        assert_eq!(
            told.contains("nothing changed"),
            on && !kept,
            "{case}: {told}"
        );
        assert_eq!(
            told.contains("the pause after a refused sign-in is ended"),
            kept,
            "{case}: {told}"
        );
        // Off to on is a change, and a pause ended is one too: each is
        // audited. On while on with no pause ended is not.
        let audited = !on || kept;
        let expected = if audited {
            vec![(
                String::from("summaries on"),
                String::from("claude-code"),
                String::new(),
            )]
        } else {
            Vec::new()
        };
        assert_eq!(
            &switch_audit(&setup)[lines..],
            expected.as_slice(),
            "{case}"
        );
        assert!(!refusal_on_record(&setup), "{case}: the stale row stays");
        assert_eq!(status(&setup)["problem"], Value::Null, "{case}");
    }
}

/// An unusable `<root>/sign-in` folder after a refusal is not a pause
/// (docs/design/worker/2_design.md §4): loosening `<root>/sign-in` to mode
/// `0755` or replacing `<root>/sign-in` with a symlink leaves the underlying
/// `claude-code` file's metadata unchanged, yet `scribe status` and
/// `scribe brief` must stop reporting `signin_expired` and `scribe summary run`
/// must report `signin_permissions` or `signin_link` instead of pausing.
/// The refusal is seeded as a worker writes it, so no provider run and no
/// confinement is needed.
#[cfg(unix)]
#[test]
fn an_unusable_sign_in_folder_after_a_refusal_is_not_a_pause() {
    use std::os::unix::fs::PermissionsExt as _;

    for (case, expected_code) in [
        ("loosened folder mode", "signin_permissions"),
        ("symlinked folder", "signin_link"),
    ] {
        let setup = Setup::new();
        let folder = setup.fx.root().join("sign-in");
        let sign_in = folder.join("claude-code");
        support::private_dir_all(&folder);
        std::fs::write(&sign_in, format!("{}\n", work_token())).unwrap();
        make_private(&sign_in);
        support::private_dir_all(&setup.fx.elsewhere("tmp"));
        let seeded = std::fs::read(setup.transcript(ON)).unwrap_or_default();
        setup.write(ON, &[]);
        setup.scribe("/scribe on");
        std::fs::write(setup.transcript(ON), &seeded).unwrap();
        make_private(&setup.transcript(ON));
        set_summaries(&setup, &["on"]);
        let file_id = on_disk(&sign_in);
        support::sql(
            &setup.fx.root(),
            &format!(
                "INSERT INTO summary_refusals (provider, refused, file)
                 VALUES ('claude-code', '2026-12-23T10:00:00Z', '{file_id}')"
            ),
        );

        // Before the folder changes, the valid file is paused as expected.
        assert_eq!(status(&setup)["problem"], "signin_expired", "{case}");
        assert!(brief(&setup).contains("signin_expired"), "{case}");
        let paused = work(&setup);
        assert_eq!(
            (&paused["code"], &paused["calls"]),
            (&json!("signin_expired"), &json!(0)),
            "{case}: {paused}"
        );

        // A symlink at the store root itself remains permitted and keeps
        // reporting the pause while `<root>/sign-in` is still private.
        let linked_root = setup.fx.elsewhere("linked-root");
        std::os::unix::fs::symlink(setup.fx.root(), &linked_root).unwrap();
        let linked_status = setup
            .fx
            .cmd(&["status", "--json"])
            .env("SCRIBE_ROOT", &linked_root)
            .output()
            .unwrap();
        assert!(linked_status.status.success());
        let linked_shown: Value = serde_json::from_slice(&linked_status.stdout).unwrap();
        assert_eq!(
            linked_shown["problem"], "signin_expired",
            "{case}: symlinked root should stay paused: {linked_shown}"
        );

        match case {
            "loosened folder mode" => {
                std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
                assert_eq!(on_disk(&sign_in), file_id, "{case}");
            }
            "symlinked folder" => {
                let moved = setup.fx.elsewhere("moved-sign-in");
                std::fs::rename(&folder, &moved).unwrap();
                std::os::unix::fs::symlink(&moved, &folder).unwrap();
                assert_eq!(on_disk(&moved.join("claude-code")), file_id, "{case}");
            }
            other => panic!("unexpected case: {other}"),
        }

        let line = brief(&setup);
        assert!(
            !line.contains("signin_expired"),
            "{case}: brief still reports signin_expired: {line}"
        );
        let shown = status(&setup);
        assert_ne!(
            shown["problem"], "signin_expired",
            "{case}: status still reports signin_expired: {shown}"
        );
        assert_eq!(
            shown["sign_in"]["code"], expected_code,
            "{case}: status should report {expected_code}: {shown}"
        );

        let report = work(&setup);
        assert_eq!(
            (
                &report["code"],
                &report["calls"],
                &report["calls_today"],
                &report["windows"],
            ),
            (&json!(expected_code), &json!(0), &json!(0), &json!(0)),
            "{case}: work should report {expected_code}: {report}"
        );
        assert_eq!(
            status(&setup)["problem"],
            expected_code,
            "{case}: status after work"
        );
        assert!(
            !refusal_on_record(&setup),
            "{case}: stale refusal stayed on record"
        );
    }
}

/// The sign-in file's place and times, as the store names a refused file:
/// device and inode, change time, modification time.
#[cfg(unix)]
fn on_disk(path: &std::path::Path) -> String {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::symlink_metadata(path).unwrap();
    format!(
        "{}:{} {}.{:09} {}.{:09}",
        meta.dev(),
        meta.ino(),
        meta.ctime(),
        meta.ctime_nsec(),
        meta.mtime(),
        meta.mtime_nsec(),
    )
}

/// Everything a refusal leaves and says, with the three things that differ
/// between two stores put aside: the root's path, the time, and the file's
/// place on disk.
#[cfg(unix)]
fn refusal_told(token: &str) -> Option<Vec<String>> {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return None;
    }
    let root = setup.fx.root();
    new_sign_in(&setup, token);
    set_summaries(&setup, &["on"]);
    provider(&setup, &failing(refused_token()));
    let mut told = Vec::new();
    for _ in 0..2 {
        let out = work_command(&setup).output().unwrap();
        told.push(format!("{}{}", text(&out.stdout), text(&out.stderr)));
    }
    let (provider_name, refused, file): (String, String, String) =
        rusqlite::Connection::open(root.join("scribe.db"))
            .unwrap()
            .query_row("SELECT * FROM summary_refusals", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap();
    // The row names the file by its metadata and by nothing else.
    assert_eq!(file, on_disk(&root.join("sign-in/claude-code")));
    told.push(provider_name);
    let shown = status(&setup);
    told.push(format!("{} {}", shown["problem"], shown["next"]));
    told.extend(
        brief(&setup)
            .lines()
            .filter(|line| line.contains("Scribe summaries"))
            .map(str::to_owned),
    );
    let ended_by = switched(&setup, &["summary", "on", "--yes", "--json"]);
    told.push(format!(
        "{}{}",
        text(&ended_by.stdout),
        text(&ended_by.stderr)
    ));
    told.extend(support::audit_lines(&root).iter().map(|line| {
        format!(
            "{} {} {} {}",
            line["command"], line["status"], line["error_code"], line["target"]
        )
    }));
    let everything = format!("{}{}", told.join("\n"), kept(&setup));
    assert!(!everything.contains(token), "{everything}");
    assert!(!everything.contains(&token[..16]), "{everything}");
    // To the minute, as it is shown.
    let minute = format!("{} {}Z", &refused[..10], &refused[11..16]);
    // The fixture's own folder: the root, the home folder and the stand-in
    // for the provider lie in it.
    let fixture = root.parent().unwrap().to_str().unwrap().to_owned();
    Some(
        told.into_iter()
            .map(|said| {
                said.replace(&fixture, "<fixture>")
                    .replace(&minute, "<when>")
            })
            .collect(),
    )
}

/// What Scribe keeps and says about a refused sign-in is the same for a
/// short token and a long one of other characters: the row, the worker's
/// reports, the brief, the status, the answer of `summary on` and the
/// audit log.
#[cfg(unix)]
#[test]
fn nothing_kept_or_said_of_a_refusal_depends_on_the_token() {
    let short = refusal_told("sk-ant-oat01-short-invented-token");
    let long = refusal_told(&format!(
        "sk-ant-oat01-{}",
        "LONG-and-other-0987654321-".repeat(6)
    ));
    let (Some(short), Some(long)) = (short, long) else {
        return;
    };
    assert!(short.len() > 8, "{short:?}");
    assert_eq!(short, long);
}

/// Record a Codex chat in the same store, due for its summary, and return
/// its id.
fn codex_chat(setup: &Setup) -> &'static str {
    let home = setup.fx.home();
    codex_chat_saying(
        setup,
        home.to_str().unwrap(),
        &[("c-1", "Which widgets do we ship?")],
    )
}

/// A Codex chat in `cwd` in which the user typed `said`, each under its
/// message id, with one answer after the first.
fn codex_chat_saying(setup: &Setup, cwd: &str, said: &[(&str, &str)]) -> &'static str {
    const CODEX_CHAT: &str = "11111111-2222-4333-8444-555555555555";
    let dir = setup.fx.home().join(".codex/sessions/2026/11/12");
    setup.fx.create_private_dir_all(&dir);
    let path = dir.join(format!("rollout-2026-11-12T00-00-00-{CODEX_CHAT}.jsonl"));
    let typed = |id: &str, body: &str| {
        json!({
            "type": "response_item", "timestamp": "2026-11-12T00:00:00Z",
            "payload": {
                "type": "message", "id": id, "role": "user",
                "content": [{"type": "input_text", "text": body}],
                "internal_chat_message_metadata_passthrough": {
                    "turn_id": "t-1", "content_item_kinds": ["user.text"],
                    "content_item_metadata": [{"provenance": {"type": "user"}}],
                },
            },
        })
    };
    let mut rows = vec![json!({
        "type": "session_meta",
        "payload": {
            "id": CODEX_CHAT, "source": "vscode", "thread_source": "user", "cwd": cwd,
        },
    })];
    for (turn, (id, text)) in said.iter().enumerate() {
        rows.push(typed(id, text));
        if turn == 0 {
            rows.push(json!({
                "type": "response_item", "timestamp": "2026-11-12T00:00:01Z",
                "payload": {
                    "type": "message", "id": "c-2", "role": "assistant",
                    "content": [{"type": "output_text", "text": "The compact ones."}],
                },
            }));
        }
    }
    rows.push(typed("c-3", "/scribe on"));
    let lines: String = rows.iter().map(|row| format!("{row}\n")).collect();
    std::fs::write(&path, lines).unwrap();
    make_private(&path);
    let payload = json!({
        "hook_event_name": "Stop", "session_id": CODEX_CHAT, "transcript_path": path,
        "turn_id": "t-1", "cwd": "/synthetic/project", "prompt": "",
    });
    setup.run(
        &["--provider", "codex", "hook", "stop"],
        payload.to_string().as_bytes(),
    );
    assert_eq!(
        support::control(&setup.fx.root())["sessions"][CODEX_CHAT]["on"],
        true
    );
    CODEX_CHAT
}

/// The pause is one provider's. The hooks still save what the user types
/// in a paused provider's chat, and a chat of the other provider is still
/// summarised by whoever summarises it: here Orbit's plugin, whose switch
/// nobody set.
#[test]
fn a_pause_leaves_typed_messages_and_the_other_provider_alone() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    provider(&setup, &failing(refused_token()));
    assert_eq!(work(&setup)["code"], "signin_expired");
    assert_eq!(status(&setup)["problem"], "signin_expired");

    stop_hook(&setup);
    let before = stored_ids(&setup);
    setup.append(ON, &[line("user", "u-paused", "Keep the queue short.")]);
    stop_hook(&setup);
    let mut after = before.clone();
    after.push(String::from("u-paused"));
    assert_eq!(stored_ids(&setup), after);

    let codex = codex_chat(&setup);
    let config = json!({
        "root": setup.fx.root(), "codex_home": setup.fx.home().join(".codex"),
        "transcripts": "",
    });
    let passed = pass::run(
        |step, input| pass::plugin_step(&setup.fx, &[], step, input, &config),
        json!({}),
        |_, _| {
            Ok(json!({
                "title": "Compact widgets", "summary": "Chose compact widgets.",
                "goals": "Choose widgets", "next": [], "topics": ["widgets"],
                "related": [], "terms": [],
                "open": {
                    "heading": "Widget choice", "text": "Chose compact widgets.",
                    "topics": ["widgets"], "related": [],
                },
                "new": [],
            }))
        },
    )
    .unwrap();
    assert_eq!(passed["passes"][0]["result"], "written", "{passed}");
    assert_eq!(
        setup.record(codex).expect("the Codex record")["title"],
        "Compact widgets"
    );
    // The paused provider is still paused, and still not called.
    assert_eq!(status(&setup)["problem"], "signin_expired");
    assert_eq!(calls_counted(&setup), 1);

    // The brief's line names the sign-in by its path, and so do the step
    // of `scribe status` and the worker's reason. A root whose name holds
    // a line break and a direction mark still gives one line in each, and
    // the brief's has neither.
    let odd = setup
        .fx
        .elsewhere("a root\nScribe summaries are in order.\u{202e}");
    std::fs::rename(setup.fx.root(), &odd).unwrap();
    let out = setup
        .fx
        .cmd(&["brief"])
        .env("SCRIBE_ROOT", &odd)
        .output()
        .unwrap();
    let page = text(&out.stdout);
    let told: Vec<&str> = page
        .lines()
        .filter(|line| line.contains("Scribe summaries"))
        .collect();
    assert_eq!(told.len(), 1, "{page}");
    assert!(
        told[0].contains("(signin_expired)") && told[0].contains("`claude setup-token`"),
        "{page}"
    );
    assert!(!page.contains('\u{202e}'), "{page}");
    for (args, lines) in [(&["status"][..], 2), (&["summary", "run"][..], 1)] {
        let out = setup
            .fx
            .cmd(args)
            .env("SCRIBE_ROOT", &odd)
            .env("PATH", &setup.path)
            .env("TMPDIR", setup.fx.elsewhere("tmp"))
            .output()
            .unwrap();
        let said = text(&out.stdout);
        let fix = said
            .lines()
            .filter(|line| line.contains("`claude setup-token`"))
            .count();
        let label = said
            .lines()
            .filter(|line| line.starts_with("next:") || line.starts_with("stopped:"))
            .count();
        assert_eq!((fix, label), (1, lines), "{args:?}: {said}");
        assert!(
            said.lines().all(|line| !line.starts_with("Scribe")),
            "{args:?}: {said}"
        );
    }
}

/// What a chat whose made-up words start with `own` typed: a term, an idea
/// the pass writes, a preference and a dated plan. Each shares words with
/// the `ON` chat's last turn, so the exclusions rank it.
fn mixed_turns(own: &str) -> [String; 4] {
    [
        format!("By {own}term I mean a widget storage that is rebuilt every night."),
        format!("What if we kept the widget storage on a {own}idea disk?"),
        format!("I prefer a {own}pref layout for the widget storage."),
        format!("I will move the widget storage to the {own}now rack on 2027-06-01."),
    ]
}

/// The summary of such a chat, with every one of its words in its place.
/// `ids` are the messages of [`mixed_turns`].
fn mixed_answer(own: &str, ids: [&str; 4]) -> Value {
    let [term, idea, pref, plan] = mixed_turns(own);
    json!({
        "title": format!("The {own}title storage"),
        "summary": format!("The user planned the {own}summary storage."),
        "goals": "Plan the widget storage.", "next": [], "related": [],
        "topics": [format!("{own}topic")],
        "terms": [{"term": format!("{own}term"), "said": term, "message": ids[0]}],
        "open": {
            "heading": "Widget storage", "text": "The user planned the widget storage.",
            "topics": [], "related": [],
        },
        "new": [],
        "candidates": [
            {"quote": idea, "message": ids[1], "tag": "idea", "outcome": "open",
             "context": context_of(&idea), "subject": "widget storage"},
            {"quote": pref, "message": ids[2], "tag": "preferences",
             "context": context_of(&pref), "subject": "widget storage"},
        ],
        "memory": [{
            "kind": "now", "title": format!("Move storage to the {own}now rack"),
            "text": "The user plans to move the widget storage.", "quote": plan,
            "message": ids[3], "date": "2027-06-01", "now_kind": "plan", "update": null,
            "completes": null, "owner": "user",
        }],
        "signal": 2,
    })
}

/// A provider that answers with the `ON` chat's summary under a title that
/// says which of `words` its whole request held: a 1 or a 0 for each, in
/// order. A run is confined, so this is the only way out for what it saw.
fn telling_provider(setup: &Setup, words: &[String]) {
    let mut body = work_answer();
    body["title"] = json!("Saw SEEN");
    let (before, after) = printed(&body)
        .split_once("SEEN")
        .map(|(before, after)| (before.to_owned(), after.to_owned()))
        .unwrap();
    let mut lines = String::from("seen=\n");
    for word in words {
        lines.push_str(&format!(
            "case \"$request\" in *'{word}'*) seen=\"${{seen}}1\" ;; *) seen=\"${{seen}}0\" ;; esac\n"
        ));
    }
    provider(setup, &format!("{lines}{before}'\"$seen\"'{after}"));
}

/// A chat goes only to the provider that wrote it. In a store that also
/// holds another provider's chat, with a record, an entry, a waiting
/// candidate and an open `now` item of its own, and with the summarised
/// chat linked to it, the request the worker sends holds none of that
/// chat's words anywhere, while a second chat of the worker's own provider
/// still fills every one of those places. So for a Codex chat, and for the
/// same store with everything of that chat recorded as Antigravity's.
#[test]
fn a_request_holds_no_words_of_another_providers_chat() {
    const TURNS: [&str; 4] = ["m-1", "m-2", "m-3", "m-4"];
    for other in ["codex", "antigravity"] {
        let setup = Setup::new();
        setup.config(work_idea_tag());
        // The chat to summarise ends on an idea, so a write tag fires in
        // its window and the entries already written are listed to be
        // left out.
        setup.append(
            ON,
            &[line(
                "user",
                "u-2",
                "What if we kept the widget storage small?",
            )],
        );
        if !work_ready(&setup) {
            return;
        }
        // A second Claude Code chat and a Codex chat in the same project,
        // each summarised by Orbit's plugin while the switch was never set.
        let lines: Vec<Value> = mixed_turns("owl")
            .iter()
            .zip(TURNS)
            .map(|(said, id)| line("user", id, said))
            .collect();
        setup.write(CHILD, &lines);
        setup.scribe_in(CHILD, "/scribe on");
        let turns = mixed_turns("zebra");
        let said: Vec<(&str, &str)> = TURNS
            .into_iter()
            .zip(turns.iter().map(String::as_str))
            .collect();
        let chat = codex_chat_saying(&setup, "/nonexistent/work/scribe", &said);
        let config = json!({
            "root": setup.fx.root(), "codex_home": setup.fx.home().join(".codex"),
            "transcripts": setup.fx.home().join(".claude/projects"),
        });
        for (session, own) in [(CHILD, "owl"), (chat, "zebra")] {
            let passed = pass::run(
                |step, input| pass::plugin_step(&setup.fx, &[], step, input, &config),
                json!({"sessions": [session]}),
                |_, _| Ok(mixed_answer(own, TURNS)),
            )
            .unwrap();
            let pass = &passed["passes"][0];
            assert_eq!(pass["result"], "written", "{passed}");
            assert_eq!(pass["memory_written"], 1, "{passed}");
        }
        if other != "codex" {
            support::sql(
                &setup.fx.root(),
                &format!(
                    "UPDATE sessions SET provider = '{other}', sw_provider = '{other}'
                         WHERE provider_session = '{chat}';
                     UPDATE entries SET provider = '{other}' WHERE provider = 'codex';
                     UPDATE claims SET c_provider = '{other}' WHERE c_provider = 'codex';"
                ),
            );
        }
        // Every place is filled by both chats before the worker runs, and
        // the other chat's are the other provider's.
        let entries = entries_json(&setup, &[]);
        let waiting = proposals(&setup);
        let now = memory_json(&setup, &["show"]).to_string();
        for (own, provider) in [("owl", "claude-code"), ("zebra", other)] {
            let entry = entries["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry.to_string().contains(&format!("{own}idea")))
                .unwrap_or_else(|| panic!("{own}: {entries}"));
            assert_eq!(entry["provider"], provider, "{entry}");
            let candidate = waiting["proposals"]
                .as_array()
                .unwrap()
                .iter()
                .find(|proposal| proposal.to_string().contains(&format!("{own}pref")))
                .unwrap_or_else(|| panic!("{own}: {waiting}"));
            assert_eq!(candidate["candidate"]["provider"], provider, "{candidate}");
            assert!(now.contains(&format!("{own}now")), "{now}");
        }
        assert_eq!(
            setup.record(chat).expect("the other record")["provider"],
            other
        );
        assert_eq!(
            support::control(&setup.fx.root())["sessions"][chat]["provider"],
            other
        );
        for linked in [CHILD, chat] {
            let reason = setup.scribe_in(ON, &format!("/scribe link {linked} --type continues"));
            assert!(reason.contains("linked"), "{reason}");
        }

        // The other chat is due again, and is not the worker's to take.
        support::set_switch(&setup.fx.root(), chat, "due", "1");
        let passed = |setup: &Setup| {
            let record = setup.record(chat).expect("the other record");
            (record["passes"].clone(), record["updated"].clone())
        };
        let before = passed(&setup);

        set_summaries(&setup, &["on"]);
        let words: Vec<String> = ["owl", "zebra"]
            .iter()
            .flat_map(|own| places().map(|place| format!("{own}{place}")))
            .collect();
        telling_provider(&setup, &words);
        let report = work(&setup);

        // One window, the worker's own chat's. The other provider's due
        // chat is neither taken nor counted as waiting, and stays due.
        assert_eq!(
            report,
            json!({
                "provider": "claude-code", "status": "done", "code": null, "detail": null,
                "windows": 1, "written": 1, "failed": 0, "calls": 1, "calls_today": 1,
                "waiting": 0, "caught_up": report["caught_up"], "profile": null,
            }),
            "{other}"
        );
        assert_eq!(passed(&setup), before, "{other}");
        assert_eq!(
            support::control(&setup.fx.root())["sessions"][chat]["due"],
            true,
            "{other}"
        );
        // The seven places in order, first the worker's own provider's
        // chat, then the other provider's.
        assert_eq!(
            setup.record(ON).expect("the ON record")["title"],
            "Saw 11111110000000",
            "{other}"
        );
    }
}

/// Chats without a transcript do not stand in the way. One selection takes
/// five chats, oldest first; with six in front that cannot be read, the
/// same worker still reaches the chat behind them and summarises it. The
/// six wait, and the worker does not count them as work it finished: its
/// code is null because no chat it could summarise now is left, and
/// `waiting` names the six. One of the six has ended: it waits with the
/// others and is counted with them, ended or not, because a chat is final
/// only once it was read.
#[test]
fn chats_without_a_transcript_do_not_block_the_one_behind_them() {
    let setup = Setup::new();
    let gone = gone_chats(&setup, 6);
    let mut ended = setup.payload("SessionEnd");
    ended["session_id"] = json!(gone[0]);
    ended["transcript_path"] = json!(setup.transcript(&gone[0]));
    setup.hook("session-end", &ended);
    assert_eq!(setup.switch_of(&gone[0])["final"], true);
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
            "waiting": 6, "caught_up": {"chats": 1, "messages": 1, "failed": 0}, "profile": null,
        })
    );
    assert_eq!(said(&setup)["title"], "Defining crew levels");
    // Each of the six is still on and due, with a wait and no failure.
    for id in &gone {
        let switch = setup.switch_of(id);
        assert_eq!(
            (
                &switch["on"],
                &switch["due"],
                &switch["consecutive_failures"]
            ),
            (&json!(true), &json!(true), &json!(0)),
            "{switch}"
        );
        assert!(switch["retry_after"].is_string(), "{switch}");
    }
    let shown = status(&setup);
    assert_eq!(
        (&shown["waiting"], &shown["failing"]),
        (&json!(6), &json!([])),
        "{shown}"
    );
    // The next worker makes no call and says the same six wait.
    let again = work(&setup);
    assert_eq!(
        (
            &again["windows"],
            &again["calls"],
            &again["waiting"],
            &again["code"]
        ),
        (&json!(0), &json!(0), &json!(6), &Value::Null),
        "{again}"
    );
}

/// A problem of the machine that is found before the provider starts uses
/// up none of the day's calls: a `TMPDIR` inside the home folder, a
/// `TMPDIR` that is not there, so no working folder can be made, a sign-in
/// file that is missing, gives no sign-in or holds an API key, and on
/// macOS a hidden folder that a run could read. Nothing of an API key is
/// printed or stored. The worker ends with the cause as its code,
/// starts no window, makes no call and counts nothing, however often it
/// runs; the chat does not back off, and is summarised once the cause is
/// gone.
#[test]
fn a_problem_before_the_provider_starts_uses_none_of_the_days_calls() {
    let mut cases = vec![
        ("home", "sandbox_unavailable", "TMPDIR"),
        ("gone", "call_not_started", "no working folder"),
        ("no sign-in", "signin_missing", "does not exist"),
        (
            "two lines",
            "signin_malformed",
            "is not one line of printable ASCII without spaces",
        ),
        ("an API key", "signin_api_key", "holds an API key"),
    ];
    if cfg!(target_os = "macos") {
        cases.push(("readable", "sandbox_unavailable", "which a run can read"));
    }
    for (case, code, why) in cases {
        let setup = Setup::new();
        if !work_ready(&setup) {
            return;
        }
        set_summaries(&setup, &["on"]);
        // A provider that answers, so that a call would leave a record.
        provider(&setup, &printed(&work_answer()));
        let sign_in = setup.fx.root().join("sign-in/claude-code");
        let save = |lines: usize| {
            std::fs::write(&sign_in, format!("{}\n", work_token()).repeat(lines)).unwrap();
            make_private(&sign_in);
        };
        match case {
            "no sign-in" => std::fs::remove_file(&sign_in).unwrap(),
            "two lines" => save(2),
            "an API key" => {
                std::fs::write(&sign_in, format!("{}\n", api_key())).unwrap();
                make_private(&sign_in);
            }
            _ => {}
        }
        let in_case = |mut command: std::process::Command| {
            match case {
                "no sign-in" | "two lines" | "an API key" => {}
                "home" => {
                    let inside = setup.fx.home().join("tmp");
                    support::private_dir_all(&inside);
                    command.env("TMPDIR", inside);
                }
                "gone" => {
                    command.env("TMPDIR", setup.fx.elsewhere("no-such-folder"));
                }
                _ => {
                    // The provider as an application bundle, which a run
                    // reads whole, and a transcripts folder named through
                    // a link into it.
                    let bundle = setup.fx.elsewhere("apps/Provider.app");
                    let program = bundle.join("Contents/MacOS");
                    support::private_dir_all(&program);
                    std::fs::copy(setup.fx.elsewhere("bin/claude"), program.join("claude"))
                        .unwrap();
                    let alias = setup.fx.elsewhere("alias");
                    if !alias.exists() {
                        std::os::unix::fs::symlink(&bundle, &alias).unwrap();
                    }
                    let mut path = program.into_os_string();
                    path.push(":/usr/bin:/bin");
                    command
                        .env("PATH", path)
                        .env("CODEX_HOME", alias.join("codex"));
                }
            }
            command
        };
        let broken = || in_case(work_command(&setup));
        // A worker runs the launcher and hides the folders that `summaries
        // on` recorded, whatever its own shell names: the bundle and the
        // folder are that command's to find.
        let record = |command: std::process::Command| {
            let out = { command }.output().unwrap();
            assert!(out.status.success(), "{case}: {}", text(&out.stderr));
        };
        if case == "readable" {
            record(in_case(setup.fx.cmd(&["summary", "on", "--yes"])));
        }

        for first in [true, false] {
            let out = broken().output().unwrap();
            assert!(out.status.success(), "{case}: {}", text(&out.stderr));
            let report: Value = serde_json::from_slice(&out.stdout).unwrap();
            let detail = report["detail"].as_str().unwrap_or_default().to_owned();
            assert!(detail.contains(why), "{case}: {report}");
            let printed = format!("{}{}", text(&out.stdout), text(&out.stderr));
            assert!(!printed.contains(api_key()), "{case}: {printed}");
            // Only the first worker of the hour reads the typed messages
            // on, which needs no provider.
            assert_eq!(report["caught_up"].is_null(), !first, "{case}: {report}");
            assert_eq!(
                report,
                json!({
                    "provider": "claude-code", "status": "done", "code": code,
                    "detail": detail, "windows": 0, "written": 0, "failed": 0, "calls": 0,
                    "calls_today": 0, "waiting": 1, "caught_up": report["caught_up"],
                    "profile": null,
                }),
                "{case}"
            );
        }
        assert_eq!(calls_counted(&setup), 0, "{case}");
        assert_eq!(setup.control()["retry_after"], Value::Null, "{case}");
        assert!(setup.record(ON).is_none(), "{case}");
        assert!(!kept(&setup).contains(api_key()), "{case}");

        match case {
            "readable" => set_summaries(&setup, &["on"]),
            "no sign-in" | "two lines" | "an API key" => save(1),
            _ => {}
        }
        let report = work(&setup);
        assert_eq!(
            (
                &report["code"],
                &report["calls"],
                &report["calls_today"],
                &report["written"]
            ),
            (&Value::Null, &json!(1), &json!(1), &json!(1)),
            "{case}: {report}"
        );
    }
}

/// The day's limit a worker holds itself to is the one in force
/// (docs/design/worker/2_design.md §3): `[summaries] daily_limit` of the
/// config. At the limit, or lowered below the day's count, it makes no
/// call and says the number counted, as `status` does; with the limit
/// raised it goes on the same day. A config that is refused fails a
/// worker that has a window to summarise, with the end on record as for any
/// failed step, and leaves one whose summaries are off to say so.
#[test]
fn a_worker_holds_itself_to_the_daily_limit_of_the_config() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    provider(&setup, &printed(&work_answer()));
    let config = setup.fx.root().join("config.toml");
    let limit = |calls: u32| {
        std::fs::write(&config, format!("[summaries]\ndaily_limit = {calls}\n")).unwrap();
        make_private(&config);
    };
    support::sql(
        &setup.fx.root(),
        &format!(
            "INSERT INTO summary_calls (day, calls) VALUES ('{}', 3)",
            time::OffsetDateTime::now_utc().date()
        ),
    );

    for calls in [3, 2] {
        limit(calls);
        let report = work(&setup);
        assert_eq!(
            (&report["code"], &report["calls"], &report["calls_today"]),
            (&json!("daily_limit"), &json!(0), &json!(3)),
            "limit {calls}: {report}"
        );
        assert!(
            report["detail"]
                .as_str()
                .unwrap()
                .starts_with("3 calls were made today"),
            "limit {calls}: {report}"
        );
        assert_eq!(status(&setup)["worker"]["calls_today"], 3);
        assert_eq!(calls_counted(&setup), 3);
    }

    limit(4);
    let report = work(&setup);
    assert_eq!(
        (&report["code"], &report["calls"], &report["calls_today"]),
        (&Value::Null, &json!(1), &json!(4)),
        "{report}"
    );

    limit(0);
    setup.append(
        ON,
        &[
            line("user", "u-more", "And one more request."),
            line("assistant", "a-more", "Done as well."),
        ],
    );
    set_sessions(&setup, "sw_due = 1");
    let failed = work_command(&setup).output().unwrap();
    assert_eq!(failed.status.code(), Some(1), "{}", text(&failed.stdout));
    let told = text(&failed.stderr);
    assert!(
        told.contains("config_invalid") && told.contains("daily_limit must be"),
        "{told}"
    );
    assert_eq!(calls_counted(&setup), 4);
    assert_eq!(
        status(&setup)["worker"]["last_end"]["code"],
        "config_invalid"
    );
    set_summaries(&setup, &["off"]);
    let off = work(&setup);
    assert_eq!((&off["status"], &off["calls"]), (&json!("off"), &json!(0)));
}

/// Scribe's own sign-in is in no request and in nothing the worker stores
/// (docs/design/worker/2_design.md §4). The provider here fails when a
/// request holds the sign-in it was given, and its first answer is
/// refused, so the correction is checked as a second request.
#[test]
fn the_worker_masks_its_sign_in_wherever_a_chat_quotes_it() {
    for token in [
        work_token(),
        "an-invented-sign-in-of-another-form-0123456789",
    ] {
        let setup = Setup::new();
        let said = format!(
            "Crews. {DEFINED}. It printed {token} and then key{token} and \
             https://example.invalid/?t%3D{token}&next=1"
        );
        setup.write(ON, &[line("user", "u-1", &said)]);
        if !work_ready(&setup) {
            return;
        }
        new_sign_in(&setup, token);
        set_summaries(&setup, &["on"]);
        let mut refused = work_answer();
        refused["summary"] = json!("");
        provider(
            &setup,
            &format!(
                "case \"$request\" in\n*\"$CLAUDE_CODE_OAUTH_TOKEN\"*) exit 7 ;;\nesac\n\
                 case \"$request\" in\n*'It printed'*) ;;\n*) exit 8 ;;\nesac\n\
                 case \"$request\" in\n*'\"correction\":\"'*) {} ;;\n*) {} ;;\nesac",
                printed(&work_answer()),
                printed(&refused)
            ),
        );

        let out = work_command(&setup)
            .env("SCRIBE_LOG", "debug")
            .output()
            .unwrap();

        assert!(out.status.success(), "{}", text(&out.stderr));
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            (&report["calls"], &report["written"], &report["failed"]),
            (&json!(2), &json!(1), &json!(0)),
            "{report}"
        );
        let printed = format!("{}{}", text(&out.stdout), text(&out.stderr));
        assert!(!printed.contains(token), "the worker printed the sign-in");
        let kept = kept(&setup);
        assert!(!kept.contains(token), "the store holds the sign-in");
        assert!(kept.contains("[redacted:CLAUDE_CODE_OAUTH_TOKEN]"));
    }
}

/// Cataloging a past chat follows the chat's provider
/// (docs/design/worker/2_design.md §9): with summaries on, the catalog's
/// hand-off names the worker, and the worker writes the chat's windows and
/// keeps who cataloged it.
#[test]
fn the_worker_writes_the_windows_of_a_cataloged_chat() {
    for (extra, expected) in [
        (&[][..], "scribe"),
        (&["--project", "override"][..], "override"),
    ] {
        let setup = Setup::new();
        if !work_ready(&setup) {
            return;
        }
        set_summaries(&setup, &["on"]);
        provider(&setup, &printed(&work_answer()));
        let mut args = vec!["session", "catalog", NEVER, "--author", "opus"];
        args.extend_from_slice(extra);
        let begun = setup.run_any(&args, b"");
        assert!(begun.status.success(), "{}", text(&begun.stderr));
        assert!(text(&begun.stderr).contains("run scribe summary run"));

        let report = work(&setup);

        assert_eq!(report["failed"], 0, "{report}");
        let record = setup
            .record(NEVER)
            .expect("the cataloged chat has a record");
        assert_eq!(record["cataloged_by"]["by"]["name"], "opus", "{record}");
        assert_eq!(setup.switch_of(NEVER)["due"], false);
        assert_eq!(record["project"], expected, "{record}");
    }
}

/// Before the first record exists, retrying `session catalog` with an
/// explicit `--project` updates the saved choice read by the local worker,
/// while retrying without `--project` retains it. Once the first record
/// exists, retries keep that record's project as well as `since` and
/// `cataloged_by`.
#[test]
fn a_local_catalog_retry_honors_project_only_before_the_first_record() {
    let recent = (time::OffsetDateTime::now_utc() - time::Duration::hours(1))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let turn = |role: &str, uuid: &str, text: &str| {
        json!({
            "type": role,
            "uuid": uuid,
            "timestamp": recent,
            "cwd": "/nonexistent/work/scribe",
            "message": {"role": role, "content": text},
        })
    };
    let catalog = |setup: &Setup, project: Option<&str>| {
        let mut args = vec!["session", "catalog", NEVER, "--author", "opus"];
        if let Some(project) = project {
            args.extend_from_slice(&["--project", project]);
        }
        let out = setup.run_any(&args, b"");
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(text(&out.stderr).contains("run scribe summary run"));
    };

    for (initial, retry_before, saved_before_record, expected_project) in [
        (None, Some("override"), json!("override"), "override"),
        (Some("first"), None, json!("first"), "first"),
        (Some("first"), Some("second"), json!("second"), "second"),
        (None, None, Value::Null, "scribe"),
    ] {
        let setup = Setup::new();
        if !work_ready(&setup) {
            return;
        }
        set_summaries(&setup, &["on"]);
        setup.write(
            NEVER,
            &[
                turn("user", "u-1", &format!("Crews. {DEFINED}.")),
                turn(
                    "assistant",
                    "a-1",
                    "Level 4 crews merge their own pull requests.",
                ),
            ],
        );
        let mut second = work_answer();
        second["open"] = second["new"][0].clone();
        second["open"].as_object_mut().unwrap().remove("starts_at");
        second["new"] = json!([]);
        second["terms"] = json!([]);
        provider(
            &setup,
            &format!(
                "case \"$request\" in\n*'Open segment '*) {} ;;\n*) {} ;;\nesac",
                printed(&second),
                printed(&work_answer())
            ),
        );

        catalog(&setup, initial);
        assert!(setup.record(NEVER).is_none());
        let first_switch = setup.switch_of(NEVER);
        assert_eq!(first_switch["on"], true, "{first_switch}");
        assert_eq!(first_switch["due"], true, "{first_switch}");
        assert_eq!(
            first_switch["catalog_project"],
            initial.map_or(Value::Null, |project| json!(project)),
            "{first_switch}"
        );
        let since = first_switch["since"].clone();
        let cataloged_by = first_switch["cataloged_by"].clone();

        catalog(&setup, retry_before);
        let resumed_switch = setup.switch_of(NEVER);
        assert_eq!(resumed_switch["since"], since, "{resumed_switch}");
        assert_eq!(
            resumed_switch["cataloged_by"], cataloged_by,
            "{resumed_switch}"
        );
        assert_eq!(
            resumed_switch["catalog_project"], saved_before_record,
            "{resumed_switch}"
        );

        let report = work(&setup);
        assert_eq!(report["failed"], 0, "{report}");
        let record = setup
            .record(NEVER)
            .expect("the cataloged chat has a record");
        assert_eq!(record["project"], expected_project, "{record}");
        assert_eq!(record["cataloged_by"], cataloged_by, "{record}");
        let live_switch = setup.switch_of(NEVER);
        assert_eq!(live_switch["on"], true, "{live_switch}");
        assert_eq!(live_switch["due"], true, "{live_switch}");

        setup.append(
            NEVER,
            &[
                turn("user", "u-2", "A second window."),
                turn("assistant", "a-2", "Noted."),
            ],
        );
        catalog(&setup, Some("later"));
        let after_retry = setup.switch_of(NEVER);
        assert_eq!(after_retry["since"], since, "{after_retry}");
        assert_eq!(after_retry["cataloged_by"], cataloged_by, "{after_retry}");
        assert_eq!(
            after_retry["catalog_project"], saved_before_record,
            "{after_retry}"
        );

        let next = work(&setup);
        assert_eq!(next["failed"], 0, "{next}");
        let updated = setup
            .record(NEVER)
            .expect("the cataloged chat still has a record");
        assert_eq!(updated["passes"], 2, "{updated}");
        assert_eq!(updated["project"], expected_project, "{updated}");
        assert_eq!(updated["cataloged_by"], cataloged_by, "{updated}");
    }
}
