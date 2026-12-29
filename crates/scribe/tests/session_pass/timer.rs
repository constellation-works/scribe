// The job that starts the worker (docs/design/worker/2_design.md §2): what
// `summary on` writes and asks of the service manager, and what `off`
// takes away. Every command here names the fixture's stand-in; none can
// reach `launchctl` or `systemctl`.

/// The label of the user's one job.
fn timer_label() -> &'static str {
    "works.constellation.scribe.work"
}

/// What the service manager is asked to load a job. `loaded` is whether a
/// job of this name ran before, which launchd is asked and systemd is not.
fn load_requests(home: &std::path::Path, loaded: bool) -> Vec<String> {
    use std::os::unix::fs::MetadataExt;
    if !cfg!(target_os = "macos") {
        return [
            "daemon-reload",
            "enable scribe-work.timer",
            "restart scribe-work.timer",
        ]
        .map(|request| format!("--user {request}"))
        .to_vec();
    }
    let uid = std::fs::metadata(home).unwrap().uid();
    let mut requests = vec![format!("print gui/{uid}/{}", timer_label())];
    if loaded {
        requests.push(format!("bootout gui/{uid}/{}", timer_label()));
    }
    let file = job_files(home).remove(0);
    requests.push(format!("bootstrap gui/{uid} {}", file.display()));
    requests
}

/// What the service manager is asked to take a loaded job away.
fn unload_requests(home: &std::path::Path) -> Vec<String> {
    use std::os::unix::fs::MetadataExt;
    if !cfg!(target_os = "macos") {
        return vec![
            String::from("--user disable --now scribe-work.timer"),
            String::from("--user daemon-reload"),
        ];
    }
    let uid = std::fs::metadata(home).unwrap().uid();
    vec![
        format!("print gui/{uid}/{}", timer_label()),
        format!("bootout gui/{uid}/{}", timer_label()),
    ]
}

/// Run a `summaries` command with `--json` and return its exit code, what
/// it printed and its stderr.
fn timer_switch(setup: &Setup, on: bool) -> (Option<i32>, Value, String) {
    let args: &[&str] = if on {
        &["summary", "on", "--yes", "--json"]
    } else {
        &["summary", "off", "--json"]
    };
    let out = switched(setup, args);
    let printed = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code(), printed, text(&out.stderr))
}

/// Where Claude Code's switch stands, as a worker finds it: `never_set`,
/// `off`, or `on` for a worker that goes to work.
fn stands(setup: &Setup) -> String {
    let worker = switched(setup, &["summary", "run", "--json"]);
    let report: Value = serde_json::from_slice(&worker.stdout).unwrap();
    match report["status"].as_str().unwrap() {
        position @ ("never_set" | "off") => position.to_owned(),
        _ => String::from("on"),
    }
}

/// The word a failing request holds on this platform: the one that loads.
fn loading_word() -> &'static str {
    if cfg!(target_os = "macos") {
        "bootstrap"
    } else {
        "enable"
    }
}

#[test]
fn summaries_on_installs_one_job_and_off_removes_it() {
    let setup = Setup::new();
    let home = setup.fx.home();
    let files = job_files(&home);

    let (code, said, _) = timer_switch(&setup, true);
    assert_eq!(code, Some(0));
    assert_eq!(said["timer"], support::timer_loaded());
    assert_eq!(setup.fx.asked(), load_requests(&home, false));
    // The job runs this scribe, on this store, as the worker, by full
    // paths.
    let job = std::fs::read_to_string(&files[0]).unwrap();
    for part in [
        support::BIN,
        setup.fx.root().to_str().unwrap(),
        "--root",
        "summary",
        "run",
    ] {
        assert!(job.contains(part), "{part}: {job}");
    }
    assert!(files.iter().all(|file| file.is_file()), "{files:?}");

    // On again reads the file anew: still one job, loaded again.
    let (code, said, _) = timer_switch(&setup, true);
    assert_eq!((code, &said["timer"]), (Some(0), &support::timer_loaded()));
    let mut asked = load_requests(&home, false);
    asked.extend(load_requests(&home, true));
    assert_eq!(setup.fx.asked(), asked);
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), job);

    // Off unloads it and leaves no file; off again asks nothing.
    let (code, said, told) = timer_switch(&setup, false);
    assert_eq!(code, Some(0), "{told}");
    assert_eq!(said["timer"]["state"], "none", "{said}");
    asked.extend(unload_requests(&home));
    assert_eq!(setup.fx.asked(), asked);
    assert!(files.iter().all(|file| !file.exists()), "{files:?}");
    let (code, said, _) = timer_switch(&setup, false);
    assert_eq!((code, &said["timer"]["state"]), (Some(0), &json!("none")));
    assert_eq!(setup.fx.asked(), asked);

    // The service manager gets none of this command's environment but
    // what it needs to reach the user's session.
    let environment =
        std::fs::read_to_string(setup.fx.elsewhere("service-manager").join("environment")).unwrap();
    for name in environment.split_whitespace() {
        assert!(
            ["HOME", "PATH", "PWD", "SHLVL", "OLDPWD", "_"].contains(&name),
            "{name}"
        );
    }
}

#[test]
fn a_failed_load_leaves_summaries_on_no_file_and_a_code_with_its_fix() {
    let setup = Setup::new();
    let home = setup.fx.home();
    setup.fx.refuse(loading_word(), 5);

    let (code, said, told) = timer_switch(&setup, true);
    // The switch is set and printed; the failure is the error after it.
    assert_eq!(code, Some(1), "{told}");
    assert_eq!(said["summaries"], "on");
    let timer = &said["timer"];
    assert_eq!(
        (&timer["state"], &timer["code"]),
        (&json!("not_loaded"), &json!("timer_not_loaded")),
        "{timer}"
    );
    let detail = timer["detail"].as_str().unwrap();
    assert!(
        detail.contains(loading_word()) && detail.contains("the stand-in refuses"),
        "{detail}"
    );
    // The step says plainly which command loads the timer: after a wait
    // that ran out there may be nothing to fix.
    assert!(
        timer["fix"]
            .as_str()
            .unwrap()
            .starts_with("run `scribe summary on` again, which loads the timer"),
        "{timer}"
    );
    // launchd refuses a job while one of its name still ends, so it was
    // offered the job again, for the time the answer names, before the
    // last refusal became the answer.
    if cfg!(target_os = "macos") {
        let offers = setup
            .fx
            .asked()
            .iter()
            .filter(|request| request.starts_with("bootstrap "))
            .count();
        assert!(offers > 2, "launchd was offered the job {offers} times");
        assert!(
            detail.ends_with("; launchd was asked again for 25s"),
            "{detail}"
        );
    }
    let error: Value = serde_json::from_str(told.lines().last().unwrap()).unwrap();
    assert_eq!(error["code"], "timer_not_loaded", "{told}");
    let message = error["error"].as_str().unwrap();
    assert!(
        message.contains("summaries are on, but no timer runs")
            && message.contains("scribe summary run"),
        "{message}"
    );
    // No file is left to start a job at the next login.
    assert!(job_files(&home).iter().all(|file| !file.exists()));
    assert_eq!(stands(&setup), "on");

    // Once the service manager agrees, on again installs it.
    std::fs::remove_file(setup.fx.elsewhere("service-manager").join("refuse")).unwrap();
    let (code, said, _) = timer_switch(&setup, true);
    assert_eq!((code, &said["timer"]), (Some(0), &support::timer_loaded()));
    assert!(job_files(&home).iter().all(|file| file.is_file()));
}

/// launchd answers an unloading before the old job is gone, and refuses a
/// job of the same name until then: seen on a hosted runner, where
/// `summary on` during a call lost the timer (docs/design/worker/2_design.md
/// §2). The job is offered again until launchd takes it, whoever unloaded
/// the old one: this command, or `summary off` right before it.
#[cfg(target_os = "macos")]
#[test]
fn a_job_that_launchd_refuses_while_the_old_one_ends_is_offered_again() {
    let setup = Setup::new();
    let home = setup.fx.home();
    assert_eq!(timer_switch(&setup, true).0, Some(0));
    let offered_again = |case: &str, mut expected: Vec<String>| {
        let before = setup.fx.asked().len();
        let (code, said, told) = timer_switch(&setup, true);
        assert_eq!(
            (code, &said["timer"]),
            (Some(0), &support::timer_loaded()),
            "{case}: {told}"
        );
        // The offer that was refused twice, and the third that was taken.
        let offer = expected.pop().unwrap();
        expected.extend([offer.clone(), offer.clone(), offer]);
        assert_eq!(setup.fx.asked().split_off(before), expected, "{case}");
        assert!(job_files(&home).iter().all(|file| file.is_file()), "{case}");
    };

    setup.fx.refuse_each(&[("bootstrap", 5, Some(2))]);
    offered_again("this command unloaded the job", load_requests(&home, true));

    assert_eq!(timer_switch(&setup, false).0, Some(0));
    setup.fx.refuse_each(&[("bootstrap", 5, Some(2))]);
    offered_again(
        "summaries off unloaded it right before",
        load_requests(&home, false),
    );

    // A job that is ending already may refuse its unloading as well. That
    // does not end the load.
    setup
        .fx
        .refuse_each(&[("bootout", 36, None), ("bootstrap", 5, Some(2))]);
    offered_again(
        "launchd refuses to unload a job that ends",
        load_requests(&home, true),
    );
}

#[test]
fn a_built_scribe_without_a_stand_in_loads_nothing_and_still_turns_summaries_off() {
    let setup = Setup::new();
    let home = setup.fx.home();
    let bare = |args: &[&str]| {
        let mut command = setup.fx.cmd(args);
        command.env_remove(support::SERVICE_MANAGER);
        setup.fx.check(&mut command, Capture)
    };
    let stands = || stands(&setup);

    // On without a stand-in is refused before anything is written.
    let refused = bare(&["summary", "on", "--yes"]);
    assert_eq!(refused.status.code(), Some(2));
    let told = text(&refused.stderr);
    assert!(told.contains("SCRIBE_SERVICE_MANAGER"), "{told}");
    assert_eq!(stands(), "never_set");
    assert!(job_files(&home).iter().all(|file| !file.exists()));
    // So is one that names no file by a full path, including the empty string.
    for value in ["manager", ""] {
        let mut unusable = setup.fx.cmd(&["summary", "on", "--yes"]);
        unusable.env(support::SERVICE_MANAGER, value);
        let refused = setup.fx.check(&mut unusable, Capture);
        assert_eq!(refused.status.code(), Some(2), "{value:?}");
        let told = text(&refused.stderr);
        assert!(
            told.contains("SCRIBE_SERVICE_MANAGER") && told.contains("not the full path"),
            "{value:?}: {told}"
        );
        assert_eq!(stands(), "never_set", "{value:?}");
        assert!(setup.fx.asked().is_empty(), "{value:?}");
    }

    // Off is never refused. With a job in place and no stand-in, the
    // switch is set, the files go, and the command says what it could not
    // do.
    assert_eq!(timer_switch(&setup, true).0, Some(0));
    let asked = setup.fx.asked();
    let off = bare(&["summary", "off", "--json"]);
    assert_eq!(off.status.code(), Some(0), "{}", text(&off.stderr));
    let said: Value = serde_json::from_slice(&off.stdout).unwrap();
    assert_eq!(said["summaries"], "off");
    assert_eq!(said["timer"]["code"], "timer_not_unloaded", "{said}");
    assert!(
        text(&off.stderr).contains("was not unloaded"),
        "{}",
        text(&off.stderr)
    );
    assert_eq!(stands(), "off");
    assert!(job_files(&home).iter().all(|file| !file.exists()));
    assert_eq!(setup.fx.asked(), asked);
}

#[test]
fn the_job_of_another_store_that_still_exists_is_left_alone() {
    let setup = Setup::new();
    let home = setup.fx.home();
    let other = setup.fx.elsewhere("other-root");
    let in_other = |args: &[&str]| {
        let mut command = setup.fx.cmd(args);
        command.env("SCRIBE_ROOT", &other).env("PATH", &setup.path);
        let out = setup.fx.check(&mut command, Capture);
        let printed: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        (out.status.code(), printed, text(&out.stderr))
    };

    // The other store gets the user's one job first.
    let (code, said, told) = in_other(&["summary", "on", "--yes", "--json"]);
    assert_eq!(
        (code, &said["timer"]),
        (Some(0), &support::timer_loaded()),
        "{told}"
    );
    let job = std::fs::read_to_string(&job_files(&home)[0]).unwrap();
    assert!(job.contains(other.to_str().unwrap()), "{job}");
    let asked = setup.fx.asked();

    // This store's switch is set, and it is told that it gets no timer.
    let (code, said, told) = timer_switch(&setup, true);
    assert_eq!(code, Some(0), "{told}");
    assert_eq!(said["summaries"], "on");
    let timer = &said["timer"];
    assert_eq!(timer["code"], "timer_other_store", "{timer}");
    assert!(
        timer["detail"]
            .as_str()
            .unwrap()
            .contains(other.to_str().unwrap()),
        "{timer}"
    );
    assert!(
        told.contains("no timer starts `scribe summary run` for this store"),
        "{told}"
    );
    // Neither on nor off here touches the other store's job.
    let (code, said, _) = timer_switch(&setup, false);
    assert_eq!((code, &said["timer"]["state"]), (Some(0), &json!("none")));
    assert_eq!(std::fs::read_to_string(&job_files(&home)[0]).unwrap(), job);
    assert_eq!(setup.fx.asked(), asked);

    // A job whose store is gone holds nobody's place.
    std::fs::remove_dir_all(&other).unwrap();
    let (code, said, _) = timer_switch(&setup, true);
    assert_eq!((code, &said["timer"]), (Some(0), &support::timer_loaded()));
    let job = std::fs::read_to_string(&job_files(&home)[0]).unwrap();
    assert!(job.contains(setup.fx.root().to_str().unwrap()), "{job}");
}

#[test]
fn a_root_no_job_file_can_carry_changes_nothing() {
    let setup = Setup::new();
    // A line break could add a line to a unit or a key to an agent's file.
    let hostile = setup.fx.elsewhere("a\nExecStartPre=sh");
    let mut command = setup.fx.cmd(&["summary", "on", "--yes"]);
    command
        .env("SCRIBE_ROOT", &hostile)
        .env("PATH", &setup.path);
    let refused = setup.fx.check(&mut command, Capture);
    assert_eq!(refused.status.code(), Some(2), "{}", text(&refused.stderr));
    assert!(
        text(&refused.stderr).contains("no timer can be written"),
        "{}",
        text(&refused.stderr)
    );
    assert!(
        job_files(&setup.fx.home())
            .iter()
            .all(|file| !file.exists())
    );
    assert!(setup.fx.asked().is_empty());
}

/// A link where one of the job's files belongs is the user's: it is never
/// written through and never deleted, and the answer names it. What it
/// leads to stays as it was, which may be another store's job. Of the
/// job's other files none is left: those this command wrote are deleted
/// again, and the ones after the link were never written.
#[test]
fn a_link_where_the_job_file_belongs_is_never_written_through() {
    for place in 0..job_files(std::path::Path::new("/")).len() {
        let setup = Setup::new();
        let files = job_files(&setup.fx.home());
        let file = &files[place];
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let target = setup.fx.elsewhere("another-file");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, "kept").unwrap();
        std::os::unix::fs::symlink(&target, file).unwrap();

        let (code, said, told) = timer_switch(&setup, true);
        assert_eq!(code, Some(1), "{told}");
        assert_eq!(said["timer"]["code"], "timer_not_loaded", "{said}");
        let detail = said["timer"]["detail"].as_str().unwrap();
        assert!(
            detail.contains("link") && detail.contains(file.to_str().unwrap()),
            "{detail}"
        );
        // The link and what it points at are as they were, no other file
        // of the job is left, and the service manager was asked to load
        // nothing.
        assert_eq!(std::fs::read_link(file).unwrap(), target, "file {place}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept");
        for other in files.iter().filter(|other| *other != file) {
            assert!(other.symlink_metadata().is_err(), "{}", other.display());
        }
        let asked = setup.fx.asked();
        assert!(
            asked
                .iter()
                .all(|request| !request.contains(loading_word())),
            "{asked:?}"
        );
    }
}

/// On Linux a load that fails once systemd was asked to start the timer
/// at every login takes that back before the unit files are deleted (§2):
/// systemd keeps a link of its own for an enabled unit and removes it only
/// while the unit's file is there. A disable that fails as well changes
/// neither the code nor the step, and a load that fails before the timer
/// was enabled asks for no disable.
#[cfg(target_os = "linux")]
#[test]
fn a_load_that_fails_after_enable_takes_the_timer_out_of_every_login() {
    let setup = Setup::new();
    let home = setup.fx.home();
    setup.fx.service_manager();
    let manager = setup.fx.elsewhere("service-manager");
    std::fs::write(manager.join("links"), "").unwrap();
    let wanted = home.join(".config/systemd/user/timers.target.wants/scribe-work.timer");
    let refusing = |words: &str| {
        std::fs::write(manager.join("refuse"), words).unwrap();
        let before = setup.fx.asked().len();
        let (code, said, told) = timer_switch(&setup, true);
        assert_eq!(code, Some(1), "{told}");
        assert!(job_files(&home).iter().all(|file| !file.exists()));
        (said["timer"].clone(), setup.fx.asked().split_off(before))
    };

    let (restart, asked) = refusing("restart 5\n");
    assert_eq!(restart["code"], "timer_not_loaded", "{restart}");
    assert!(
        restart["detail"].as_str().unwrap().contains("restart"),
        "{restart}"
    );
    assert_eq!(
        asked,
        [
            "--user daemon-reload",
            "--user enable scribe-work.timer",
            "--user restart scribe-work.timer",
            "--user disable --now scribe-work.timer",
            "--user daemon-reload",
        ]
    );
    assert!(
        wanted.symlink_metadata().is_err(),
        "systemd's own link is left"
    );

    // A disable that fails as well: the same answer.
    let (both, asked) = refusing("restart 5\ndisable 6\n");
    assert_eq!(both, restart);
    assert!(asked.iter().any(|request| request.contains("disable")));

    // Before the timer was enabled there is nothing to take back.
    let (early, asked) = refusing("daemon-reload 5\n");
    assert_eq!(early["code"], "timer_not_loaded", "{early}");
    assert_eq!(asked, ["--user daemon-reload", "--user daemon-reload"]);
}

/// `summary on --json` with `PATH` and `env`, as its exit code, what it
/// printed and its stderr.
fn on_from_a_shell(setup: &Setup, env: &[(&str, &str)]) -> (Option<i32>, Value, String) {
    let mut command = setup.fx.cmd(&["summary", "on", "--yes", "--json"]);
    command.env("PATH", &setup.path).envs(env.iter().copied());
    let out = setup.fx.check(&mut command, Capture);
    let printed = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code(), printed, text(&out.stderr))
}

/// `summary on` records the provider's launcher by its full path and the
/// folders and trust store its shell names, says each by name and path, and
/// writes those into the job with the home folder. The job gets nothing
/// else of the shell: no proxy, no locale, no folder of the user's on its
/// `PATH`, and never a variable that `[redact] env` names, whose lack in
/// the timer's worker it tells with the three ways out, the one without a
/// price first. Running it again records anew, and a path no job can carry
/// changes nothing.
#[test]
fn summaries_on_records_what_the_job_needs_and_the_job_has_that_alone() {
    let setup = Setup::new();
    provider(&setup, "exit 1");
    setup.config("[redact]\nenv = [\"SSL_CERT_DIR\", \"SCRIBE_TEST_SECRET\"]\n");
    let path_of = |path: PathBuf| path.to_str().unwrap().to_owned();
    let home = path_of(setup.fx.home());
    let launcher = path_of(setup.fx.elsewhere("bin").join("claude"));
    let state = path_of(setup.fx.elsewhere("claude state"));
    let trust = path_of(setup.fx.elsewhere("ca.pem"));
    let secret = ("SCRIBE_TEST_SECRET", "invented-secret-value-123456");

    let (code, said, told) = on_from_a_shell(
        &setup,
        &[
            ("CLAUDE_CONFIG_DIR", &state),
            ("SSL_CERT_FILE", &trust),
            ("SSL_CERT_DIR", "/invented/masked-folder"),
            ("CODEX_HOME", ""),
            (
                "HTTPS_PROXY",
                "http://user:invented-password@proxy.invalid:8080",
            ),
            ("NO_PROXY", "localhost"),
            ("LANG", "C"),
            secret,
        ],
    );
    assert_eq!(code, Some(0), "{told}");
    assert_eq!(
        said["recorded"],
        json!({
            "launcher": launcher,
            "paths": [
                {"name": "CLAUDE_CONFIG_DIR", "path": state},
                {"name": "HOME", "path": home},
                {"name": "SSL_CERT_FILE", "path": trust},
            ],
        })
    );
    assert_eq!(
        said["timer_lacks"],
        json!(["SSL_CERT_DIR", "SCRIBE_TEST_SECRET"])
    );
    for part in [
        format!("`claude` at {launcher}"),
        format!("CLAUDE_CONFIG_DIR={state}"),
        format!("HOME={home}"),
        format!("SSL_CERT_FILE={trust}"),
        String::from("[redact] env names SSL_CERT_DIR, SCRIBE_TEST_SECRET"),
        String::from("redact_env_unset"),
    ] {
        assert!(told.contains(&part), "{part}: {told}");
    }
    let ways = [
        "from a shell that has",
        "service manager (",
        "no longer masks",
    ]
    .map(|way| told.find(way).unwrap_or_else(|| panic!("{way}: {told}")));
    assert!(ways.is_sorted(), "{told}");

    let job_file = job_files(&setup.fx.home()).remove(0);
    let job = std::fs::read_to_string(&job_file).unwrap();
    for part in [&home, &state, &trust, "/usr/bin:/bin"] {
        assert!(job.contains(part), "{part}: {job}");
    }
    let bin = path_of(setup.fx.elsewhere("bin"));
    for absent in [
        bin.as_str(),
        "masked-folder",
        "SSL_CERT_DIR",
        "invented-secret",
        "SCRIBE_TEST_SECRET",
        "invented-password",
        "proxy.invalid",
        "PROXY",
        "LANG",
        "CODEX_HOME",
    ] {
        assert!(!job.contains(absent), "{absent}: {job}");
    }
    for absent in ["masked-folder", "invented-secret", "invented-password"] {
        assert!(!told.contains(absent) && !said.to_string().contains(absent));
    }

    // A path that is not a full one would mean another file to the job:
    // nothing is recorded, written or asked.
    let asked = setup.fx.asked();
    let (code, _, told) = on_from_a_shell(&setup, &[("SSL_CERT_FILE", "certs/ca.pem"), secret]);
    assert_eq!(code, Some(2), "{told}");
    assert!(
        told.contains("no timer can be written") && told.contains("SSL_CERT_FILE"),
        "{told}"
    );
    assert_eq!(std::fs::read_to_string(&job_file).unwrap(), job);
    assert_eq!(setup.fx.asked(), asked);

    // From a shell that names none of them: recorded anew, and the job
    // follows.
    let (code, said, told) = on_from_a_shell(&setup, &[secret]);
    assert_eq!(code, Some(0), "{told}");
    assert_eq!(
        said["recorded"]["paths"],
        json!([{"name": "HOME", "path": home}])
    );
    let job = std::fs::read_to_string(&job_file).unwrap();
    assert!(
        job.contains(&home) && !job.contains(&state) && !job.contains(&trust),
        "{job}"
    );
}

/// `scribe summary run --json` as the job starts it: the system's folders on
/// `PATH` and no folder of the user's.
fn work_from_the_job(setup: &Setup) -> Value {
    let mut command = work_command(setup);
    let out = command.env("PATH", "/usr/bin:/bin").output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// A worker that the job starts has no folder of the user's on its `PATH`.
/// It runs the launcher that `summary on` recorded. Once that is gone it
/// ends with `provider_missing` before a call is counted and says how to
/// record anew, and the chat stays due. `scribe status` then gives that
/// step and not the check, which looks on the shell's `PATH` and would
/// find every part in order; the step mends it.
#[test]
fn a_worker_with_the_jobs_path_runs_the_recorded_launcher() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    provider(&setup, &printed(&work_answer()));
    set_summaries(&setup, &["on"]);
    let launcher = setup.fx.elsewhere("bin").join("claude");
    let moved = setup.fx.elsewhere("moved");
    std::fs::create_dir(&moved).unwrap();

    // Claude Code is installed in another place.
    std::fs::rename(&launcher, moved.join("claude")).unwrap();
    let report = work_from_the_job(&setup);
    assert_eq!(report["code"], "provider_missing", "{report}");
    let detail = report["detail"].as_str().unwrap();
    assert!(
        detail.contains(launcher.to_str().unwrap()) && detail.contains("`scribe summary on`"),
        "{detail}"
    );
    assert_eq!((&report["calls"], calls_counted(&setup)), (&json!(0), 0));

    let found = status(&setup);
    assert_eq!(found["problem"], "provider_missing", "{found}");
    let steps = found["next"].as_array().unwrap();
    assert!(
        steps[0].as_str().unwrap().ends_with(": scribe summary on"),
        "{found}"
    );
    assert!(
        steps
            .iter()
            .all(|step| !step.as_str().unwrap().contains("--check")),
        "{found}"
    );
    let mut path = moved.into_os_string();
    path.push(":/usr/bin:/bin");
    let on = setup
        .fx
        .cmd(&["summary", "on", "--yes"])
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(on.status.success(), "{}", text(&on.stderr));
    let report = work_from_the_job(&setup);
    assert_eq!(
        (&report["written"], &report["code"]),
        (&json!(1), &Value::Null),
        "{report}"
    );
    assert_eq!(said(&setup)["title"], "Defining crew levels");
    assert_eq!(status(&setup)["problem"], Value::Null);
}

/// A store written before anything was recorded for the worker, version
/// 35, with summaries on. A worker's first write upgrades it and records
/// nothing: the worker goes on finding the provider on `PATH`, as it did,
/// so one that the job starts finds none.
#[test]
fn a_store_from_before_the_record_finds_the_provider_on_path_as_before() {
    let setup = Setup::new();
    if !work_ready(&setup) {
        return;
    }
    provider(&setup, &printed(&work_answer()));
    set_summaries(&setup, &["on"]);
    support::sql(
        &setup.fx.root(),
        "DROP TABLE summary_setups; DROP TABLE summary_setup_paths; DROP TABLE summary_ends;
         DROP TABLE summary_looks; DROP TABLE summary_profile;
         DROP TABLE summary_questions;
         PRAGMA user_version = 35;",
    );
    let recorded = || -> (i64, i64) {
        let conn = rusqlite::Connection::open_with_flags(
            setup.fx.root().join("scribe.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let version = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        let rows = conn
            .query_row(
                "SELECT (SELECT count(*) FROM summary_setups)
                      + (SELECT count(*) FROM summary_setup_paths)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        (version, rows)
    };

    let report = work_from_the_job(&setup);
    assert_eq!(report["code"], "provider_missing", "{report}");
    assert!(
        report["detail"].as_str().unwrap().contains("on PATH"),
        "{report}"
    );
    assert_eq!(recorded(), (41, 0));

    let report = work(&setup);
    assert_eq!(report["written"], 1, "{report}");
    assert_eq!(recorded(), (41, 0));
}

/// The switch is written before the service manager is asked for anything:
/// a stand-in that reads `scribe status` while it is asked to load the job
/// finds summaries on, and while it is asked to take the job away finds
/// them off. A service manager that takes its time or fails therefore
/// never holds a switch back, and a worker sees an off from then on.
#[test]
fn the_switch_is_written_before_the_service_manager_is_asked() {
    let setup = Setup::new();
    let dir = setup.fx.elsewhere("watching-manager");
    std::fs::create_dir_all(&dir).unwrap();
    // Asked to load or to take away, it notes where the switch stands,
    // as another process reads it.
    let script = format!(
        "#!/bin/sh\n\
         case \"$*\" in\n\
         *bootstrap*|*enable*) seen=load ;;\n\
         *bootout*|*disable*) seen=unload ;;\n\
         *print*) [ -f '{dir}/loaded' ] || exit 113; exit 0 ;;\n\
         *) exit 0 ;;\n\
         esac\n\
         : > '{dir}/loaded'\n\
         HOME='{home}' SCRIBE_ROOT='{root}' SCRIBE_SERVICE_MANAGER='{standin}' \
         '{bin}' status --json > \"{dir}/$seen\" 2>&1\n\
         exit 0\n",
        dir = dir.display(),
        home = setup.fx.home().display(),
        root = setup.fx.root().display(),
        standin = setup.fx.service_manager().display(),
        bin = support::BIN,
    );
    let manager = dir.join("manager");
    std::fs::write(&manager, script).unwrap();
    std::fs::set_permissions(
        &manager,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
    )
    .unwrap();
    let seen = |name: &str| -> Value {
        let found: Value = serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap()).unwrap();
        found["worker"]["summaries"].clone()
    };

    for (args, name, stands) in [
        (&["summary", "on", "--yes"][..], "load", "on"),
        (&["summary", "off"][..], "unload", "off"),
    ] {
        let out = setup
            .fx
            .cmd(args)
            .env("SCRIBE_SERVICE_MANAGER", &manager)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(seen(name), stands, "asked to {name}");
    }
}

/// Run `scribe init` for Claude Code in a project of the fixture, as
/// `scribe update` runs it with the new binary, and return its report and
/// its stderr. It never fails for what it finds about the timer.
fn init_as_update_runs_it(setup: &Setup) -> (Value, String) {
    let project = setup.fx.elsewhere("project");
    setup.fx.create_private_dir_all(&project);
    let path = setup.fx.fake_program("claude", "#!/bin/sh\nexit 0\n");
    let target = project.to_str().unwrap();
    let out = setup
        .fx
        .cmd(&[
            "--provider",
            "claude-code",
            "--json",
            "init",
            "--target",
            target,
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    (
        serde_json::from_slice(&out.stdout).unwrap(),
        text(&out.stderr),
    )
}

/// Recreate the command written by the release before `summary run`.
fn job_of_another_version(home: &std::path::Path) {
    let file = job_files(home).remove(0);
    let job = std::fs::read_to_string(&file).unwrap();
    let old = if cfg!(target_os = "macos") {
        job.replace(
            "<string>summary</string>\n        <string>run</string>",
            "<string>work</string>",
        )
    } else {
        job.replace(" summary run\n", " work\n")
    };
    assert_ne!(old, job, "{job}");
    std::fs::write(&file, old).unwrap();
}

/// A previously installed timer can run before the first refresh.
#[test]
fn old_worker_invocation_still_runs_and_names_the_replacement() {
    let setup = Setup::new();
    let old = switched(&setup, &["work", "--json"]);
    let new = switched(&setup, &["summary", "run", "--json"]);
    assert!(old.status.success() && new.status.success());
    assert!(text(&old.stderr).contains("scribe summary run"));
    let report = |out: &[u8]| serde_json::from_slice::<Value>(out).unwrap();
    assert_eq!(report(&old.stdout)["status"], report(&new.stdout)["status"]);
    assert_eq!(report(&old.stdout)["status"], "never_set");
}

/// Read the raw JSONL lines of `audit.jsonl` (preserving `phase` and `id`).
fn raw_audit_lines(path: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// Without a project there is no init child to move the old invocation.
#[test]
fn update_rewrites_the_previous_worker_even_without_a_project() {
    let setup = Setup::new();
    let home = setup.fx.home();
    let job = job_files(&home).remove(0);
    let update_audit = || -> Vec<Value> {
        support::audit_lines(&setup.fx.root())
            .into_iter()
            .filter(|line| line["command"] == "update")
            .collect()
    };
    let update = || {
        let out = switched(
            &setup,
            &[
                "update",
                "--version",
                env!("CARGO_PKG_VERSION"),
                "--target",
                home.to_str().unwrap(),
                "--json",
            ],
        );
        assert!(out.status.success(), "{}", text(&out.stderr));
    };
    update();
    assert!(!job.exists());
    assert!(update_audit().is_empty());
    assert_eq!(timer_switch(&setup, true).0, Some(0));
    let expected = std::fs::read_to_string(&job).unwrap();
    job_of_another_version(&home);
    let mut asked = setup.fx.asked();
    update();
    assert_eq!(std::fs::read_to_string(&job).unwrap(), expected);
    asked.extend(load_requests(&home, true));
    assert_eq!(setup.fx.asked(), asked);
    let settled = update_audit();
    assert_eq!(settled.len(), 1, "{settled:?}");
    assert_eq!(settled[0]["status"], "success", "{settled:?}");
    assert_eq!(
        settled[0]["target"],
        env!("CARGO_PKG_VERSION"),
        "{settled:?}"
    );
    update();
    assert_eq!(setup.fx.asked(), asked);
    assert_eq!(update_audit().len(), 1);
}

/// Timer-only reconciliation in `scribe update` must commit its audit start
/// before writing job files or calling the service manager, settle its outcome
/// after finishing, refuse without touching the timer or manager when audit
/// admission fails, and keep `--check` read-only.
#[test]
fn update_timer_refresh_requires_admitted_audit_before_writing_or_loading() {
    let setup = Setup::new();
    let home = setup.fx.home();
    let job = job_files(&home).remove(0);
    let root = setup.fx.root();
    let audit_path = root.join("audit.jsonl");

    assert_eq!(timer_switch(&setup, true).0, Some(0));
    let expected = std::fs::read_to_string(&job).unwrap();
    job_of_another_version(&home);
    let stale = std::fs::read_to_string(&job).unwrap();
    let asked = setup.fx.asked();

    let watch_dir = setup.fx.elsewhere("update-audit-watch");
    setup.fx.create_private_dir_all(&watch_dir);
    let snapshot = watch_dir.join("audit-at-first-request");
    let script = format!(
        "#!/bin/sh\n\
         if [ ! -f '{snapshot}' ]; then\n\
           if [ -f '{audit}' ]; then cp '{audit}' '{snapshot}'; else : > '{snapshot}'; fi\n\
         fi\n\
         exec '{standin}' \"$@\"\n",
        snapshot = snapshot.display(),
        audit = audit_path.display(),
        standin = setup.fx.service_manager().display(),
    );
    let manager = watch_dir.join("manager");
    std::fs::write(&manager, script).unwrap();
    std::fs::set_permissions(
        &manager,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
    )
    .unwrap();
    let run_update = |extra: &[&str]| {
        let mut args = vec![
            "update",
            "--version",
            env!("CARGO_PKG_VERSION"),
            "--target",
            home.to_str().unwrap(),
            "--json",
        ];
        args.extend_from_slice(extra);
        setup
            .fx
            .cmd(&args)
            .env(support::SERVICE_MANAGER, &manager)
            .env("PATH", &setup.path)
            .output()
            .unwrap()
    };

    // Save the audit log from `summary on` (preserving mode 0600), then block
    // new audit writes by placing a directory at `audit.jsonl`.
    let saved_audit_path = watch_dir.join("audit-saved.jsonl");
    let saved_audit = std::fs::read(&audit_path).unwrap();
    std::fs::rename(&audit_path, &saved_audit_path).unwrap();
    setup.fx.create_private_dir_all(&audit_path);

    let refused = run_update(&[]);
    assert!(!refused.status.success(), "{}", text(&refused.stderr));
    let told = text(&refused.stderr);
    let error: Value = serde_json::from_str(told.lines().last().unwrap()).unwrap();
    assert_eq!(error["code"], "audit_start_failed", "{told}");
    assert_eq!(std::fs::read_to_string(&job).unwrap(), stale);
    assert_eq!(setup.fx.asked(), asked);
    assert!(!snapshot.exists());

    // Restore the audit log. `--check` remains read-only: no job rewrite,
    // no service-manager request, and no new audit line.
    std::fs::remove_dir(&audit_path).unwrap();
    std::fs::rename(&saved_audit_path, &audit_path).unwrap();
    let checked = run_update(&["--check"]);
    assert!(checked.status.success(), "{}", text(&checked.stderr));
    assert_eq!(std::fs::read_to_string(&job).unwrap(), stale);
    assert_eq!(setup.fx.asked(), asked);
    assert!(!snapshot.exists());
    assert_eq!(std::fs::read(&audit_path).unwrap(), saved_audit);

    // Retry succeeds: a `started` line for `update` is already committed when
    // the service manager receives its first request, and the run settles a
    // paired `outcome` line after finishing.
    let retried = run_update(&[]);
    assert!(retried.status.success(), "{}", text(&retried.stderr));
    assert_eq!(std::fs::read_to_string(&job).unwrap(), expected);
    let mut expected_asked = asked;
    expected_asked.extend(load_requests(&home, true));
    assert_eq!(setup.fx.asked(), expected_asked);

    let at_first_request = raw_audit_lines(&snapshot);
    let started: Vec<&Value> = at_first_request
        .iter()
        .filter(|line| line["command"] == "update")
        .collect();
    assert_eq!(started.len(), 1, "{at_first_request:?}");
    assert_eq!(started[0]["phase"], "started", "{started:?}");
    assert_eq!(
        started[0]["target"],
        env!("CARGO_PKG_VERSION"),
        "{started:?}"
    );
    let id = started[0]["id"].as_str().unwrap().to_owned();

    let after = raw_audit_lines(&audit_path);
    let update_lines: Vec<&Value> = after
        .iter()
        .filter(|line| line["command"] == "update")
        .collect();
    assert_eq!(update_lines.len(), 2, "{update_lines:?}");
    assert_eq!(update_lines[0]["phase"], "started", "{update_lines:?}");
    assert_eq!(update_lines[0]["id"], id, "{update_lines:?}");
    assert_eq!(update_lines[1]["phase"], "outcome", "{update_lines:?}");
    assert_eq!(update_lines[1]["id"], id, "{update_lines:?}");
    assert_eq!(update_lines[1]["status"], "success", "{update_lines:?}");
    assert_eq!(
        update_lines[1]["target"],
        env!("CARGO_PKG_VERSION"),
        "{update_lines:?}"
    );
    assert_eq!(
        update_lines[1]["error_code"],
        Value::Null,
        "{update_lines:?}"
    );
}

/// `scribe update` runs the new binary's `scribe init`, which is where the
/// timer's job follows the new version (§2). It writes and loads the job
/// again only when the one installed differs from what the record says: a
/// load ends a worker that is in a run. A job that is the same is not
/// touched, and where there is no job none is installed.
#[test]
fn init_loads_the_job_again_only_when_it_is_another_versions() {
    let setup = Setup::new();
    let home = setup.fx.home();
    let files = job_files(&home);
    assert_eq!(timer_switch(&setup, true).0, Some(0));
    let job = std::fs::read_to_string(&files[0]).unwrap();
    let asked = setup.fx.asked();

    // The same job, byte for byte: nothing is asked and nothing is said.
    let (report, told) = init_as_update_runs_it(&setup);
    assert_eq!(report.get("timer"), None, "{report}");
    assert!(!told.contains("timer"), "{told}");
    assert_eq!(setup.fx.asked(), asked);

    // Another version's job: written from the record and loaded again,
    // once.
    job_of_another_version(&home);
    let (report, told) = init_as_update_runs_it(&setup);
    assert_eq!(report["timer"], support::timer_loaded(), "{report}");
    assert_eq!(
        told.matches("the timer of `scribe summary run`").count(),
        1,
        "{told}"
    );
    assert!(told.contains("written and loaded again"), "{told}");
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), job);
    let mut asked_now = asked;
    asked_now.extend(load_requests(&home, true));
    assert_eq!(setup.fx.asked(), asked_now);
    let (report, _) = init_as_update_runs_it(&setup);
    assert_eq!(report.get("timer"), None, "{report}");
    assert_eq!(setup.fx.asked(), asked_now);

    // No job: init installs none, though summaries are on.
    for file in &files {
        std::fs::remove_file(file).unwrap();
    }
    let (report, told) = init_as_update_runs_it(&setup);
    assert_eq!(report.get("timer"), None, "{report}");
    assert!(!told.contains("timer"), "{told}");
    assert!(files.iter().all(|file| !file.exists()), "{files:?}");
    assert_eq!(setup.fx.asked(), asked_now);

    // Summaries off, and a job that was left: not loaded again.
    assert_eq!(timer_switch(&setup, true).0, Some(0));
    job_of_another_version(&home);
    let left = std::fs::read_to_string(&files[0]).unwrap();
    support::sql(
        &setup.fx.root(),
        "UPDATE summary_switches SET state = 'off'",
    );
    let asked_now = setup.fx.asked();
    let (report, _) = init_as_update_runs_it(&setup);
    assert_eq!(report.get("timer"), None, "{report}");
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), left);
    assert_eq!(setup.fx.asked(), asked_now);
}

/// `scribe <args>` started as `program` for the store spelled `root`, with
/// the fixture's stand-in.
fn started_as(
    setup: &Setup,
    program: &std::path::Path,
    root: &std::path::Path,
    args: &[&str],
) -> Output {
    std::process::Command::new(program)
        .args(args)
        .env_clear()
        .env("HOME", setup.fx.home())
        .env("SCRIBE_ROOT", root)
        .env(support::SERVICE_MANAGER, setup.fx.service_manager())
        .env("PATH", &setup.path)
        .output()
        .unwrap()
}

/// The timer's job in `scribe status`, started as `program` for `root`.
fn timer_in_status(setup: &Setup, program: &std::path::Path, root: &std::path::Path) -> Value {
    let out = started_as(setup, program, root, &["status", "--json"]);
    let status: Value = serde_json::from_slice(&out.stdout).unwrap();
    status["worker"]["timer"].clone()
}

/// A scribe found through a link is the same scribe, and a root spelled
/// with a step that stays (`/./`) the same store (§2). The job that
/// `summary on` wrote under those names is this scribe's own when a hook
/// or an init starts the same file by its real path: status finds it
/// installed and init asks the service manager for nothing, so no worker
/// is ended. The file keeps the names it was written with. A name that
/// leads to another file, or to nothing, is another program's job, and so
/// is one that is no full path, though it leads to this scribe from the
/// folder the command runs in.
#[test]
fn a_job_written_through_a_link_is_this_scribes_under_its_real_path() {
    let setup = Setup::new();
    let home = setup.fx.home();
    let files = job_files(&home);
    let real = std::fs::canonicalize(support::BIN).unwrap();
    let links = setup.fx.elsewhere("links");
    std::fs::create_dir(&links).unwrap();
    let link = links.join("scribe");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    // The store refuses a root reached through a link of the user's or
    // by a step up, so its other spelling has a step that stays.
    let linked_root = PathBuf::from(format!("{}/./root", setup.fx.elsewhere("").display()));

    let on = started_as(
        &setup,
        &link,
        &linked_root,
        &["summary", "on", "--yes", "--json"],
    );
    assert_eq!(on.status.code(), Some(0), "{}", text(&on.stderr));
    let job = std::fs::read_to_string(&files[0]).unwrap();
    let asked = setup.fx.asked();
    // macOS names a program as it was started, Linux by its real path.
    let named = if cfg!(target_os = "macos") {
        &link
    } else {
        &real
    };
    assert!(job.contains(named.to_str().unwrap()), "{job}");
    assert!(job.contains(linked_root.to_str().unwrap()), "{job}");

    // By the real path and the root's own name: the same job.
    let root = setup.fx.root();
    for (program, store) in [(&real, &root), (&link, &linked_root), (&real, &linked_root)] {
        let timer = timer_in_status(&setup, program, store);
        assert_eq!(timer["state"], "installed", "{timer}");
        assert_eq!(timer["code"], Value::Null, "{timer}");
    }
    let (report, told) = init_as_update_runs_it(&setup);
    assert_eq!(report.get("timer"), None, "{report}");
    assert!(!told.contains("timer"), "{told}");
    assert_eq!(setup.fx.asked(), asked, "init asked the service manager");
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), job);

    // On again by the real path loads the job as it is spelled.
    let again = started_as(&setup, &real, &root, &["summary", "on", "--yes", "--json"]);
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), job);

    // A name that leads to another file, and one that leads to nothing.
    let other = links.join("other");
    std::os::unix::fs::symlink("/bin/sh", &other).unwrap();
    let gone = links.join("gone");
    std::os::unix::fs::symlink(links.join("nothing"), &gone).unwrap();
    for elsewhere in [&other, &gone] {
        let changed = job.replace(named.to_str().unwrap(), elsewhere.to_str().unwrap());
        assert_ne!(changed, job);
        std::fs::write(&files[0], changed).unwrap();
        let timer = timer_in_status(&setup, &real, &root);
        assert_eq!(timer["state"], "differs", "{timer}");
        assert_eq!(timer["code"], "timer_missing", "{timer}");
    }

    // A name that is no full path, read from the folder it would lead
    // somewhere from: the program's to this scribe, the root's to a folder
    // that exists. Neither is taken, so the file is nobody's job and no
    // other store's.
    let elsewhere = setup.fx.elsewhere("");
    for (full, short, from) in [
        (named.to_str().unwrap(), "scribe", &links),
        (linked_root.to_str().unwrap(), "links", &elsewhere),
    ] {
        let changed = job.replace(full, short);
        assert_ne!(changed, job);
        std::fs::write(&files[0], changed).unwrap();
        let out = std::process::Command::new(&real)
            .args(["status", "--json"])
            .current_dir(from)
            .env_clear()
            .env("HOME", &home)
            .env("SCRIBE_ROOT", &root)
            .env(support::SERVICE_MANAGER, setup.fx.service_manager())
            .env("PATH", &setup.path)
            .output()
            .unwrap();
        let status: Value = serde_json::from_slice(&out.stdout).unwrap();
        let timer = &status["worker"]["timer"];
        assert_eq!(timer["state"], "differs", "{short}: {timer}");
        assert_eq!(timer["code"], "timer_missing", "{short}: {timer}");
    }

    // Off by the real path removes the job that the link wrote.
    std::fs::write(&files[0], &job).unwrap();
    let off = started_as(&setup, &real, &root, &["summary", "off", "--json"]);
    assert_eq!(off.status.code(), Some(0), "{}", text(&off.stderr));
    assert!(files.iter().all(|file| !file.exists()), "{files:?}");
}

/// A load that fails does not fail init: it says so in one line with the
/// step that brings the timer back, leaves no job file, and `scribe
/// status` then reports that the timer is missing.
#[test]
fn an_init_that_cannot_load_the_job_again_says_so_and_does_not_fail() {
    let setup = Setup::new();
    let home = setup.fx.home();
    assert_eq!(timer_switch(&setup, true).0, Some(0));
    job_of_another_version(&home);
    setup.fx.refuse(loading_word(), 5);

    let (report, told) = init_as_update_runs_it(&setup);

    assert_eq!(report["timer"]["state"], "not_loaded", "{report}");
    assert_eq!(report["timer"]["code"], "timer_not_loaded", "{report}");
    let notices: Vec<_> = told
        .lines()
        .filter(|line| line.contains("the timer of `scribe summary run`"))
        .collect();
    assert_eq!(notices.len(), 1, "{told}");
    assert!(
        notices[0].contains("could not be loaded again, so no timer runs")
            && notices[0].contains("the stand-in refuses")
            && notices[0].contains("run `scribe summary on` again"),
        "{told}"
    );
    assert!(job_files(&home).iter().all(|file| !file.exists()));
    let status: Value =
        serde_json::from_slice(&switched(&setup, &["status", "--json"]).stdout).unwrap();
    assert_eq!(status["problem"], "timer_missing", "{status}");
}

/// The job of another store is not this store's to load again, whatever
/// it holds.
#[test]
fn init_leaves_the_job_of_another_store_alone() {
    let setup = Setup::new();
    let home = setup.fx.home();
    assert_eq!(timer_switch(&setup, true).0, Some(0));
    let file = job_files(&home).remove(0);
    let other = setup.fx.elsewhere("other-root");
    setup.fx.create_private_dir_all(&other);
    let job = std::fs::read_to_string(&file)
        .unwrap()
        .replace(setup.fx.root().to_str().unwrap(), other.to_str().unwrap());
    std::fs::write(&file, &job).unwrap();
    let asked = setup.fx.asked();

    let (report, _) = init_as_update_runs_it(&setup);

    assert_eq!(report.get("timer"), None, "{report}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), job);
    assert_eq!(setup.fx.asked(), asked);
}

/// On Linux an account that does not linger loses its timer at logout, and
/// `summary on` says so (§2). Whether this account lingers is the
/// machine's own state, read here the way systemd keeps it. On macOS the
/// notice never comes. Without a loaded job nothing is said of logout.
#[test]
fn summaries_on_says_when_the_timer_stops_at_logout() {
    let expected = support::stops_at_logout();
    let setup = Setup::new();

    let (code, said, told) = timer_switch(&setup, true);
    assert_eq!(code, Some(0), "{told}");
    assert_eq!(said["timer_stops_at_logout"], expected, "{said}");
    assert_eq!(
        told.contains("the timer stops when your last session on this machine ends"),
        expected,
        "{told}"
    );

    let (_, said, told) = timer_switch(&setup, false);
    assert_eq!(said["timer_stops_at_logout"], false, "{said}");
    assert!(!told.contains("last session"), "{told}");
    setup.fx.refuse(loading_word(), 5);
    let (_, said, told) = timer_switch(&setup, true);
    assert_eq!(said["timer_stops_at_logout"], false, "{said}");
    assert!(!told.contains("last session"), "{told}");
}
