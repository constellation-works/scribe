// The job that starts the worker (docs/design/worker/2_design.md §2): what
// `summaries on` writes and asks of the service manager, and what `off`
// takes away. Every command here names the fixture's stand-in; none can
// reach `launchctl` or `systemctl`.

/// The label of the user's one job.
fn timer_label() -> &'static str {
    "works.constellation.scribe.work"
}

/// The job's files under `home`, first the one that names the store.
fn job_files(home: &std::path::Path) -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![home.join(format!("Library/LaunchAgents/{}.plist", timer_label()))]
    } else {
        let units = home.join(".config/systemd/user");
        vec![
            units.join("scribe-work.service"),
            units.join("scribe-work.timer"),
        ]
    }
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
        &["summaries", "on", "--yes", "--json"]
    } else {
        &["summaries", "off", "--json"]
    };
    let out = switched(setup, args);
    let printed = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code(), printed, text(&out.stderr))
}

/// Where Claude Code's switch stands, as a worker finds it: `never_set`,
/// `off`, or `on` for a worker that goes to work.
fn stands(setup: &Setup) -> String {
    let worker = switched(setup, &["work", "--json"]);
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
        "work",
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
    assert!(
        timer["fix"]
            .as_str()
            .unwrap()
            .contains("scribe summaries on"),
        "{timer}"
    );
    let error: Value = serde_json::from_str(told.lines().last().unwrap()).unwrap();
    assert_eq!(error["code"], "timer_not_loaded", "{told}");
    let message = error["error"].as_str().unwrap();
    assert!(
        message.contains("summaries are on, but no timer runs") && message.contains("scribe work"),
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
    let refused = bare(&["summaries", "on", "--yes"]);
    assert_eq!(refused.status.code(), Some(2));
    let told = text(&refused.stderr);
    assert!(told.contains("SCRIBE_SERVICE_MANAGER"), "{told}");
    assert_eq!(stands(), "never_set");
    assert!(job_files(&home).iter().all(|file| !file.exists()));
    // So is one that names no file by a full path.
    let mut unusable = setup.fx.cmd(&["summaries", "on", "--yes"]);
    unusable.env(support::SERVICE_MANAGER, "manager");
    let refused = setup.fx.check(&mut unusable, Capture);
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(stands(), "never_set");
    assert!(setup.fx.asked().is_empty());

    // Off is never refused. With a job in place and no stand-in, the
    // switch is set, the files go, and the command says what it could not
    // do.
    assert_eq!(timer_switch(&setup, true).0, Some(0));
    let asked = setup.fx.asked();
    let off = bare(&["summaries", "off", "--json"]);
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
    let (code, said, told) = in_other(&["summaries", "on", "--yes", "--json"]);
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
        told.contains("no timer starts `scribe work` for this store"),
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
    let mut command = setup.fx.cmd(&["summaries", "on", "--yes"]);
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

#[test]
fn a_link_where_the_job_file_belongs_is_never_written_through() {
    let setup = Setup::new();
    let file = job_files(&setup.fx.home()).remove(0);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let target = setup.fx.elsewhere("another-file");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "kept").unwrap();
    std::os::unix::fs::symlink(&target, &file).unwrap();

    let (code, said, told) = timer_switch(&setup, true);
    assert_eq!(code, Some(1), "{told}");
    assert_eq!(said["timer"]["code"], "timer_not_loaded", "{said}");
    assert!(
        said["timer"]["detail"].as_str().unwrap().contains("link"),
        "{said}"
    );
    // What the link points at is as it was, and the service manager was
    // asked to load nothing.
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept");
    let asked = setup.fx.asked();
    assert!(
        asked
            .iter()
            .all(|request| !request.contains(loading_word())),
        "{asked:?}"
    );
}
