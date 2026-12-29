#[test]
fn memory_apply_refuses_more_than_one_mib_on_stdin() {
    let setup = memory_setup();
    let mut raw = b"{}".to_vec();
    raw.resize(1024 * 1024 + 1, b' ');
    let out = setup.run_any(&["memory", "apply", "--json"], &raw);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("usage_error"), "{stderr}");
    assert!(
        stderr.contains("memory apply input exceeds 1 MiB"),
        "{stderr}"
    );
}

#[test]
fn a_pass_writes_a_dated_now_item_as_its_file_and_keeps_an_undated_one_pending() {
    let setup = memory_setup();
    setup.scribe("/scribe on");
    let report = pass_on(&setup);
    let pass = &report["passes"][0];
    assert_eq!(pass["result"], "written", "{report}");
    assert_eq!(pass["memory_written"], 1, "{report}");
    assert_eq!(pass["memory_pending"], 1, "{report}");
    assert_eq!(pass["memory_refused"], json!({}), "{report}");
    let prompt = &setup.prompts()[0];
    assert!(
        prompt.contains("Return memory: at most 3 elements"),
        "{prompt}"
    );
    assert!(prompt.contains("Return signal: 0 to 3"), "{prompt}");

    let file = setup
        .fx
        .root()
        .join(format!("memory/now/{WEDDING_STEM}.md"));
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(
        written.starts_with("---\ndate: 2026-12-12\nkind: event\n"),
        "{written}"
    );
    assert!(
        written.contains(&format!("sources:\n- {ON}\n")),
        "{written}"
    );
    assert!(
        written.ends_with("---\n# Sister's wedding\n\nSister's wedding, as the user said.\n"),
        "{written}"
    );
    let shown = memory_json(&setup, &["show", WEDDING_STEM]);
    assert_eq!(shown["kind"], "now", "{shown}");
    assert_eq!(shown["date"], "2026-12-12");
    assert_eq!(shown["sources"], json!([ON]));
    // The memory write stamps control.json at the memory format.
    let control: Value = support::control(&setup.fx.root());
    assert_eq!(control["format"], 34);

    // The same window again writes nothing new.
    let before = std::fs::read(&file).unwrap();
    setup.append(
        ON,
        &[line("user", "u-9", "One more thing about the crews.")],
    );
    let again = pass_on(&setup);
    assert_eq!(again["passes"][0]["memory_written"], 0, "{again}");
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn a_pass_over_a_session_never_switched_on_writes_no_memory() {
    let setup = memory_setup();
    let out = setup.run_pass(&["session", "pass", "--session", NEVER, "--json"], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    setup.run(&["session", "pass", "--json"], b"");
    assert!(setup.prompts().is_empty(), "the model was never called");
    assert!(!setup.fx.root().join("memory").exists());
}

#[test]
fn the_sensitive_gate_keeps_credentials_and_finance_words_out() {
    let setup = Setup::new();
    let token = "deploy with ghp_abcdefghijklmnopqrstuvwxyz0123456789 by 2026-12-01";
    let salary = "my salary review is on 2026-12-03 with the manager";
    setup.append(
        ON,
        &[line("user", "u-t", token), line("user", "u-f", salary)],
    );
    let mut body = answer();
    let mut first = memory_element("now", "Deploy with a token", token, "u-t");
    first["date"] = json!("2026-12-01");
    let mut second = memory_element("now", "Salary review", salary, "u-f");
    second["date"] = json!("2026-12-03");
    body["memory"] = json!([first, second]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    let report = pass_on(&setup);
    assert_eq!(report["passes"][0]["memory_written"], 0, "{report}");
    assert_eq!(
        report["passes"][0]["memory_refused"],
        json!({"memory_sensitive": 2}),
        "{report}"
    );
    let stored = memory_text(&setup);
    for kept_out in ["ghp_", "alary"] {
        assert!(!stored.contains(kept_out), "{kept_out} reached memory");
    }
}

#[test]
fn a_milestone_is_written_only_when_the_user_calls_it_one() {
    let setup = Setup::new();
    let big = "We shipped scribe 1.0 on 2026-11-02, a big day for me.";
    let plain = "We moved the office on 2026-11-01 without trouble.";
    setup.append(ON, &[line("user", "u-b", big), line("user", "u-p", plain)]);
    let mut body = answer();
    let mut shipped = memory_element("milestone", "Shipped scribe 1.0", big, "u-b");
    shipped["date"] = json!("2026-11-02");
    let mut moved = memory_element("milestone", "Moved the office", plain, "u-p");
    moved["date"] = json!("2026-11-01");
    body["memory"] = json!([shipped, moved]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    let report = pass_on(&setup);
    assert_eq!(report["passes"][0]["memory_written"], 1, "{report}");
    assert_eq!(
        report["passes"][0]["memory_refused"],
        json!({"memory_not_stated": 1}),
        "{report}"
    );
    let block = memory_json(&setup, &["show"]);
    assert_eq!(
        block["milestones"][0]["id"], "2026-11-02-shipped-scribe-1-0",
        "{block}"
    );
    assert_eq!(block["milestones"].as_array().unwrap().len(), 1);
}

#[test]
fn ack_marks_a_now_item_raised_once_per_session_and_forget_removes_it() {
    let setup = memory_setup();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let ack = |args: &[&str]| -> Value {
        let mut all = vec!["ack", WEDDING_STEM, "--session", ON, "--author", "opus"];
        all.extend_from_slice(args);
        memory_json(&setup, &all)
    };
    let acked = ack(&[]);
    assert_eq!(acked["raised"]["session"], ON, "{acked}");
    let file = setup
        .fx
        .root()
        .join(format!("memory/now/{WEDDING_STEM}.md"));
    let raised = std::fs::read(&file).unwrap();
    ack(&[]);
    assert_eq!(
        std::fs::read(&file).unwrap(),
        raised,
        "the same session changes nothing"
    );

    let before: Value = setup.fx.check(
        Cli(&["search", "wedding", "--kind", "message", "--json"]),
        Json,
    );
    assert_eq!(before["total"], 1, "{before}");
    let unconfirmed = setup.run_any(&["memory", "forget", WEDDING_STEM, "--author", "opus"], b"");
    assert_ne!(unconfirmed.status.code(), Some(0));
    assert!(file.exists());
    let profile = setup.run_any(
        &[
            "memory",
            "forget",
            "profile",
            "--author",
            "opus",
            "--confirm",
            "--json",
        ],
        b"",
    );
    assert!(
        text(&profile.stderr).contains("usage_error"),
        "{}",
        text(&profile.stderr)
    );
    setup.run(
        &[
            "memory",
            "forget",
            WEDDING_STEM,
            "--author",
            "opus",
            "--confirm",
            "--json",
        ],
        b"",
    );
    assert!(!file.exists());
    assert!(!memory_text(&setup).contains("Sister's wedding"));
    // The quoted turn is gone from the messages too (§15.7), and the other
    // turn stays.
    let search = |terms: &str| -> Value {
        setup
            .fx
            .check(Cli(&["search", terms, "--kind", "message", "--json"]), Json)
    };
    assert_eq!(search("wedding")["total"], 0, "{}", search("wedding"));
    assert_eq!(search("venue")["total"], 1, "{}", search("venue"));
    let db = std::fs::read(setup.fx.root().join("scribe.db")).unwrap();
    let wal = std::fs::read(setup.fx.root().join("scribe.db-wal")).unwrap_or_default();
    for bytes in [&db, &wal] {
        assert!(
            !String::from_utf8_lossy(bytes).contains("still on the seating"),
            "the forgotten turn's words are left in the database"
        );
    }
    let missing = setup.run_any(&["memory", "show", WEDDING_STEM, "--json"], b"");
    assert!(
        text(&missing.stderr).contains("memory_not_found"),
        "{}",
        text(&missing.stderr)
    );
}

#[test]
fn the_profile_file_is_shown_and_ack_refuses_it_without_changes() {
    let setup = Setup::new();
    let memory_dir = setup.fx.root().join("memory");
    setup.fx.create_private_dir_all(&memory_dir);
    let profile_path = memory_dir.join("profile.md");
    std::fs::write(&profile_path, "profile reserved-file fixture\n").unwrap();
    make_private(&profile_path);

    let shown = setup.run(&["memory", "show", "profile", "--json"], b"");
    assert!(
        text(&shown.stdout).contains("profile reserved-file fixture"),
        "{}",
        text(&shown.stdout)
    );

    let assert_reserved_refusal = |args: &[&str], id: &str, fix: &str| {
        let before = support::snapshot(&memory_dir);
        let out = setup.run_any(args, b"");
        assert_ne!(
            out.status.code(),
            Some(0),
            "{args:?} unexpectedly succeeded"
        );
        let stderr = text(&out.stderr);
        assert!(stderr.contains("usage_error"), "{stderr}");
        assert!(stderr.contains(id), "{stderr}");
        assert!(stderr.contains("reserved memory file"), "{stderr}");
        assert!(stderr.contains(fix), "{stderr}");
        assert!(!stderr.contains("memory_not_found"), "{stderr}");
        assert_eq!(
            support::snapshot(&memory_dir),
            before,
            "{args:?} changed memory files"
        );
    };

    assert_reserved_refusal(
        &[
            "memory",
            "ack",
            "profile",
            "--session",
            ON,
            "--author",
            "opus",
            "--json",
        ],
        "profile",
        "only now items can be acknowledged",
    );
}

#[test]
fn the_session_start_page_carries_the_memory_block_in_interactive_sessions_only() {
    // The block shows a `now` item from two days before today onward, and the
    // binary reads the real UTC clock, so the item is dated tomorrow: due on
    // this run and on the next day's.
    let due = (time::OffsetDateTime::now_utc().date() + time::Duration::days(1)).to_string();
    let stem = format!("{due}-sister-s-wedding");
    let setup = memory_setup_dated(&due);
    setup.scribe("/scribe on");
    pass_on(&setup);

    let start = |entrypoint: &str| -> Value {
        let payload = json!({"session_id": NEVER, "transcript_path": setup.transcript(NEVER),
            "cwd": setup.cwd, "hook_event_name": "SessionStart", "source": "startup"});
        let out = setup.hook_with_env(
            "session-start",
            &payload,
            "CLAUDE_CODE_ENTRYPOINT",
            entrypoint,
        );
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
    };
    let interactive = start("cli");
    let page = interactive["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap_or_else(|| panic!("{interactive}"));
    assert!(
        page.contains(&format!(
            "## Profile\n(none)\n## Now\n- {stem} · due {due} · Sister's wedding\n## Milestones\n(none)\n"
        )),
        "{page}"
    );
    assert!(page.contains("## Recent sessions"), "{page}");

    let headless = start("sdk-cli");
    assert_eq!(headless["hookSpecificOutput"], Value::Null, "{headless}");
}

#[test]
fn memory_show_and_brief_write_nothing() {
    let setup = memory_setup();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let before = store_snapshot(&setup);
    for args in [
        &["memory", "show"][..],
        &["memory", "show", "--json"],
        &["memory", "show", WEDDING_STEM],
        &["memory", "rules"],
        &["brief"],
        &["brief", "--json"],
    ] {
        setup.run(args, b"");
    }
    assert_eq!(store_snapshot(&setup), before);
}

#[test]
fn a_newer_store_and_obsolete_memory_inputs_are_refused() {
    let setup = memory_setup();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let control = setup.fx.root().join("control.json");
    let text_now = std::fs::read_to_string(&control).unwrap();
    let mut newer_stamp: Value = serde_json::from_str(&text_now).unwrap();
    assert_eq!(newer_stamp["format"], 34, "{text_now}");
    newer_stamp["format"] = json!(999);
    std::fs::write(&control, newer_stamp.to_string()).unwrap();
    let newer = setup.run_any(&["memory", "refresh", "--json"], b"");
    assert_ne!(newer.status.code(), Some(0));
    assert!(
        text(&newer.stderr).contains("store_too_new"),
        "{}",
        text(&newer.stderr)
    );
    std::fs::write(&control, text_now).unwrap();

    // Obsolete `--page` flag is rejected through the normal CLI error path.
    let page_flag = setup.run_any(&["memory", "show", "--page"], b"");
    assert_eq!(page_flag.status.code(), Some(2));
    assert!(
        text(&page_flag.stderr).contains("--page"),
        "{}",
        text(&page_flag.stderr)
    );

    // Obsolete `[memory]` and `instructions.memory_pairs` keys are refused as `config_invalid`.
    for (toml, key) in [
        ("[memory]\ndecay_days = 60\n", "memory"),
        ("[instructions]\nmemory_pairs = \"x\"\n", "memory_pairs"),
    ] {
        setup.config(toml);
        let out = setup.run_any(&["entry", "tag", "list", "--json"], b"");
        assert_eq!(out.status.code(), Some(1), "{toml}");
        let err = text(&out.stderr);
        assert!(err.contains("config_invalid"), "{toml}: {err}");
        assert!(err.contains(key), "{toml}: {err}");
    }

    // Supported `[instructions]` settings continue to load cleanly.
    setup.config(
        "[instructions]\nsession = \"Keep {user}'s record.\"\nsession_header = \"Shorten for {user}.\"\nprofile = \"Emphasize {user}'s work.\"\ngroup_summary = \"Emphasize outcomes.\"\n",
    );
    setup.run(&["entry", "tag", "list", "--json"], b"");
}

#[test]
fn memory_rules_prints_the_fixed_rules() {
    let setup = Setup::new();
    let out = memory_json(&setup, &["rules"]);
    let names: Vec<&str> = out["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| record["rule"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "max_per_pass",
            "max_pending",
            "now_keep_days",
            "now_shown_days",
            "milestone_lines",
            "profile_chars",
            "user_says"
        ]
    );
    assert!(
        out["rules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|record| record["origin"]["source"] == "shipped")
    );
}

#[test]
fn prepare_and_refresh_admit_pending_journal_recovery() {
    for verb in ["prepare", "refresh"] {
        for refused in [false, true] {
            let setup = Setup::new();
            memory_json(&setup, &["prepare"]);
            assert!(support::audit_lines(&setup.fx.root()).is_empty());
            support::sql(
                &setup.fx.root(),
                "INSERT INTO memory_journal (created, ops, done) VALUES ('2026-11-29T00:00:00Z', '[{\"path\":\"profile.md\",\"content\":\"recovered\\n\"}]', 0)",
            );
            let audit = setup.fx.root().join("audit.jsonl");
            if refused {
                setup.fx.create_private_dir_all(&audit);
            }
            let out = setup.run_any(&["memory", verb, "--json"], b"");
            let profile = setup.fx.root().join("memory/profile.md");
            if refused {
                assert!(
                    text(&out.stderr).contains("audit_start_failed"),
                    "{}",
                    text(&out.stderr)
                );
                assert!(!profile.exists());
                std::fs::remove_dir(&audit).unwrap();
                let retry = setup.run_any(&["memory", verb, "--json"], b"");
                assert!(!text(&retry.stderr).contains("audit_start_failed"));
            }
            assert_eq!(std::fs::read_to_string(profile).unwrap(), "recovered\n");
            let lines = support::audit_lines(&setup.fx.root());
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert_eq!(lines[0]["status"], "success");
        }
    }
}

#[test]
fn refresh_keeps_recovery_audit_when_a_model_is_needed() {
    let setup = memory_setup();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let before = support::audit_lines(&setup.fx.root()).len();
    support::sql(
        &setup.fx.root(),
        "INSERT INTO memory_journal (created, ops, done) VALUES ('2026-11-29T00:00:00Z', '[{\"path\":\"profile.md\",\"content\":\"recovered\\n\"}]', 0)",
    );
    let out = setup.run_any(&["memory", "refresh", "--json"], b"");
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("needs a model run"));
    let lines = support::audit_lines(&setup.fx.root());
    assert_eq!(lines.len(), before + 1, "{lines:?}");
    assert_eq!(lines[before]["status"], "success");
    assert_eq!(
        std::fs::read_to_string(setup.fx.root().join("memory/profile.md")).unwrap(),
        "recovered\n"
    );
}

/// Stored times drop trailing zeros, so their text has no fixed length.
#[test]
fn turns_within_one_second_are_read_in_time_order() {
    let setup = memory_setup();
    setup.scribe("/scribe on");
    let turns = [
        ("2026-09-01T10:00:00Z", "quartz one"),
        ("2026-09-01T10:00:00.5Z", "quartz two"),
        ("2026-09-01T10:00:00.51Z", "quartz six"),
    ];
    let lines = turns.map(|(at, words)| {
        let mut turn = line("user", &format!("u-{words}"), words);
        turn["timestamp"] = json!(at);
        turn
    });
    setup.append(ON, &lines);
    pass_on(&setup);

    let found = setup.run(&["search", "quartz", "--kind", "message", "--json"], b"");
    let found: Value = serde_json::from_slice(&found.stdout).unwrap();
    let hits = found["hits"].as_array().unwrap();
    let order: Vec<_> = hits.iter().map(|hit| &hit["snippet"]).collect();
    assert_eq!(order, turns.map(|(_, words)| words), "{found}");

    let prepared = memory_json(&setup, &["prepare"]);
    let sessions = prepared["inputs"]["sessions"].to_string();
    assert!(
        sessions.contains(r"quartz one\n\nquartz two\n\nquartz six"),
        "{sessions}"
    );
}

#[test]
fn memory_refresh_writes_a_revision_and_has_nothing_new_on_a_second_run() {
    let setup = memory_setup();
    setup.config(
        "[user]\nname = \"Sam\"\n\n[instructions]\nprofile = \"Emphasize {user}'s systems work.\"\n",
    );
    setup.scribe("/scribe on");
    pass_on(&setup);
    let calls = setup.prompts().len();

    // Deterministic `memory refresh` refuses without calling a model and points to Orbit.
    let needs_orbit = setup.run_any(&["memory", "refresh", "--json"], b"");
    assert_eq!(needs_orbit.status.code(), Some(2));
    assert!(
        text(&needs_orbit.stderr).contains("orbit run job scribe-memory-refresh"),
        "{}",
        text(&needs_orbit.stderr)
    );
    assert_eq!(setup.prompts().len(), calls, "no model call");

    // `memory prepare` returns bounded inputs carrying [instructions] and [user] name.
    let prepared = memory_json(&setup, &["prepare"]);
    assert_eq!(prepared["nothing_new"], false, "{prepared}");
    assert_eq!(prepared["inputs"]["user_noun"], "Sam", "{prepared}");
    assert_eq!(
        prepared["inputs"]["instructions"], "Emphasize Sam's systems work.",
        "{prepared}"
    );
    assert_eq!(setup.prompts().len(), calls, "prepare calls no model");

    // `memory apply` commits the fixed answer and writes revision 1.
    let apply_req = |prep: &Value, answer: Value, allow_retry: bool| {
        json!({
            "basis": prep["basis"],
            "cursor_to": prep["cursor_to"],
            "session_ids": prep["session_ids"],
            "backlog": prep["backlog"],
            "passed_stems": prep["passed_stems"],
            "answer": answer,
            "allow_retry": allow_retry,
        })
    };
    let applied = setup.run(
        &["memory", "apply", "--json"],
        apply_req(&prepared, profile_answer("scribe, a memory store."), false)
            .to_string()
            .as_bytes(),
    );
    let refreshed: Value = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(refreshed["result"], "written", "{refreshed}");
    assert_eq!(refreshed["revision"], 1);
    assert_eq!(refreshed["sessions"], 1);
    assert_eq!(setup.prompts().len(), calls, "apply calls no model");
    let profile = std::fs::read_to_string(setup.fx.root().join("memory/profile.md")).unwrap();
    assert!(profile.contains("- scribe, a memory store."), "{profile}");
    let block = memory_json(&setup, &["show"]);
    assert!(block["profile"]["as_of"].is_string(), "{block}");
    let revision = memory_json(&setup, &["show", "--revision", "1"]);
    assert_eq!(revision["text"], profile);

    // A correction makes a second refresh necessary.
    let path = setup.fx.root().join("memory/profile.md");
    std::fs::write(
        &path,
        profile.replacen("scribe, a memory store.", "corrected memory store.", 1),
    )
    .unwrap();
    // A different stored profile restores as a new revision when unedited.
    let second = setup.run(
        &["memory", "apply", "--json"],
        apply_req(
            &memory_json(&setup, &["prepare"]),
            profile_answer("orbit."),
            false,
        )
        .to_string()
        .as_bytes(),
    );
    let second: Value = serde_json::from_slice(&second.stdout).unwrap();
    assert_eq!(second["revision"], 2, "{second}");
    setup.run(&["memory", "restore", "1", "--json"], b"");
    assert_eq!(
        memory_json(&setup, &["show", "--revision", "3"])["text"],
        profile
    );

    // A pending edit must survive restore, even when restoring the current revision.
    let edited_bytes = format!("{profile}hand edit\n");
    std::fs::write(&path, &edited_bytes).unwrap();
    let refused = setup.run_any(&["memory", "restore", "1", "--json"], b"");
    assert_ne!(refused.status.code(), Some(0));
    assert!(text(&refused.stderr).contains("profile_edited"));
    assert_eq!(std::fs::read(&path).unwrap(), edited_bytes.as_bytes());
    std::fs::write(&path, &profile).unwrap();

    // Nothing new on a second run: both `memory refresh` and `memory prepare` short-circuit.
    let again = memory_json(&setup, &["refresh"]);
    assert_eq!(again["result"], "nothing_new", "{again}");
    let prepared_again = memory_json(&setup, &["prepare"]);
    assert_eq!(prepared_again["nothing_new"], true, "{prepared_again}");
    assert_eq!(setup.prompts().len(), calls, "no model call");

    // A refused profile writes nothing: allow_retry returns retry+correction; final fails.
    std::fs::write(
        setup.fx.root().join("memory/profile.md"),
        profile.replacen("## Pinned\n", "## Pinned\n- Call me Daniel.\n", 1),
    )
    .unwrap();
    let edited = memory_json(&setup, &["prepare"]);
    assert_eq!(edited["nothing_new"], false, "{edited}");
    let retry_out = setup.run(
        &["memory", "apply", "--json"],
        apply_req(&edited, profile_answer("orbit."), true)
            .to_string()
            .as_bytes(),
    );
    let retry: Value = serde_json::from_slice(&retry_out.stdout).unwrap();
    assert_eq!(retry["status"], "retry", "{retry}");
    assert_eq!(retry["code"], "profile_pinned", "{retry}");
    assert!(
        retry["correction"]
            .as_str()
            .is_some_and(|code| code.contains("Pinned")),
        "{retry}"
    );
    let refused = setup.run_any(
        &["memory", "apply", "--json"],
        apply_req(&edited, profile_answer("orbit."), false)
            .to_string()
            .as_bytes(),
    );
    assert_ne!(refused.status.code(), Some(0));
    assert!(
        text(&refused.stdout).contains("profile_pinned")
            || text(&refused.stderr).contains("profile_pinned")
    );
    assert!(
        std::fs::read_to_string(setup.fx.root().join("memory/profile.md"))
            .unwrap()
            .contains("- Call me Daniel.")
    );
}

#[test]
fn memory_prepare_reads_only_user_backed_preferences() {
    // The profile model reads the preferences the user backs, the same set
    // `entry list --user-backed` keeps (2_design.md §16.6): a preference
    // with the user's verified words reaches it; an agent note does not.
    let setup = memory_setup();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let backed = mark(
        &setup,
        "u-pref",
        "Keep pull requests small. #scribe preferences",
        "preferences",
        "Keep pull requests small.",
        "Keep pull requests small.",
    );
    let note = "Progress updates go in every message.";
    let added: Value = setup.fx.check(
        Cli(&[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            note,
            "--json",
        ]),
        Json,
    );
    assert_eq!(added["quote"], Value::Null, "{added}");

    let prepared = memory_json(&setup, &["prepare"]);
    let ids: Vec<&str> = prepared["inputs"]["preferences"]
        .as_array()
        .unwrap_or_else(|| panic!("{prepared}"))
        .iter()
        .map(|row| row[0].as_str().unwrap())
        .collect();
    assert_eq!(ids, [backed.as_str()], "{prepared}");
    assert!(!prepared.to_string().contains(note), "{prepared}");
}

#[test]
fn memory_prepare_masks_configured_secrets_and_refuses_an_unset_redact_name() {
    const SECRET: &str = "zq7Kp4Wm9Xt2Lr8Vn3Hd";
    const TITLE: &str = "Sister's wedding";
    // A value that spans two lines of a hand edit.
    const MULTI: &str = "Kq3vZx9Pw2\nLm7Rt4Yh8N";
    const NAME: &str = "Quillon Dravesh";
    // The item must still be current when this runs: dated tomorrow it
    // stays in `now` on this run and the next day's, instead of settling
    // into `passed` once its 14 days are past.
    let due = (time::OffsetDateTime::now_utc().date() + time::Duration::days(1)).to_string();
    let setup = memory_setup_dated(&due);
    // A project label long enough to be a configured value.
    let transcript = setup.transcript(ON);
    let lines = std::fs::read_to_string(&transcript).unwrap();
    std::fs::write(
        &transcript,
        lines.replace("/work/scribe\"", "/work/orchard-ledger\""),
    )
    .unwrap();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let run = |args: &[&str], env: &[(&str, &str)], input: &str| {
        let mut cmd = setup.fx.cmd(args);
        cmd.env("PATH", &setup.path).envs(env.iter().copied());
        setup.fx.check(&mut cmd, Capture.stdin(input.as_bytes()))
    };
    let prepare = |env: &[(&str, &str)]| -> Value {
        let out = run(&["memory", "prepare", "--json"], env, "");
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    };

    // An ordinary user name and project label pass through unmasked.
    setup.config("[user]\nname = \"Sam\"\n");
    let first = prepare(&[]);
    assert_eq!(first["inputs"]["user_noun"], "Sam", "{first}");
    let project = first["inputs"]["sessions"][0]["project"]
        .as_str()
        .unwrap_or_else(|| panic!("{first}"))
        .to_owned();
    assert!(project.chars().count() >= 8, "{project}");
    // The same name and label, configured as values, are masked.
    setup.config(&format!(
        "[user]\nname = \"{NAME}\"\n[redact]\nenv = [\"NAME_SECRET\", \"PROJECT_SECRET\"]\n"
    ));
    let named = prepare(&[("NAME_SECRET", NAME), ("PROJECT_SECRET", &project)]);
    assert_eq!(
        named["inputs"]["user_noun"], "[redacted:NAME_SECRET]",
        "{named}"
    );
    assert_eq!(
        named["inputs"]["sessions"][0]["project"], "[redacted:PROJECT_SECRET]",
        "{named}"
    );
    setup.config("[user]\nname = \"Sam\"\n");

    let request = |prepared: &Value, answer: Value| {
        json!({
            "basis": prepared["basis"], "cursor_to": prepared["cursor_to"],
            "session_ids": prepared["session_ids"], "backlog": prepared["backlog"],
            "passed_stems": prepared["passed_stems"], "answer": answer,
        })
        .to_string()
    };
    setup.run(
        &["memory", "apply", "--json"],
        request(&first, profile_answer("scribe.")).as_bytes(),
    );
    // A hand edit puts the value in a generated section and in Pinned, and
    // the two-line value across two lines of Goals.
    let path = setup.fx.root().join("memory/profile.md");
    let profile = std::fs::read_to_string(&path).unwrap();
    let pinned = format!("- Deploy key {SECRET}");
    let edited = profile
        .replacen("- scribe.", &format!("- scribe, key {SECRET}."), 1)
        .replacen(
            "## Goals\n",
            &format!("## Goals\n- Rotate {MULTI} soon\n"),
            1,
        )
        .replacen("## Pinned\n", &format!("## Pinned\n{pinned}\n"), 1);
    std::fs::write(&path, &edited).unwrap();
    setup.config(
        "[user]\nname = \"Sam\"\n[redact]\nenv = [\"TEST_SECRET\", \"TITLE_SECRET\", \"MULTI_SECRET\"]\n",
    );
    let both = [
        ("TEST_SECRET", SECRET),
        ("TITLE_SECRET", TITLE),
        ("MULTI_SECRET", MULTI),
    ];

    // An unset name refuses the prepare and prints no input.
    let refused = run(
        &["memory", "prepare", "--json"],
        &[("TEST_SECRET", SECRET), ("MULTI_SECRET", MULTI)],
        "",
    );
    assert_ne!(refused.status.code(), Some(0), "{}", text(&refused.stdout));
    assert!(
        text(&refused.stderr).contains("redact_env_unset"),
        "{}",
        text(&refused.stderr)
    );
    assert!(text(&refused.stderr).contains("TITLE_SECRET"));
    assert!(!text(&refused.stdout).contains(SECRET));

    // With both set, every input is masked: the profile, its Pinned, the
    // hand-edit diff and the `now` item's title.
    let out = run(&["memory", "prepare", "--json"], &both, "");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(!stdout.contains(SECRET), "{stdout}");
    assert!(!stdout.contains(TITLE), "{stdout}");
    assert!(stdout.contains("[redacted:TITLE_SECRET]"), "{stdout}");
    let prepared: Value = serde_json::from_slice(&out.stdout).unwrap();
    let inputs = &prepared["inputs"];
    let sent = inputs["profile"].as_str().unwrap();
    assert!(
        sent.contains("- scribe, key [redacted:TEST_SECRET]."),
        "{sent}"
    );
    assert!(
        sent.contains("## Pinned\n- Deploy key [redacted:TEST_SECRET]\n"),
        "{sent}"
    );
    let corrections = inputs["corrections"].as_str().unwrap();
    assert!(
        corrections.contains("[redacted:TEST_SECRET]"),
        "{corrections}"
    );
    // The diff is taken after masking, so neither line of the two-line
    // value reaches it.
    assert!(
        corrections.contains("[redacted:MULTI_SECRET]"),
        "{corrections}"
    );
    for half in MULTI.lines() {
        assert!(!stdout.contains(half), "{stdout}");
    }

    // A faithful copy of the masked Pinned keeps the user's own Pinned.
    let mut answer = profile_answer("orbit.");
    let masked_pinned = &sent[sent.find("## Pinned\n").unwrap()..];
    let rebuilt = answer["profile"]
        .as_str()
        .unwrap()
        .replace("## Pinned\n\n", masked_pinned);
    answer["profile"] = json!(rebuilt);
    let applied = run(
        &["memory", "apply", "--json"],
        &both,
        &request(&prepared, answer),
    );
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let written: Value = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(written["result"], "written", "{written}");
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(kept.contains(&format!("## Pinned\n{pinned}\n")), "{kept}");
    assert!(kept.contains("- orbit."), "{kept}");
}

#[test]
fn a_format_24_memory_item_is_not_migrated_and_the_first_memory_write_archives_it() {
    let setup = Setup::new();
    // Without a scribe.db the leftover would make the root a refused file store.
    support::seed_records(&setup.fx.root(), &[]);
    let dir = setup.fx.root().join("memory");
    setup.fx.create_private_dir_all(&dir);
    let path = dir.join("m-1.md");
    std::fs::write(
        &path,
        format!(
            "---\nformat: 24\nkind: memory\nid: m-1\nsection: now\nstatus: active\n\
             statement: Sister's wedding on 2026-12-12.\nproject: null\n\
             event_date: 2026-12-12\nsensitive: false\nsensitive_kind: null\nacknowledged: null\n\
             retirement_reason: null\npromoted_from: null\npromotion: null\nmerged_into: null\n\
             superseded_by: null\nunrelated_to: []\npreference_proposal: null\n\
             author:\n  kind: scribe\n  name: session-pass\nupdated_by:\n  kind: scribe\n\
             \x20 name: session-pass\n\
             created: 2026-11-03T06:00:00Z\nupdated: 2026-11-03T06:00:00Z\noccurrences:\n\
             - n: 1\n  date: 2026-11-03T06:00:00Z\n  session: {ON}\n  message: u-w\n  host: host\n\
             \x20 project: scribe\n\
             \x20 quote: {WEDDING_QUOTE}\n  author:\n    kind: scribe\n    name: session-pass\n\
             ---\n"
        ),
    )
    .unwrap();
    make_private(&path);
    // A read leaves it and says so.
    let shown = setup.run(&["memory", "show"], b"");
    assert!(path.exists());
    assert!(
        text(&shown.stderr).contains("1 format-24 memory item(s) not read"),
        "{}",
        text(&shown.stderr)
    );
    for args in [
        vec!["search", "wedding", "--kind", "memory"],
        vec!["search", "wedding", "--kind", "memory", "--json"],
    ] {
        let found = setup.run(&args, b"");
        assert!(text(&found.stderr).contains("1 format-24 memory item(s) not read"));
    }
    // The first deterministic refresh archives it with no model call.
    setup.run(&["memory", "refresh", "--json"], b"");
    assert!(!path.exists());
    let block = memory_json(&setup, &["show"]);
    assert_eq!(block["now"], json!([]), "{block}");
    let archived = rusqlite::Connection::open(setup.fx.root().join("scribe.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM archive_records", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap();
    assert!(archived >= 1, "the item is archived, not dropped");
}

#[test]
fn an_agent_task_or_continuation_goes_to_next_and_never_to_memory() {
    let setup = Setup::new();
    let ask = "Can you prepare the release notes by 2026-12-01?";
    let resume = "I'll pick it up tomorrow and write it into the routing doc.";
    let named = "My dentist appointment is on 2026-12-04.";
    setup.append(
        ON,
        &[
            line("user", "u-a", ask),
            line("user", "u-c", resume),
            line("user", "u-n", named),
        ],
    );
    let mut body = answer();
    let mut task = memory_element("now", "Prepare the release notes", ask, "u-a");
    task["date"] = json!("2026-12-01");
    // Already in next ("write it into the routing doc"): nothing is added.
    let resumed = memory_element("now", "Write the routing doc", resume, "u-c");
    let mut dentist = memory_element("now", "Dentist appointment", named, "u-n");
    dentist["date"] = json!("2026-12-04");
    dentist["text"] = json!("Their dentist appointment is on 2026-12-04.");
    body["memory"] = json!([task, resumed, dentist]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    let report = pass_on(&setup);
    let pass = &report["passes"][0];
    assert_eq!(pass["result"], "written", "{report}");
    assert_eq!(pass["memory_written"], 0, "{report}");
    assert_eq!(pass["memory_pending"], 0, "{report}");
    assert_eq!(
        pass["memory_refused"],
        json!({"memory_agent_task": 1, "memory_continuation": 1, "memory_named": 1}),
        "{report}"
    );
    assert_eq!(pass["memory_routed"], 1, "{report}");
    let record = setup.record(ON).unwrap();
    assert_eq!(
        record["next"], "- write it into the routing doc\n- Prepare the release notes",
        "{record}"
    );
    assert!(!setup.fx.root().join("memory/now").exists() || memory_text(&setup).is_empty());
    // Never a handoff: the pass wrote no entry.
    let entries = entries_json(&setup, &[]);
    assert_eq!(entries["entries"], json!([]), "{entries}");
    // The audit carries the routed count: one `session:<id>/next` line.
    let audit = audit_log(&setup);
    let routed = audit
        .iter()
        .filter(|line| {
            line["command"] == "session pass" && line["target"] == format!("session:{ON}/next")
        })
        .count();
    assert_eq!(routed, 1, "{audit:?}");
}

#[test]
fn model_next_fits_after_redaction_without_routed_notes() {
    const SECRET: &str = "sv123456";
    for items in [
        vec![format!("{SECRET}{}", "x".repeat(990))],
        vec![format!("{SECRET}{}", "x".repeat(970)), "second step".into()],
        vec![format!("ordinary {SECRET}"), "second step".into()],
    ] {
        let setup = Setup::new();
        setup.append(ON, &[line("user", "u-a", "Continue the work.")]);
        let mut body = answer();
        body["next"] = json!(items);
        body["memory"] = json!([]);
        setup.answer(&body);
        setup.config("[redact]\nenv = [\"TEST_SECRET\"]\n");
        setup.scribe("/scribe on");
        let out = setup.run_pass(
            &["session", "pass", "--session", ON, "--json"],
            &[("TEST_SECRET", SECRET)],
        );
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["passes"][0]["memory_routed"], 0, "{report}");
        let record = setup.record(ON).unwrap();
        let next = record["next"].as_str().unwrap();
        assert!(next.chars().count() <= 1000, "{next}");
        assert!(next.contains("[redacted:TEST_SECRET]"), "{next}");
        assert!(!next.contains(SECRET), "{next}");
        assert_eq!(record["next_open"], next.lines().count(), "{record}");
        if items[0].starts_with("ordinary") {
            assert_eq!(next, "- ordinary [redacted:TEST_SECRET]\n- second step");
        }
    }
}

#[test]
fn routed_titles_fit_the_persisted_next_after_redaction() {
    const SECRET: &str = "sv123456";
    let ask = "Can you prepare the release notes for me?";
    for (length, expected_routed) in [(987, 0_usize), (950, 1)] {
        let setup = Setup::new();
        setup.append(ON, &[line("user", "u-a", ask)]);
        let mut body = answer();
        body["next"] = json!(["x".repeat(length)]);
        let mut task = memory_element("now", SECRET, ask, "u-a");
        task["owner"] = json!("agent");
        body["memory"] = json!([task]);
        setup.answer(&body);
        setup.config("[redact]\nenv = [\"TEST_SECRET\"]\n");
        setup.scribe("/scribe on");
        let out = setup.run_pass(
            &["session", "pass", "--session", ON, "--json"],
            &[("TEST_SECRET", SECRET)],
        );
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            report["passes"][0]["memory_routed"], expected_routed,
            "{report}"
        );
        assert_eq!(
            report["passes"][0]["memory_refused"]["memory_agent_task"],
            1
        );
        let record = setup.record(ON).unwrap();
        let next = record["next"].as_str().unwrap();
        assert!(next.chars().count() <= 1000, "{next}");
        assert_eq!(
            next.contains("[redacted:TEST_SECRET]"),
            expected_routed == 1
        );
        let audit = audit_log(&setup);
        assert_eq!(
            audit
                .iter()
                .filter(|line| line["command"] == "session pass"
                    && line["target"] == format!("session:{ON}/next"))
                .count(),
            expected_routed,
            "{audit:?}"
        );
    }
}

/// A session switched on with one finished window, its transcript holding
/// `original` (`u-o`) and an unrelated turn, and a pending candidate seeded
/// as a row kept before the quote checks: the model's paraphrase only.
fn legacy_candidate_setup(original: &str) -> Setup {
    let setup = Setup::new();
    setup.append(
        ON,
        &[
            line("user", "u-o", original),
            line("user", "u-x", "One more thing about the crews."),
        ],
    );
    let mut body = answer();
    body["memory"] = json!([]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    let first = pass_on(&setup);
    assert_eq!(first["passes"][0]["result"], "written", "{first}");
    support::sql(
        &setup.fx.root(),
        &format!(
            "INSERT INTO now_pending (session, message, subject, text, created)
             VALUES ('{ON}', 'u-o', 'Workshop', 'The user will work on the workshop.',
                     '2026-11-03T06:00:00Z');"
        ),
    );
    setup
}

/// A later turn that dates the workshop, and the model's answer completing
/// the seeded candidate with it.
fn complete_workshop(setup: &Setup) -> Value {
    let dating = "The workshop is on 2026-12-18";
    setup.append(ON, &[line("user", "u-d", dating)]);
    let mut done = memory_element("now", "Workshop", dating, "u-d");
    done["date"] = json!("2026-12-18");
    done["now_kind"] = json!("event");
    done["completes"] = json!("pending-1");
    let mut body = answer();
    body["memory"] = json!([done]);
    setup.answer(&body);
    pass_on(setup)
}

fn pending_rows(setup: &Setup) -> i64 {
    rusqlite::Connection::open(setup.fx.root().join("scribe.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM now_pending", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_legacy_candidate_whose_original_turn_continues_the_work_is_not_completed() {
    let setup = legacy_candidate_setup("We will pick it up when we are back.");
    let report = complete_workshop(&setup);
    let pass = &report["passes"][0];
    assert_eq!(pass["result"], "written", "{report}");
    assert_eq!(pass["memory_written"], 0, "{report}");
    assert_eq!(
        pass["memory_refused"],
        json!({"memory_continuation": 1}),
        "{report}"
    );
    assert!(!setup.fx.root().join("memory/now").exists() || memory_text(&setup).is_empty());
    assert_eq!(pending_rows(&setup), 1, "the candidate is not consumed");
}

#[test]
fn a_legacy_candidate_whose_original_turn_asks_an_agent_is_not_completed() {
    let setup = legacy_candidate_setup("Can you set up the workshop for us?");
    let report = complete_workshop(&setup);
    let pass = &report["passes"][0];
    assert_eq!(pass["memory_written"], 0, "{report}");
    assert_eq!(
        pass["memory_refused"],
        json!({"memory_agent_task": 1}),
        "{report}"
    );
    assert!(!setup.fx.root().join("memory/now").exists() || memory_text(&setup).is_empty());
    assert_eq!(pending_rows(&setup), 1);
}

#[test]
fn a_legacy_candidate_backed_by_an_admissible_turn_is_still_completed() {
    let setup = legacy_candidate_setup("I am running a workshop sometime.");
    let report = complete_workshop(&setup);
    let pass = &report["passes"][0];
    assert_eq!(pass["memory_written"], 1, "{report}");
    assert_eq!(pass["memory_refused"], json!({}), "{report}");
    let shown = memory_json(&setup, &["show", "2026-12-18-workshop"]);
    assert_eq!(shown["kind"], "now", "{shown}");
    assert_eq!(
        pending_rows(&setup),
        0,
        "the completed candidate is dropped"
    );
}

/// A session whose pass may close the wedding item: `ON` has said it is
/// called off.
fn close_setup() -> Setup {
    close_setup_dated("2026-12-12")
}

fn close_setup_dated(wedding_date: &str) -> Setup {
    let setup = memory_setup_dated(wedding_date);
    setup.append(
        ON,
        &[line(
            "user",
            "u-c",
            "The wedding is called off, she cancelled it.",
        )],
    );
    setup.scribe("/scribe on");
    setup
}

fn plugin_call(setup: &Setup, tool: &str, input: Value) -> Value {
    let config = pass::claude_config(&setup.fx);
    pass::plugin_tool(&setup.fx, &[], tool, input, &config).unwrap()
}

/// Another session writes the wedding `now` item.
fn another_session_writes_the_item(setup: &Setup) {
    another_session_writes_the_item_dated(setup, "2026-12-12");
}

fn another_session_writes_the_item_dated(setup: &Setup, wedding_date: &str) {
    let quote = WEDDING_QUOTE.replace("2026-12-12", wedding_date);
    let stem = format!("{wedding_date}-sister-s-wedding");
    setup.write(
        CHILD,
        &[line(
            "user",
            "u-w",
            &format!("{quote} and I'm still on the seating."),
        )],
    );
    setup.scribe_in(CHILD, "/scribe on");
    let report: Value = serde_json::from_slice(&setup.pass_session(CHILD).stdout).unwrap();
    assert_eq!(report["passes"][0]["memory_written"], 1, "{report}");
    assert!(
        setup
            .fx
            .root()
            .join(format!("memory/now/{stem}.md"))
            .exists()
    );
}

/// Apply a close of the wedding item to the prepared window.
fn apply_close(setup: &Setup, prepared: &Value) -> Value {
    apply_close_for(setup, prepared, WEDDING_STEM)
}

fn apply_close_for(setup: &Setup, prepared: &Value, stem: &str) -> Value {
    let mut answer = setup
        .fixed_response(&prepared["window_request"], false)
        .unwrap();
    let mut close = memory_element(
        "close",
        "Sister's wedding",
        "The wedding is called off",
        "u-c",
    );
    close["update"] = json!(stem);
    close["outcome"] = json!("cancelled");
    answer["memory"] = json!([close]);
    plugin_call(
        setup,
        "session-pass-apply",
        json!({
            "basis": prepared["basis"], "cursor": prepared["cursor"],
            "answer": [pass::orbit_output(&answer), null],
        }),
    )
}

/// The plugin's prepare result for a settled item holds to the output schema of
/// each shipped package, whatever its recorded outcome (ORB-33227).
#[test]
fn a_prepared_refresh_with_a_settled_item_satisfies_both_shipped_output_schemas() {
    let case = close_setup();
    another_session_writes_the_item(&case);
    let prepared = plugin_call(&case, "session-pass-prepare", json!({"sessions": [ON]}));
    let applied = apply_close(&case, &prepared);
    assert_eq!(applied["status"], "written", "{applied}");

    let emitted = plugin_call(&case, "memory-refresh-prepare", json!({}));
    assert_eq!(emitted["inputs"]["passed"][0]["outcome"], "cancelled");
    let schemas = ["", "orbit-codex"]
        .map(|package| schema::shipped(package, "schemas/memory-refresh-prepare.output.json"));
    let with_passed = |change: &dyn Fn(&mut Value)| {
        let mut payload = emitted.clone();
        change(&mut payload["inputs"]["passed"][0]);
        payload
    };
    for schema in &schemas {
        assert_eq!(schema::violations(schema, &emitted), Vec::<String>::new());
        // The shipped schema accepts a later Scribe's field at the top level.
        // This Scribe must still declare every field it writes there.
        let mut undeclared = emitted.clone();
        undeclared["extra"] = json!(1);
        assert_eq!(
            schema::violations(schema, &undeclared),
            ["$: unexpected property `extra`"]
        );
        for outcome in [json!("happened"), json!("cancelled"), Value::Null] {
            let payload = with_passed(&|item| item["outcome"] = outcome.clone());
            assert_eq!(
                schema::violations(schema, &payload),
                Vec::<String>::new(),
                "{outcome}"
            );
        }
        for (case, change) in [
            (
                "an unexpected field",
                &(|item: &mut Value| item["extra"] = json!(1)) as &dyn Fn(&mut Value),
            ),
            ("an unknown outcome", &|other_item| {
                other_item["outcome"] = json!("postponed")
            }),
            ("a non-string outcome", &|item| {
                item["outcome"] = json!(true)
            }),
        ] {
            let found = schema::violations(schema, &with_passed(change));
            assert!(
                found
                    .iter()
                    .any(|value| value.starts_with("$.inputs.passed[0]")),
                "{case}: {found:?}"
            );
        }
    }
}

fn item_is_closed(setup: &Setup) -> bool {
    item_is_closed_for(setup, WEDDING_STEM)
}

fn item_is_closed_for(setup: &Setup, stem: &str) -> bool {
    let file = setup.fx.root().join(format!("memory/now/{stem}.md"));
    std::fs::read_to_string(file).is_ok_and(|text| text.contains("\nclosed:\n"))
}

#[test]
fn a_close_of_an_item_added_after_prepare_is_refused() {
    let case = close_setup();
    let prepared = plugin_call(&case, "session-pass-prepare", json!({"sessions": [ON]}));
    assert_eq!(prepared["needs_model"], true, "{prepared}");
    assert!(
        !prepared["window_request"]
            .to_string()
            .contains(WEDDING_STEM),
        "{prepared}"
    );
    another_session_writes_the_item(&case);
    assert!(!item_is_closed(&case));

    let applied = apply_close(&case, &prepared);
    assert_eq!(applied["status"], "written", "{applied}");
    assert!(!item_is_closed(&case), "the unlisted item stays open");
    assert!(
        applied["pass"]["memory_refused"]
            .to_string()
            .contains("unknown"),
        "{applied}"
    );
}

#[test]
fn a_close_of_a_listed_item_closes_it_under_the_store_lock() {
    let case = close_setup();
    another_session_writes_the_item(&case);
    let prepared = plugin_call(&case, "session-pass-prepare", json!({"sessions": [ON]}));
    assert!(
        prepared["window_request"]
            .to_string()
            .contains(WEDDING_STEM),
        "{prepared}"
    );
    let applied = apply_close(&case, &prepared);
    assert_eq!(applied["status"], "written", "{applied}");
    assert!(item_is_closed(&case), "{applied}");
}

#[test]
fn a_close_of_a_listed_item_that_disappeared_since_prepare_is_refused() {
    let case = close_setup();
    another_session_writes_the_item(&case);
    let prepared = plugin_call(&case, "session-pass-prepare", json!({"sessions": [ON]}));
    case.run(
        &[
            "memory",
            "forget",
            WEDDING_STEM,
            "--author",
            "opus",
            "--confirm",
            "--json",
        ],
        b"",
    );
    let file = case.fx.root().join(format!("memory/now/{WEDDING_STEM}.md"));
    assert!(!file.exists());

    let applied = apply_close(&case, &prepared);
    assert_eq!(applied["status"], "written", "{applied}");
    assert!(
        !file.exists(),
        "a refused close does not bring the item back"
    );
}

fn search_ids(setup: &Setup, terms: &str) -> Vec<(String, String)> {
    let out = setup.run(&["search", terms, "--kind", "memory", "--json"], b"");
    let found: Value = serde_json::from_slice(&out.stdout).unwrap();
    found["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hook| {
            (
                hook["id"].as_str().unwrap().to_owned(),
                hook["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn memory_search_reports_skipped_files_and_incomplete_views() {
    let setup = close_setup();
    another_session_writes_the_item(&setup);
    let dir = setup.fx.root().join("memory/milestones");
    setup.fx.create_private_dir_all(&dir);
    let bad = dir.join("2026-12-01-broken.md");
    std::fs::write(&bad, "not a memory document\n").unwrap();
    make_private(&bad);
    support::sql(
        &setup.fx.root(),
        "INSERT INTO memory_journal (created, ops, done) VALUES ('2026-11-29T00:00:00Z', '[]', 0)",
    );
    for terms in ["wedding", "unmatchedword"] {
        for json_mode in [false, true] {
            let mut args = vec!["search", terms, "--kind", "memory"];
            if json_mode {
                args.push("--json");
            }
            let out = setup.run(&args, b"");
            let stderr = text(&out.stderr);
            assert!(stderr.contains("memory_pending"), "{stderr}");
            if json_mode {
                let result: Value = serde_json::from_slice(&out.stdout).unwrap();
                assert!(
                    result["warnings"].as_array().unwrap().iter().any(|window| {
                        window["path"]
                            .as_str()
                            .unwrap()
                            .ends_with("2026-12-01-broken.md")
                            && window["code"] == "store_corrupt"
                    }),
                    "{result}"
                );
                assert_eq!(result["total"], if terms == "wedding" { 1 } else { 0 });
            } else {
                assert!(stderr.contains("2026-12-01-broken.md"), "{stderr}");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn memory_search_reports_a_read_only_copy() {
    use std::os::unix::fs::PermissionsExt;
    let setup = close_setup();
    another_session_writes_the_item(&setup);
    let copy = setup.fx.elsewhere("memory-copy");
    copy_store_preserving_modes(&setup.fx, &copy);
    std::fs::remove_file(copy.join("scribe.db-wal")).unwrap();
    std::fs::remove_file(copy.join("scribe.db-shm")).unwrap();
    std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o500)).unwrap();
    let root = copy.display().to_string();
    for json_mode in [false, true] {
        let mut args = vec!["--root", &root, "search", "wedding", "--kind", "memory"];
        if json_mode {
            args.push("--json");
        }
        let out = setup.fx.check(Cli(&args), Success);
        let stderr = text(&out.stderr);
        assert!(stderr.contains("read-only copy"), "{stderr}");
        assert!(stderr.contains("memory history"), "{stderr}");
    }
    std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn a_closed_item_leaves_the_brief_at_once_is_settled_by_the_next_refresh_and_stays_searchable() {
    let wedding_date =
        (time::OffsetDateTime::now_utc().date() + time::Duration::days(1)).to_string();
    let wedding_stem = format!("{wedding_date}-sister-s-wedding");
    let case = close_setup_dated(&wedding_date);
    another_session_writes_the_item_dated(&case, &wedding_date);
    let wedding = (wedding_stem.clone(), String::from("open"));
    assert_eq!(search_ids(&case, "wedding"), [wedding]);
    assert!(text(&case.run(&["brief"], b"").stdout).contains(&wedding_stem));

    let prepared = plugin_call(&case, "session-pass-prepare", json!({"sessions": [ON]}));
    let applied = apply_close_for(&case, &prepared, &wedding_stem);
    assert_eq!(applied["status"], "written", "{applied}");
    assert!(item_is_closed_for(&case, &wedding_stem), "{applied}");

    // Closed: off the page and the block, still in now/ and in search.
    assert!(!text(&case.run(&["brief"], b"").stdout).contains(&wedding_stem));
    let block = memory_json(&case, &["show"]);
    assert_eq!(block["now"], json!([]), "{block}");
    let closed = (wedding_stem.clone(), String::from("cancelled"));
    assert_eq!(search_ids(&case, "wedding"), [closed]);
    assert!(
        case.fx
            .root()
            .join(format!("memory/now/{wedding_stem}.md"))
            .exists()
    );

    // The first refresh after the close settles it; a cancelled item is
    // never promoted, so it moves to history, where search still finds it.
    let prepared = memory_json(&case, &["prepare"]);
    assert_eq!(
        prepared["passed_stems"],
        json!([wedding_stem]),
        "{prepared}"
    );
    assert_eq!(
        prepared["inputs"]["passed"][0]["stem"], wedding_stem,
        "{prepared}"
    );
    assert_eq!(prepared["inputs"]["now"], json!([]), "{prepared}");
    let mut answer = profile_answer("orbit.");
    answer["milestones"] = json!([{
        "now": wedding_stem, "date": wedding_date,
        "title": "Sister's wedding", "text": "The user's sister married."
    }]);
    let request = |answer: &Value| {
        json!({
            "basis": prepared["basis"], "cursor_to": prepared["cursor_to"],
            "session_ids": prepared["session_ids"], "backlog": prepared["backlog"],
            "passed_stems": prepared["passed_stems"], "answer": answer,
            "allow_retry": false,
        })
        .to_string()
    };
    let refused = case.run_any(&["memory", "apply", "--json"], request(&answer).as_bytes());
    assert_ne!(refused.status.code(), Some(0));
    assert!(
        text(&refused.stdout).contains("profile_milestone")
            || text(&refused.stderr).contains("profile_milestone")
    );
    let written = case.run(
        &["memory", "apply", "--json"],
        request(&profile_answer("orbit.")).as_bytes(),
    );
    let written: Value = serde_json::from_slice(&written.stdout).unwrap();
    assert_eq!(written["removed"], json!([wedding_stem]), "{written}");
    assert!(
        !case
            .fx
            .root()
            .join(format!("memory/now/{wedding_stem}.md"))
            .exists()
    );
    let history = (wedding_stem, String::from("history"));
    assert_eq!(search_ids(&case, "wedding"), [history]);
    assert_eq!(memory_json(&case, &["prepare"])["nothing_new"], true);
}

#[test]
fn memory_search_refuses_the_filters_memory_does_not_carry() {
    let setup = memory_setup();
    for flag in [
        ["--tag", "preferences"],
        ["--project", "scribe"],
        ["--topic", "store"],
        ["--group", "g-1"],
    ] {
        let mut args = vec!["search", "wedding", "--kind", "memory"];
        args.extend(flag);
        let out = setup.run_any(&args, b"");
        assert_eq!(
            out.status.code(),
            Some(2),
            "{flag:?}: {}",
            text(&out.stderr)
        );
        assert!(
            text(&out.stderr).contains("memory carries no tag"),
            "{}",
            text(&out.stderr)
        );
    }
}

#[test]
fn memory_apply_masks_credentials_in_malformed_stdin_errors() {
    const EXPLICIT_SECRET: &str = "test-credential-value-12345";
    const DEFAULT_SECRET: &str = "default-credential-value-67890";
    let apply = |setup: &Setup, args: &[&str], name: &str, secret: &str| -> Output {
        let raw = format!("{{\"basis\": \"{secret}\"}}");
        let mut cmd = setup.fx.cmd(args);
        cmd.env("PATH", &setup.path).env(name, secret);
        setup.fx.check(&mut cmd, Capture.stdin(raw.as_bytes()))
    };
    // A `[redact] env` value mistyped as the basis: `serde` quotes it in the
    // type-mismatch error, so the usage error must carry the masked marker.
    let setup = memory_setup();
    setup.fx.config("[redact]\nenv = [\"TEST_SECRET\"]\n");
    for args in [&["memory", "apply"][..], &["memory", "apply", "--json"]] {
        let out = apply(&setup, args, "TEST_SECRET", EXPLICIT_SECRET);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: {}",
            text(&out.stderr)
        );
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("memory apply expects JSON on stdin"),
            "{stderr}"
        );
        assert!(stderr.contains("[redacted:TEST_SECRET]"), "{stderr}");
        assert!(!stderr.contains(EXPLICIT_SECRET), "{stderr}");
        assert!(!text(&out.stdout).contains(EXPLICIT_SECRET));
    }
    // A default-masked value (`ANTHROPIC_API_KEY`) with no `[redact] env`
    // entry is masked the same way.
    let plain = memory_setup();
    for args in [&["memory", "apply"][..], &["memory", "apply", "--json"]] {
        let out = apply(&plain, args, "ANTHROPIC_API_KEY", DEFAULT_SECRET);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: {}",
            text(&out.stderr)
        );
        let stderr = text(&out.stderr);
        assert!(stderr.contains("[redacted:ANTHROPIC_API_KEY]"), "{stderr}");
        assert!(!stderr.contains(DEFAULT_SECRET), "{stderr}");
        assert!(!text(&out.stdout).contains(DEFAULT_SECRET));
    }
    // The refused request writes nothing durable: no audit line either.
    assert!(support::audit_lines(&setup.fx.root()).is_empty());
    assert!(support::audit_lines(&plain.fx.root()).is_empty());
}

#[test]
fn a_line_the_origin_guard_refuses_reaches_no_window_memory_or_candidate() {
    let preference = "I prefer short progress updates while an agent is working.";
    for (name, claims, body) in [
        (
            "host-synthetic first prompt",
            json!({"promptSource": "sdk", "turnOrigin": "host_synthetic"}),
            format!("{WEDDING_QUOTE}. {preference}"),
        ),
        (
            "peer line without isMeta",
            json!({"promptSource": "sdk", "turnOrigin": "peer"}),
            format!("{WEDDING_QUOTE}. {preference}"),
        ),
        (
            "compaction summary",
            json!({"isCompactSummary": true}),
            format!("{WEDDING_QUOTE}. {preference}"),
        ),
        (
            "compaction summary claimed human",
            json!({"isCompactSummary": true, "promptSource": "sdk", "turnOrigin": "human"}),
            format!("{WEDDING_QUOTE}. {preference}"),
        ),
        (
            "agent wrapper",
            json!({}),
            format!("<agent-message from=\"lead\">{WEDDING_QUOTE}. {preference}</agent-message>"),
        ),
    ] {
        let setup = Setup::new();
        let mut refused = line("user", "u-agent", &body);
        for (key, value) in claims.as_object().unwrap() {
            refused[key] = value.clone();
        }
        setup.append(
            ON,
            &[refused, line("user", "u-own", "Let us review the crews.")],
        );
        let mut answer = answer();
        let mut wedding = memory_element("now", "Sister's wedding", WEDDING_QUOTE, "u-agent");
        wedding["date"] = json!("2026-12-12");
        wedding["now_kind"] = json!("event");
        answer["memory"] = json!([wedding]);
        answer["candidates"] =
            json!([{"quote": preference, "message": "u-agent", "tag": "preferences"}]);
        setup.answer(&answer);
        setup.scribe("/scribe on");
        let report = pass_on(&setup);
        assert_eq!(report["passes"][0]["memory_written"], 0, "{name}: {report}");
        assert_eq!(report["passes"][0]["memory_pending"], 0, "{name}: {report}");
        for prompt in setup.prompts() {
            assert!(!prompt.contains("sister's wedding"), "{name}: {prompt}");
            assert!(!prompt.contains(preference), "{name}: {prompt}");
        }
        assert!(
            !setup.fx.root().join("memory/now").exists() || memory_text(&setup).is_empty(),
            "{name}"
        );
        assert_eq!(proposals(&setup)["proposals"], json!([]), "{name}");
    }
}

#[test]
fn missing_profile_revisions_name_the_empty_store() {
    let setup = Setup::new();
    let block = memory_json(&setup, &["show"]);
    assert_eq!(block["profile"], Value::Null, "{block}");

    for args in [&["restore", "1"][..], &["show", "--revision", "1"][..]] {
        let mut plain = vec!["memory"];
        plain.extend_from_slice(args);
        let out = setup.run_any(&plain, b"");
        assert_eq!(
            out.status.code(),
            Some(1),
            "{args:?}: {}",
            text(&out.stderr)
        );
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("no profile revision 1"),
            "{args:?}: {stderr}"
        );
        assert!(
            stderr.contains("no profile revision has been stored yet"),
            "{args:?}: {stderr}"
        );
        assert!(!stderr.contains("the first is 1"), "{args:?}: {stderr}");

        let mut jsoned = plain.clone();
        jsoned.push("--json");
        let out = setup.run_any(&jsoned, b"");
        assert_eq!(
            out.status.code(),
            Some(1),
            "{jsoned:?}: {}",
            text(&out.stderr)
        );
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("revision_not_found"),
            "{jsoned:?}: {stderr}"
        );
        assert!(
            stderr.contains("no profile revision has been stored yet"),
            "{jsoned:?}: {stderr}"
        );
        assert!(!stderr.contains("the first is 1"), "{jsoned:?}: {stderr}");
    }
    // The refusals write nothing: the profile stays unset.
    let block = memory_json(&setup, &["show"]);
    assert_eq!(block["profile"], Value::Null, "{block}");

    // With stored revisions, a missing number names the latest stored one,
    // and the stored revisions still restore and show as before.
    let setup = memory_setup();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let apply = |prepared: &Value| {
        setup.run(
            &["memory", "apply", "--json"],
            json!({
                "basis": prepared["basis"],
                "cursor_to": prepared["cursor_to"],
                "session_ids": prepared["session_ids"],
                "backlog": prepared["backlog"],
                "passed_stems": prepared["passed_stems"],
                "answer": prepared["answer"],
                "allow_retry": false,
            })
            .to_string()
            .as_bytes(),
        )
    };
    let mut prepared = memory_json(&setup, &["prepare"]);
    prepared["answer"] = profile_answer("scribe, a memory store.");
    let first: Value = serde_json::from_slice(&apply(&prepared).stdout).unwrap();
    assert_eq!(first["revision"], 1, "{first}");
    let profile = std::fs::read_to_string(setup.fx.root().join("memory/profile.md")).unwrap();

    for args in [&["restore", "2"][..], &["show", "--revision", "2"][..]] {
        let mut jsoned = vec!["memory"];
        jsoned.extend_from_slice(args);
        jsoned.push("--json");
        let out = setup.run_any(&jsoned, b"");
        assert_eq!(
            out.status.code(),
            Some(1),
            "{jsoned:?}: {}",
            text(&out.stderr)
        );
        let stderr = text(&out.stderr);
        assert!(
            stderr.contains("revision_not_found"),
            "{jsoned:?}: {stderr}"
        );
        assert!(
            stderr.contains("no profile revision 2"),
            "{jsoned:?}: {stderr}"
        );
        assert!(stderr.contains("the latest is 1"), "{jsoned:?}: {stderr}");
        assert!(!stderr.contains("the first is 1"), "{jsoned:?}: {stderr}");
    }
    // The stored revision still restores and shows as before.
    setup.run(&["memory", "restore", "1", "--json"], b"");
    assert_eq!(
        memory_json(&setup, &["show", "--revision", "1"])["text"],
        json!(profile)
    );
}
