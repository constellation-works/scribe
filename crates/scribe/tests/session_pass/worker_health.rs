// What `scribe status` and the brief say of Scribe's own worker
// (docs/design/worker/2_design.md §7): the switch, the timer's job, a
// worker that is stuck, how the last one ended and the day's calls. Both
// only read: no service manager is asked and no lock is taken.

/// Keep `code` as the end of Claude Code's worker since summaries were last
/// set, as a worker that ended so keeps it.
fn worker_ended(setup: &Setup, code: Option<&str>) {
    let code = code.map_or_else(|| String::from("NULL"), |code| format!("'{code}'"));
    support::sql(
        &setup.fx.root(),
        &format!(
            "INSERT OR REPLACE INTO summary_ends (provider, code, since, changes)
             SELECT provider, {code}, '2026-12-22T10:00:00Z', changes FROM summary_switches
             WHERE provider = 'claude-code'"
        ),
    );
}

/// Put a record in the worker's lock file as the lock writes one, for a
/// worker with process id `pid` that began `minutes` ago.
fn worker_began(setup: &Setup, pid: u32, minutes: i64) {
    let began = (time::OffsetDateTime::now_utc() - time::Duration::minutes(minutes))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let locks = setup.fx.root().join("locks");
    support::private_dir_all(&locks);
    // The persisted lock label is shared with workers started before the CLI rename.
    let file = locks.join("worker.lock");
    std::fs::write(
        &file,
        format!("{{\"pid\":{pid},\"time\":\"{began}\",\"label\":\"scribe work\"}}\n"),
    )
    .unwrap();
    make_private(&file);
}

/// `scribe status` as a person reads it.
fn status_lines(setup: &Setup) -> String {
    text(&setup.run(&["status"], b"").stdout)
}

/// The line of `scribe status` that begins with `name`.
fn status_line(setup: &Setup, name: &str) -> String {
    status_lines(setup)
        .lines()
        .find(|line| line.starts_with(name))
        .map(str::to_owned)
        .unwrap_or_default()
}

/// Before the switch is ever set there is no worker to speak of. With
/// summaries on, status shows the switch, the timer's job, how the last
/// worker ended and the day's calls. An end that every later worker meets
/// is the problem, under its own code and with its own step; an ordinary
/// end is none. With summaries off, status never says that they work.
#[test]
fn status_shows_the_switch_the_timer_the_last_end_and_the_days_calls() {
    let setup = stopped();
    let never = status(&setup);
    assert_eq!(
        (&never["worker"], &never["summaries"]),
        (&Value::Null, &json!("working")),
        "{never}"
    );
    assert!(!status_lines(&setup).contains("switch:"));

    set_summaries(&setup, &["on"]);
    support::sql(
        &setup.fx.root(),
        &format!(
            "INSERT INTO summary_calls (day, calls) VALUES ('{}', 12)",
            time::OffsetDateTime::now_utc().date()
        ),
    );
    let on = status(&setup);
    let worker = &on["worker"];
    assert_eq!(
        (
            &worker["provider"],
            &worker["summaries"],
            &worker["timer"]["state"],
            &worker["timer"]["code"],
            &worker["running"],
            &worker["last_end"],
            &worker["calls_today"],
            &worker["daily_limit"],
        ),
        (
            &json!("claude-code"),
            &json!("on"),
            &json!("installed"),
            &Value::Null,
            &Value::Null,
            &Value::Null,
            &json!(12),
            &json!(200),
        ),
        "{on}"
    );
    assert_eq!(
        (&on["problem"], &on["summaries"]),
        (&Value::Null, &json!("working"))
    );
    let lines = status_lines(&setup);
    for line in [
        "summaries:    working\n",
        "switch:       claude-code on since ",
        "timer:        installed\n",
        "last end:     none yet\n",
        "calls today:  12 of 200\n",
    ] {
        assert!(lines.contains(line), "{line}: {lines}");
    }
    // The limit in force is the config's, where it sets one.
    let config = setup.fx.root().join("config.toml");
    let before = std::fs::read(&config).ok();
    let limit = |calls: u32| {
        std::fs::write(&config, format!("[summaries]\ndaily_limit = {calls}\n")).unwrap();
        make_private(&config);
    };
    limit(30);
    assert_eq!(status(&setup)["worker"]["daily_limit"], 30);
    assert!(status_lines(&setup).contains("calls today:  12 of 30\n"));
    // A config that is refused stops neither status nor the brief nor a
    // new chat's brief. No limit is in force then and none is shown;
    // status names the config as the problem, with its line and the step.
    limit(0);
    let refused = status(&setup);
    assert_eq!(
        (
            &refused["problem"],
            &refused["summaries"],
            &refused["worker"]["calls_today"],
            &refused["worker"]["daily_limit"],
            &refused["worker"]["timer"]["state"],
        ),
        (
            &json!("config_invalid"),
            &json!("stopped"),
            &json!(12),
            &Value::Null,
            &json!("installed"),
        ),
        "{refused}"
    );
    let step = refused["next"][0].as_str().unwrap();
    for part in [
        "config.toml",
        "line 2",
        "daily_limit must be a whole number",
    ] {
        assert!(step.contains(part), "{part}: {step}");
    }
    let lines = status_lines(&setup);
    assert!(
        lines.contains("summaries:    stopped (config_invalid)\n")
            && lines.contains("calls today:  12, limit unknown: the config is refused\n"),
        "{lines}"
    );
    let warned = brief(&setup);
    assert!(
        warned.contains("Scribe's config is refused (config_invalid)"),
        "{warned}"
    );
    let start = setup.hook_with_env(
        "session-start",
        &setup.payload("SessionStart"),
        "CLAUDE_CODE_ENTRYPOINT",
        "cli",
    );
    assert!(
        text(&start.stdout).contains("Scribe's config is refused (config_invalid)"),
        "{}{}",
        text(&start.stdout),
        text(&start.stderr)
    );
    // Off: the limit is as unknown, and nothing is wrong with a worker
    // that is not to run.
    set_summaries(&setup, &["off"]);
    let off = status(&setup);
    assert_eq!(
        (&off["problem"], &off["worker"]["daily_limit"]),
        (&Value::Null, &Value::Null),
        "{off}"
    );
    assert!(!brief(&setup).contains("config is refused"));
    match before {
        Some(text) => std::fs::write(&config, text).unwrap(),
        None => std::fs::remove_file(&config).unwrap(),
    }
    set_summaries(&setup, &["on"]);

    // A real worker's end: the chat has more to summarise, and there is
    // no sign-in.
    setup.append(
        ON,
        &[
            line("user", "u-more", "And one more request."),
            line("assistant", "a-more", "Done as well."),
        ],
    );
    set_sessions(&setup, "sw_due = 1");
    let report = work(&setup);
    assert_eq!(report["code"], "signin_missing", "{report}");
    let ended = status(&setup);
    assert_eq!(
        (
            &ended["problem"],
            &ended["summaries"],
            &ended["worker"]["last_end"]["code"]
        ),
        (
            &json!("signin_missing"),
            &json!("stopped"),
            &json!("signin_missing")
        ),
        "{ended}"
    );
    assert!(status_line(&setup, "summaries:").ends_with("stopped (signin_missing)"));
    assert!(status_line(&setup, "last end:").contains("signin_missing since "));

    // Each end, the problem it is and the step it gets.
    for (code, calls, problem, step) in [
        (
            Some("signin_permissions"),
            12,
            Some("signin_permissions"),
            "scribe status --check",
        ),
        (
            Some("sandbox_unavailable"),
            12,
            Some("sandbox_unavailable"),
            "scribe status --check",
        ),
        // The check looks for the provider on the shell's `PATH`, and a
        // worker runs the recorded launcher: only recording anew mends it.
        (
            Some("provider_missing"),
            12,
            Some("provider_missing"),
            ": scribe summary on",
        ),
        // What could not start is in the worker's own report.
        (
            Some("call_not_started"),
            12,
            Some("call_not_started"),
            ": scribe summary run",
        ),
        // What the provider says is shown by the check alone, and the
        // step says that the check makes a call.
        (
            Some("provider_failing"),
            12,
            Some("provider_failing"),
            "with one call of the check: scribe status --check",
        ),
        (
            Some("daily_limit"),
            200,
            Some("daily_limit"),
            "after midnight UTC",
        ),
        // The day's count is below the limit again: the day has changed.
        (Some("daily_limit"), 12, None, ""),
        (
            Some("redact_env_unset"),
            12,
            Some("redact_env_unset"),
            "[redact] env",
        ),
        (
            Some("store_newer"),
            12,
            Some("worker_failed"),
            "scribe summary run",
        ),
        (Some("window_limit"), 12, None, ""),
        (Some("worker_deadline"), 12, None, ""),
        (Some("summaries_changed"), 12, None, ""),
        (None, 12, None, ""),
    ] {
        worker_ended(&setup, code);
        support::sql(
            &setup.fx.root(),
            &format!("UPDATE summary_calls SET calls = {calls}"),
        );
        let found = status(&setup);
        assert_eq!(
            (&found["problem"], &found["worker"]["last_end"]["code"]),
            (&json!(problem), &json!(code)),
            "{code:?}: {found}"
        );
        if problem.is_some() {
            assert!(found["next"][0].as_str().unwrap().contains(step), "{found}");
            assert_eq!(found["summaries"], "stopped", "{found}");
        }
    }
    // The three ways out for a worker that lacks a masked variable's name,
    // the one without a price first.
    worker_ended(&setup, Some("redact_env_unset"));
    let ways = status(&setup)["next"].clone();
    assert!(
        ways[0].as_str().unwrap().ends_with(": scribe summary run"),
        "{ways}"
    );
    assert!(
        ways[1]
            .as_str()
            .unwrap()
            .contains("every program of your session")
    );
    assert!(
        ways[2].as_str().unwrap().contains("no longer masks"),
        "{ways}"
    );
    assert!(ways[2].as_str().unwrap().contains("config.toml"), "{ways}");
    assert!(
        !ways[2].as_str().unwrap().contains("scribe config edit"),
        "{ways}"
    );

    // An end kept before summaries were last turned on says nothing now.
    set_summaries(&setup, &["off", "on"]);
    let again = status(&setup);
    assert_eq!(
        (&again["problem"], &again["worker"]["last_end"]),
        (&Value::Null, &Value::Null),
        "{again}"
    );

    // Off: a chat was summarised here before, and status does not say
    // that summaries work.
    set_summaries(&setup, &["off"]);
    let off = status(&setup);
    assert_eq!(
        (
            &off["summaries"],
            &off["problem"],
            &off["worker"]["summaries"],
            &off["worker"]["timer"],
            &off["worker"]["last_end"],
        ),
        (
            &json!("off"),
            &Value::Null,
            &json!("off"),
            &Value::Null,
            &Value::Null
        ),
        "{off}"
    );
    assert!(off["last_success"].is_string(), "{off}");
    let lines = status_lines(&setup);
    assert!(lines.contains("summaries:    off\n"), "{lines}");
    assert!(
        lines.contains("switch:       claude-code off since "),
        "{lines}"
    );
    assert!(
        !lines.contains("working") && !lines.contains("timer:"),
        "{lines}"
    );
}

/// A recorded config refusal stops being a worker problem as soon as
/// status can read the repaired config, without waiting for another run.
#[test]
fn status_clears_config_invalid_end_after_config_is_repaired() {
    let setup = stopped();
    set_summaries(&setup, &["on"]);
    let config = setup.fx.root().join("config.toml");
    std::fs::write(&config, "[summaries]\ndaily_limit = 0\n").unwrap();
    make_private(&config);
    worker_ended(&setup, Some("config_invalid"));

    let refused = status(&setup);
    assert_eq!(refused["problem"], "config_invalid", "{refused}");
    assert_eq!(refused["summaries"], "stopped", "{refused}");
    assert!(refused["next"][0].as_str().unwrap().contains("config.toml"));

    std::fs::write(&config, "[summaries]\ndaily_limit = 200\n").unwrap();
    make_private(&config);
    let repaired = status(&setup);
    assert_eq!(
        (
            &repaired["problem"],
            &repaired["summaries"],
            &repaired["worker"]["last_end"]["code"],
            &repaired["worker"]["daily_limit"],
        ),
        (
            &Value::Null,
            &json!("working"),
            &json!("config_invalid"),
            &json!(200),
        ),
        "{repaired}"
    );
}

/// With summaries on, a job that is not there, or not the one this scribe
/// writes from the record, is `timer_missing` in status and in the brief,
/// with the command that installs it. Both find it by reading the job's
/// files: the service manager is asked nothing and the store is not
/// written. With summaries off or never set nothing is said.
#[test]
fn a_job_that_is_missing_or_not_this_scribes_is_timer_missing() {
    let setup = Setup::new();
    let files = job_files(&setup.fx.home());
    quiet(&setup, "never set");
    assert_eq!(setup.fx.asked(), Vec::<String>::new());

    set_summaries(&setup, &["on"]);
    let asked = setup.fx.asked();
    let job = std::fs::read(&files[0]).unwrap();
    quiet(&setup, "installed");

    let missing = |case: &str, state: &str| {
        let before = support::snapshot(&setup.fx.root());
        let found = status(&setup);
        assert_eq!(
            (
                &found["problem"],
                &found["summaries"],
                &found["worker"]["timer"]["state"],
                &found["worker"]["timer"]["code"],
            ),
            (
                &json!("timer_missing"),
                &json!("no_timer"),
                &json!(state),
                &json!("timer_missing")
            ),
            "{case}: {found}"
        );
        let step = found["next"][0].as_str().unwrap().to_owned();
        assert!(step.ends_with(": scribe summary on"), "{case}: {step}");
        let line = status_line(&setup, "timer:");
        assert!(line.contains("(timer_missing) · "), "{case}: {line}");
        let warned = brief(&setup);
        assert!(warned.contains("(timer_missing)"), "{case}: {warned}");
        assert!(warned.contains("Run `scribe status`"), "{case}: {warned}");
        assert_eq!(support::snapshot(&setup.fx.root()), before, "{case}");
        assert_eq!(
            setup.fx.asked(),
            asked,
            "{case}: the service manager was asked"
        );
    };

    // Another program, or another shape: one byte more is enough.
    let mut other = job.clone();
    other.push(b'\n');
    std::fs::write(&files[0], &other).unwrap();
    missing("differs", "differs");
    // A job that runs a store which is gone is nobody's, and not this one.
    let gone = text(&job).replace(
        setup.fx.root().to_str().unwrap(),
        setup.fx.elsewhere("gone").to_str().unwrap(),
    );
    std::fs::write(&files[0], gone).unwrap();
    missing("a store that is gone", "differs");
    for file in &files {
        std::fs::remove_file(file).unwrap();
    }
    missing("no file", "none");

    // The step puts it right.
    set_summaries(&setup, &["on"]);
    assert_eq!(std::fs::read(&files[0]).unwrap(), job);
    quiet(&setup, "installed again");

    // Installed, and no worker has ended a run long after summaries were
    // turned on and the worker's setup was recorded: the service manager
    // may not run the job. A worker's end settles it.
    support::sql(
        &setup.fx.root(),
        "UPDATE summary_switches SET changed = '2026-12-22T09:00:00Z';
         UPDATE summary_setups SET recorded = '2026-12-22T09:00:00Z';",
    );
    let never_ran = status(&setup);
    assert_eq!(
        (
            &never_ran["problem"],
            &never_ran["worker"]["timer"]["state"],
            &never_ran["next"][0],
        ),
        (
            &json!("timer_missing"),
            &json!("installed"),
            &json!("Run Scribe's worker and read what it reports: scribe summary run"),
        ),
        "{never_ran}"
    );
    assert!(
        never_ran["next"][1]
            .as_str()
            .unwrap()
            .ends_with(": scribe summary on")
    );
    let report = work(&setup);
    assert_eq!(
        (&report["status"], &report["code"]),
        (&json!("done"), &Value::Null)
    );
    quiet(&setup, "a worker ended a run");

    // Off: the job is gone with it, and nothing is missed.
    set_summaries(&setup, &["off"]);
    assert!(files.iter().all(|file| !file.exists()));
    quiet(&setup, "off");
}

/// A store from before anything was recorded for the worker, with
/// summaries on: no job was ever installed for it. Status says so without
/// upgrading the store, and `scribe summary on` records, installs and
/// puts it right.
#[test]
fn a_store_from_before_the_record_has_no_timer_until_summaries_are_turned_on_again() {
    let setup = Setup::new();
    set_summaries(&setup, &["on"]);
    for file in job_files(&setup.fx.home()) {
        std::fs::remove_file(file).unwrap();
    }
    support::sql(
        &setup.fx.root(),
        "UPDATE summary_switches SET changed = '2026-12-22T09:00:00Z';
         DROP TABLE summary_setups; DROP TABLE summary_setup_paths; DROP TABLE summary_ends;
         DROP TABLE summary_looks; DROP TABLE summary_profile;
         DROP TABLE summary_questions;
         PRAGMA user_version = 35;",
    );
    let version = || -> i64 {
        rusqlite::Connection::open_with_flags(
            setup.fx.root().join("scribe.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
    };

    let found = status(&setup);
    assert_eq!(
        (&found["problem"], &found["worker"]["timer"]["state"]),
        (&json!("timer_missing"), &json!("none")),
        "{found}"
    );
    assert!(
        found["next"][0]
            .as_str()
            .unwrap()
            .ends_with(": scribe summary on")
    );
    assert!(brief(&setup).contains("(timer_missing)"));
    assert_eq!(version(), 35, "a read upgraded the store");

    set_summaries(&setup, &["on"]);
    assert_eq!(version(), 42);
    // Summaries were already on more than 35 minutes earlier, so `changed`
    // is unchanged; recording the setup restarts the grace window.
    quiet(&setup, "turned on again");

    // Once both `changed` and `recorded` are older than 35 minutes with no
    // worker end, `timer_missing` is reported from the later timestamp.
    support::sql(
        &setup.fx.root(),
        "UPDATE summary_setups SET recorded = '2026-12-22T10:00:00Z'",
    );
    let stale = status(&setup);
    assert_eq!(
        (&stale["problem"], &stale["worker"]["timer"]["state"]),
        (&json!("timer_missing"), &json!("installed")),
        "{stale}"
    );
    let detail = stale["worker"]["timer"]["detail"].as_str().unwrap();
    assert!(detail.contains("10:00Z on 2026-12-22"), "{detail}");
}

/// A worker that has held the lock for longer than a worker may run is
/// `worker_stuck`, with the step that names its process. One within its
/// time is shown and is no problem, a record whose process is gone is no
/// worker, and with summaries off nothing is said.
#[test]
fn a_worker_that_holds_the_lock_past_its_limit_is_worker_stuck() {
    let setup = Setup::new();
    set_summaries(&setup, &["on"]);
    let own = std::process::id();

    worker_began(&setup, own, 5);
    let running = status(&setup);
    assert_eq!(
        (
            &running["problem"],
            &running["worker"]["running"]["pid"],
            &running["worker"]["running"]["stuck"],
        ),
        (&Value::Null, &json!(own), &json!(false)),
        "{running}"
    );
    assert!(status_line(&setup, "running:").contains(&format!("process {own} since ")));
    quiet(&setup, "within its time");

    worker_began(&setup, own, 31);
    let before = support::snapshot(&setup.fx.root());
    let stuck = status(&setup);
    assert_eq!(
        (
            &stuck["problem"],
            &stuck["summaries"],
            &stuck["worker"]["running"]["stuck"]
        ),
        (&json!("worker_stuck"), &json!("stuck"), &json!(true)),
        "{stuck}"
    );
    let step = stuck["next"][0].as_str().unwrap();
    assert!(step.ends_with(&format!(": ps -p {own}")), "{step}");
    assert!(brief(&setup).contains("(worker_stuck)"));
    // Neither took the lock or wrote the record: a worker still gets it.
    assert_eq!(support::snapshot(&setup.fx.root()), before);

    // No process has this id: the worker that wrote the record was killed.
    worker_began(&setup, i32::MAX.cast_unsigned(), 31);
    assert_eq!(status(&setup)["worker"]["running"], Value::Null);
    quiet(&setup, "a record a killed worker left");

    worker_began(&setup, own, 31);
    set_summaries(&setup, &["off"]);
    assert_eq!(status(&setup)["worker"]["running"], Value::Null);
    quiet(&setup, "off");
}

/// With summaries on, a chat that waits through more than two hours of the
/// user's activity is a problem also where no chat was ever summarised:
/// the wait counts from the time summaries were turned on. The brief names
/// the worker's own end as the cause where it has one.
#[test]
fn chats_wait_from_the_time_summaries_were_turned_on_where_none_was_ever_summarised() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    set_sessions(&setup, &format!("sw_since = '{}', sw_due = 1", stamp(-60)));
    setup.append(ON, &typed(1, 180));
    // Never set: nobody said that summaries should work here.
    quiet(&setup, "never set");

    set_summaries(&setup, &["on"]);
    worker_ended(&setup, None);
    // Turned on just now: the activity before it does not count.
    let fresh = status(&setup);
    assert_eq!(
        (&fresh["problem"], &fresh["waiting"]),
        (&Value::Null, &json!(1))
    );
    // A chat waits and nothing is wrong: no step, and none that tells the
    // user to record a chat. That one is for a store where none waits.
    assert_eq!(fresh["next"], json!([]), "{fresh}");
    set_sessions(&setup, "sw_due = 0");
    let none_waits = status(&setup)["next"].to_string();
    assert!(none_waits.contains("Type /scribe on"), "{none_waits}");
    set_sessions(&setup, "sw_due = 1");
    quiet(&setup, "turned on just now");

    // Turned on before the three hours of activity.
    support::sql(
        &setup.fx.root(),
        &format!("UPDATE summary_switches SET changed = '{}'", stamp(0)),
    );
    let waited = status(&setup);
    assert_eq!(
        (
            &waited["problem"],
            &waited["summaries"],
            &waited["waiting"],
            &waited["last_success"],
        ),
        (
            &json!("no_pass_ran"),
            &json!("stopped"),
            &json!(1),
            &Value::Null
        ),
        "{waited}"
    );
    let next = waited["next"].to_string();
    assert!(next.contains("scribe summary run") && next.contains("scribe status --check"));
    let warned = brief(&setup);
    assert!(
        warned.contains("Scribe summaries have stopped: 1 chat waits and none was summarised"),
        "{warned}"
    );

    // The worker's own end is the cause that is named.
    worker_ended(&setup, Some("signin_missing"));
    assert_eq!(status(&setup)["problem"], "signin_missing");
    let warned = brief(&setup);
    assert!(
        warned.contains("Scribe summaries have stopped (signin_missing): 1 chat waits"),
        "{warned}"
    );

    // Less than two hours of activity since: nothing warns in the brief.
    support::sql(
        &setup.fx.root(),
        &format!("UPDATE summary_switches SET changed = '{}'", stamp(100)),
    );
    worker_ended(&setup, None);
    quiet(&setup, "under two hours since summaries were turned on");

    set_summaries(&setup, &["off"]);
    quiet(&setup, "off");
}
