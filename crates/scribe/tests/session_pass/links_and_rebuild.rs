/// Only Scribe's own worker leaves out a linked chat of another provider
/// (docs/design/worker/2_design.md §6): a window the plugin binds to the
/// chat's provider still reads it.
#[test]
fn a_window_the_plugin_binds_reads_a_linked_chat_of_another_provider() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    assert_eq!(setup.pass()["passes"][0]["result"], "written");
    setup.write(CHILD, &[line("user", "c-1", "Fix the flaky test.")]);
    setup.scribe_in(CHILD, &format!("/scribe on --from {ON}"));
    support::sql(
        &setup.fx.root(),
        &format!(
            "UPDATE sessions SET provider = 'codex', sw_provider = 'codex'
             WHERE provider_session = '{ON}'"
        ),
    );
    let mut config = pass::claude_config(&setup.fx);
    config["session_provider_only"] = json!(true);
    config["session_claude_code_crew"] = json!("haiku");

    let prepared = pass::plugin_step(
        &setup.fx,
        &[],
        "prepare",
        json!({"sessions": [CHILD]}),
        &config,
    )
    .unwrap();

    assert_eq!(prepared["needs_model"], true, "{prepared}");
    assert_eq!(
        prepared["window_request"]["linked"][0]["session"], ON,
        "{prepared}"
    );
}

#[test]
fn a_session_links_to_its_parent_and_its_pass_reads_the_parent_as_context() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    assert_eq!(setup.pass()["passes"][0]["result"], "written");
    setup.write(
        CHILD,
        &[line(
            "user",
            "c-1",
            "Side session: fix the flaky test only.",
        )],
    );

    // Refused, each with its code, and nothing switched or linked.
    let reason = setup.scribe_in(CHILD, &format!("/scribe link {ON}"));
    assert!(reason.contains("refused"), "{reason}");
    let reason = setup.scribe_in(CHILD, &format!("/scribe on --from {UNKNOWN}"));
    assert!(reason.contains("refused"), "{reason}");
    let reason = setup.scribe_in(CHILD, &format!("/scribe on --from {CHILD}"));
    assert!(reason.contains("cannot link to itself"), "{reason}");
    assert_eq!(
        setup.switch_of(CHILD),
        Value::Null,
        "a refusal switches nothing"
    );
    assert_eq!(
        setup.audit_codes()[3..],
        [
            json!("link_session_off"),
            json!("link_unknown_session"),
            json!("link_self")
        ]
    );

    // Switched on and linked in one command; the link waits on the switch
    // until the first pass writes the record.
    let reason = setup.scribe_in(CHILD, &format!("/scribe on --from {ON}"));
    assert!(
        reason.starts_with(&format!(
            "scribe: on — this session is cataloged from now on and linked: spawned_from {ON}"
        )),
        "{reason}"
    );
    assert_eq!(setup.switch_of(CHILD)["on"], true);
    assert_eq!(
        setup.switch_of(CHILD)["pending_links"],
        json!([{"type": "spawned_from", "session": ON}])
    );
    let reason = setup.scribe_in(CHILD, &format!("/scribe link {ON}"));
    assert!(reason.ends_with("nothing changed"), "{reason}");

    // The parent links back to its child: a cycle, refused.
    let audit = setup.audit_lines();
    let reason = setup.scribe_in(ON, &format!("/scribe link {CHILD} --type continues"));
    assert!(reason.contains("cycle"), "{reason}");
    assert_eq!(setup.audit_codes()[audit..], [json!("link_cycle")]);

    // The child's pass carries the parent's latest record as context.
    let before = setup.prompts().len();
    let report = setup.pass();
    assert_eq!(report["passes"][0]["session"], CHILD, "{report}");
    let prompts = setup.prompts();
    assert_eq!(prompts.len(), before + 1);
    let prompt = &prompts[before];
    for part in [
        format!("--- Linked session (data): this session was spawned from session {ON} ---"),
        String::from("title: Defining crew levels"),
        String::from("Daniel defined what level 4 means for crews."),
        String::from("do not retell the linked session"),
    ] {
        assert!(prompt.contains(&part), "{part:?} missing from:\n{prompt}");
    }

    // The link moved onto the child's record; the parent shows the child.
    assert_eq!(setup.switch_of(CHILD)["pending_links"], json!([]));
    let child = setup.record(CHILD).unwrap();
    assert_eq!(
        child["links"],
        json!([{"type": "spawned_from", "session": ON, "title": "Defining crew levels"}])
    );
    assert_eq!(child["related"], json!([]), "related is unchanged");
    let parent = setup.record(ON).unwrap();
    assert_eq!(parent["links"], json!([]));
    assert_eq!(
        parent["children"],
        json!([{"type": "spawned_from", "session": CHILD, "title": "Defining crew levels"}])
    );
    let tree: Value = serde_json::from_slice(
        &setup
            .run(&["session", "list", "--tree", "--json"], b"")
            .stdout,
    )
    .unwrap();
    let order: Vec<&str> = tree["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|session| session["id"].as_str().unwrap())
        .collect();
    assert_eq!(order, [ON, CHILD]);
    let plain = setup.run(&["session", "list", "--tree"], b"");
    let rows: Vec<Vec<String>> = text(&plain.stdout)
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect();
    assert_eq!(
        rows[1][..2],
        ["s-2".to_owned(), "s-1".to_owned()],
        "PARENT column"
    );
}

#[test]
fn s9_answers_write_bounded_segments_instead_of_one_outcome() {
    let setup = Setup::new();
    setup.append(
        ON,
        &[
            line("user", "u-2", "A second thread."),
            line("assistant", "a-2", "A third thread."),
        ],
    );
    setup.scribe("/scribe on");
    let mut body = answer();
    body.as_object_mut().unwrap().remove("outcome");
    body["open"] = Value::Null;
    body["new"] = json!(["u-1", "u-2", "a-2"].map(|id| json!({
        "starts_at": id, "heading": format!("Thread {id}"), "text": "é".repeat(900),
        "topics": [], "related": []
    })));
    setup.answer(&body);
    let out = setup.run_pass(&["session", "pass", "--json"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let record = setup.record(ON).unwrap();
    assert_eq!(record["log"].as_array().unwrap().len(), 3);
    assert_eq!(record["log"][0]["state"], "sealed");
    assert_eq!(record["log"][0]["last_message"], "a-1");
    assert_eq!(record["log"][1]["last_message"], "u-2");
    assert_eq!(record["log"][2]["state"], "open");
}

#[test]
fn a_pass_refuses_when_the_record_changed_since_it_was_loaded() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    setup.pass();
    setup.append(
        ON,
        &[
            line("user", "u-2", "More work."),
            line("assistant", "a-2", "Done."),
        ],
    );
    let root = setup.fx.root();
    setup.before_answer.replace(Some(Box::new(move || {
        support::sql(
            &root,
            &format!(
                "UPDATE sessions SET updated = '2030-01-01T00:00:00Z',
                      summary = 'Rebuilt summary.' WHERE provider_session = '{ON}'"
            ),
        );
    })));
    let out = setup.run_pass(&["session", "pass", "--session", ON, "--json"], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["passes"][0]["result"], "failed");
    assert_eq!(report["passes"][0]["error_code"], "record_changed");
    assert!(
        report["passes"][0]["error"]
            .as_str()
            .unwrap()
            .contains("changed since it was loaded"),
        "{}",
        report["passes"][0]["error"]
    );
    let record = setup.record(ON).unwrap();
    assert_eq!(
        record["updated"], "2030-01-01T00:00:00Z",
        "the rebuilt record is kept"
    );
    assert_eq!(record["summary"], "Rebuilt summary.");
    assert_eq!(record["scribed_through"], "a-1", "{record}");
    assert_eq!(setup.control()["due"], true, "the session stays due");
}

#[test]
fn a_pass_refuses_when_its_switch_changed_since_it_was_loaded() {
    use scribe_core::testing::StoreTestReads;
    let setup = Setup::new();
    setup.scribe("/scribe on");
    setup.pass();
    setup.append(
        ON,
        &[
            line("user", "u-2", "More work."),
            line("assistant", "a-2", "Done."),
        ],
    );
    let record_before = setup.record(ON).unwrap();
    // The session is switched off while the model answers. The record and
    // transcript are unchanged, so only the switch precondition refuses.
    let root = setup.fx.root();
    setup.before_answer.replace(Some(Box::new(move || {
        scribe_core::Store::open(&root)
            .update_control(|state| {
                scribe_core::control::switch(
                    state,
                    &ON.parse().unwrap(),
                    &scribe_core::control::Switch::Off,
                    time::OffsetDateTime::now_utc(),
                )
            })
            .unwrap();
    })));
    let out = setup.run_pass(&["session", "pass", "--session", ON, "--json"], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["passes"][0]["result"], "failed");
    assert_eq!(report["passes"][0]["error_code"], "record_changed");
    // The record view carries the switch, so compare the fields a write changes.
    let record = setup.record(ON).unwrap();
    for field in ["updated", "scribed_through", "summary", "log", "passes"] {
        assert_eq!(record[field], record_before[field], "{field}");
    }
    assert_eq!(setup.control()["on"], false, "the switch change is kept");
}

#[test]
fn a_catalog_of_a_forgotten_session_with_a_record_is_refused_before_any_model_call() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    setup.pass();
    let forgot = text(&type_settlement(&setup, "#scribe forget s-1").stdout);
    assert!(forgot.contains("scribe: forgot s-1"), "{forgot}");
    let calls = setup.prompts().len();
    let out = setup.run_any(
        &["session", "catalog", ON, "--author", "opus", "--json"],
        b"",
    );
    assert_eq!(out.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "session_forgotten", "{error}");
    assert_eq!(
        setup.prompts().len(),
        calls,
        "a forgotten session takes no model call"
    );
    assert_eq!(setup.checkpoint_count(), 0);
}

#[test]
fn a_catalog_of_a_forgotten_session_never_passed_is_refused_before_any_model_call() {
    let setup = Setup::new();
    // Switched on, never passed: a switch row with no record.
    let mut payload = setup.payload("UserPromptSubmit");
    payload["session_id"] = json!(NEVER);
    payload["transcript_path"] = json!(setup.transcript(NEVER));
    payload["prompt"] = json!("/scribe on");
    setup.hook("user-prompt-submit", &payload);
    let forgot = text(&type_settlement(&setup, &format!("#scribe forget {NEVER}")).stdout);
    assert!(forgot.contains("scribe: forgot s-"), "{forgot}");
    let calls = setup.prompts().len();
    let out = setup.run_any(
        &["session", "catalog", NEVER, "--author", "opus", "--json"],
        b"",
    );
    assert_eq!(out.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "session_forgotten", "{error}");
    assert_eq!(
        setup.prompts().len(),
        calls,
        "a forgotten session takes no model call"
    );
    assert_eq!(setup.checkpoint_count(), 0);
}

#[test]
fn a_pass_window_that_fails_rolls_its_closures_back_and_audits_none() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    let proposal = json!({
        "id": "p-1",
        "kind": "candidate",
        "older": "decisions-1",
        "newer": null,
        "candidate": {
            "tag": "decisions",
            "role": "user",
            "quote": "I always keep decisions item 1 documented.",
            "evidence": null,
            "cite": {
                "session": ON,
                "message": "u-1",
                "at": "2026-11-03T06:00:00Z",
                "prompt_sha256": "0".repeat(64),
                "line": 1,
                "cwd": "/nonexistent/work/scribe"
            },
            "project": "scribe",
            "provider": "claude-code",
            "host": "host",
            "admitted": null
        },
        "reason": "Unmarked decisions statement.",
        "quotes": [],
        "state": "open",
        "opened_at": "2026-11-03T06:00:00Z",
        "settled_at": null,
        "settled_by": null,
        "author": {"kind": "scribe", "name": "session-pass"},
        "updated_by": null,
        "settled_author": null,
        "closed_reason": null
    });
    seed_claims(&setup.fx.root(), &[proposal]);

    // A trigger refuses the record's row, so the window's transaction fails
    // after it closed the claim (phase 7: the closure and the record commit
    // together, so nothing persisted is left to audit).
    support::sql(
        &setup.fx.root(),
        "CREATE TRIGGER staged_failure BEFORE UPDATE ON sessions WHEN NEW.has_record = 1
         BEGIN SELECT RAISE(ABORT, 'staged failure'); END;",
    );
    let out = setup.run_pass(&["session", "pass", "--session", ON, "--json"], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["passes"][0]["result"], "failed");
    assert_eq!(
        report["passes"][0]["error_code"], "store_database",
        "{report}"
    );
    // The failed pass backs the session off, so the next run moves on.
    assert_eq!(setup.control()["due"], true);
    assert_eq!(setup.control()["consecutive_failures"], 1);
    assert!(setup.control()["retry_after"].is_string());

    let stored = support::proposals_doc(&setup.fx.root());
    assert_eq!(stored["proposals"][0]["state"], "open");
    assert_eq!(stored["proposals"][0]["closed_reason"], Value::Null);

    let pass_lines: Vec<Value> = support::audit_lines(&setup.fx.root())
        .into_iter()
        .filter(|line| line["command"] == "session pass")
        .collect();
    let closures: Vec<&Value> = pass_lines
        .iter()
        .filter(|line| line["status"] == "success" && line["target"] == "p-1")
        .collect();
    assert!(closures.is_empty(), "{pass_lines:?}");
    let failures: Vec<&Value> = pass_lines
        .iter()
        .filter(|line| line["status"] == "failure" && line["error_code"] == "store_database")
        .collect();
    assert_eq!(failures.len(), 1, "{pass_lines:?}");
}

#[test]
fn a_catalog_switch_stays_audited_when_post_commit_archive_cleanup_fails() {
    use scribe_core::app::session::{CatalogInput, Command, exec};
    use scribe_core::composition::Context;
    use scribe_core::testing::db::CRASH_BEFORE_REMOVAL;

    let setup = Setup::new();
    setup
        .fx
        .create_private_dir_all(&setup.fx.root().join("pre-sqlite-fixture"));
    let file = setup.fx.root().join("pre-sqlite-fixture/old.txt");
    std::fs::write(&file, "archive").unwrap();
    support::make_private(&file);
    let ctx = Context::at(
        setup.fx.root(),
        Some(setup.project.parent().unwrap().to_owned()),
    );
    let id = ON.parse().unwrap();
    let author = "opus".parse().unwrap();
    CRASH_BEFORE_REMOVAL.with(|flag| flag.set(true));
    let result = exec(
        &ctx,
        Command::Catalog(CatalogInput {
            id: &id,
            author: &author,
            project: None,
            provider: scribe_core::Provider::ClaudeCode,
        }),
    );
    assert_eq!(result.err().unwrap().code(), "io_error");
    assert_eq!(
        support::control(&setup.fx.root())["sessions"][ON]["on"],
        true
    );
    let records = support::audit_lines(&setup.fx.root());
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0]["status"], "success");
    assert_eq!(records[0]["target"], format!("session:{ON}"));
}

// A fan-in over an Orbit agent activity holds its step output: the answer
// beside Orbit's record of the invocation (`argv_redacted`, `provider`, ...).
// Apply reads the answer alone, and still refuses a field the model added.
#[test]
fn apply_reads_the_answer_from_an_orbit_activity_output() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    let config = pass::claude_config(&setup.fx);
    let call = |tool: &str, input| pass::plugin_tool(&setup.fx, &[], tool, input, &config);
    let prepared = call("session-pass-prepare", json!({"sessions": [ON]})).unwrap();
    assert_eq!(prepared["needs_model"], true, "{prepared}");
    let answer = setup
        .fixed_response(&prepared["window_request"], false)
        .unwrap();
    let apply = |answer: Value| {
        json!({
            "basis": prepared["basis"], "cursor": prepared["cursor"],
            "answer": [answer, null],
        })
    };

    let mut invented = answer.clone();
    invented["segments"] = json!([]);
    let refused = call("session-pass-apply", apply(pass::orbit_output(&invented))).unwrap_err();
    let refused: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert!(
        refused.to_string().contains("unknown field `segments`"),
        "{refused}"
    );
    assert_eq!(setup.checkpoint_count(), 0);

    let record = pass::orbit_output(&answer);
    assert!(record["argv_redacted"].is_array(), "{record}");
    let written = call("session-pass-apply", apply(record)).unwrap();
    assert_eq!(written["status"], "written", "{written}");
    assert_eq!(written["pass"]["windows"], 1, "{written}");
}
