#[test]
fn a_window_where_no_daniel_turn_fires_a_trigger_requests_no_claims() {
    let setup = Setup::new();
    let quote = "Let us use the blue-green rollout for this migration.";
    setup.write(
        ON,
        &[
            line("user", "u-1", quote),
            // An assistant turn's trigger words never count.
            line("assistant", "a-1", "I always prefer to check first."),
        ],
    );
    // A model that ignores the request still opens nothing.
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    assert_eq!(proposals(&setup)["total"], 0);
    let prompts = setup.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(
        prompts[0].contains("Return candidates: [] (none are requested in this window)."),
        "{}",
        prompts[0]
    );
    assert!(!prompts[0].contains("Already recorded or proposed"));
}

#[test]
fn a_firing_turn_is_named_with_its_tag_and_trigger_and_idea_configured_to_propose_proposes() {
    let setup = Setup::new();
    // Config can put `idea` back on the candidate route.
    setup.config(&support::idea_catcher_on("propose"));
    let idea = "What if we cached the routing table per host?";
    setup.write(
        ON,
        &[
            line("user", "u-plain", "Please look at the routing table."),
            line("user", "u-idea", idea),
        ],
    );
    setup.answer(&candidate_answer(idea, "u-idea", "idea"));
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    let prompt = &setup.prompts()[0];
    assert!(
        prompt.contains(
            "- message u-idea (the user's turn): tag idea (proposed; trigger \"what if we\", matched \"What if we\")"
        ),
        "{prompt}"
    );
    assert!(!prompt.contains("message u-plain"), "{prompt}");
    assert!(
        prompt.contains("- idea: qualifies: The user proposes something that could be built"),
        "{prompt}"
    );
    assert!(!prompt.contains("under written tags:"), "{prompt}");
    let listed = proposals(&setup);
    assert_eq!(listed["total"], 1, "{listed}");
    let payload = &listed["proposals"][0];
    assert_eq!(payload["kind"], "candidate", "the propose route");
    assert_eq!(payload["state"], "open");
    assert_eq!(payload["candidate"]["tag"], "idea");
    assert_eq!(payload["candidate"]["admitted"]["trigger"], "what if we");
    assert_eq!(payload["candidate"]["admitted"]["matched"], "What if we");
}

#[test]
fn pasted_markers_exclude_the_entire_turn_for_both_capture_routes() {
    for route in ["write", "propose"] {
        let setup = Setup::new();
        setup.config(&support::idea_catcher_on(route));
        let quote = "What if we cached the routing table per host?";
        let pasted_quote = "What if we cached the build artifacts per host?";
        let marked = format!(
            "{quote}\n<pasted_content>\n{}\n#scribe idea: cache routing\n</pasted_content>",
            "x".repeat(16_000)
        );
        let plain = format!("{quote}\n<pasted_content>{pasted_quote}</pasted_content>");
        setup.write(
            ON,
            &[
                line("user", "u-marked", &marked),
                line("user", "u-plain", &plain),
            ],
        );
        let mut body = answer();
        body["candidates"] = json!([
            idea_claim(
                quote,
                "u-marked",
                "The user suggests caching the routing table."
            ),
            idea_claim(
                pasted_quote,
                "u-plain",
                "The user suggests caching build artifacts."
            ),
            idea_claim(
                quote,
                "u-plain",
                "The user suggests caching the routing table."
            )
        ]);
        setup.answers(&[Some(body.clone()), Some(body)]);
        setup.scribe("/scribe on");
        setup.pass_session(ON);
        let prompts = setup.prompts();
        assert!(
            prompts
                .iter()
                .all(|prompt| !prompt.contains("- message u-marked (the user's turn): tag idea")),
            "{prompts:?}"
        );
        assert!(
            prompts
                .iter()
                .any(|prompt| prompt.contains("- message u-plain (the user's turn): tag idea")),
            "{prompts:?}"
        );
        let listed = if route == "write" {
            entries_json(&setup, &["--tag", "idea"])
        } else {
            proposals(&setup)
        };
        assert_eq!(listed["total"], 1, "{route}: {listed}");
        let actual = if route == "write" {
            &listed["entries"][0]["quote"]
        } else {
            &listed["proposals"][0]["candidate"]["quote"]
        };
        assert_eq!(actual, quote);
    }
}

#[test]
fn a_marked_turn_supplies_no_written_idea_and_an_unmarked_one_is_written() {
    // §14.7: a turn the user marked with `#scribe` (inside a sentence, or a
    // line that opens with it) is cataloged at Stop, so the pass skips the
    // whole turn, even its unmarked lines. Their unmarked turn is captured.
    let setup = Setup::new();
    setup.config(support::IDEA_CATCHER);
    let inline = "What if we sharded the audit log by month? #scribe";
    let opened = "What if we dropped the popup preview?";
    let opened_turn = format!("{opened}\n#scribe idea: drop the popup preview");
    let plain = "What if we cached the routing table per host?";
    setup.write(
        ON,
        &[
            line("user", "u-inline", inline),
            line("user", "u-opened", &opened_turn),
            line("user", "u-plain", plain),
        ],
    );
    let mut body = answer();
    body["candidates"] = json!([
        idea_claim(
            inline,
            "u-inline",
            "Daniel suggests sharding the audit log by month."
        ),
        idea_claim(
            opened,
            "u-opened",
            "Daniel suggests dropping the popup preview."
        ),
        idea_claim(
            plain,
            "u-plain",
            "Daniel suggests caching the routing table per host."
        ),
    ]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    let prompt = &setup.prompts()[0];
    assert!(
        prompt.contains("- message u-plain (the user's turn): tag idea"),
        "{prompt}"
    );
    assert!(!prompt.contains("- message u-inline:"), "{prompt}");
    assert!(!prompt.contains("- message u-opened:"), "{prompt}");
    let listed = entries_json(&setup, &["--tag", "idea"]);
    assert_eq!(listed["total"], 1, "{listed}");
    assert_eq!(listed["entries"][0]["quote"], plain);
}

#[test]
fn a_marked_turn_supplies_no_candidate_and_an_unmarked_one_proposes() {
    let setup = Setup::new();
    setup.config(&support::idea_catcher_on("propose"));
    let marked = "What if we sharded the audit log by month? #scribe/global";
    let plain = "What if we cached the routing table per host?";
    setup.write(
        ON,
        &[
            line("user", "u-marked", marked),
            line("user", "u-plain", plain),
        ],
    );
    let mut body = answer();
    body["candidates"] = json!([
        {"quote": marked, "message": "u-marked", "tag": "idea", "subject": "the audit log",
         "statement": "Daniel suggests sharding the audit log by month."},
        {"quote": plain, "message": "u-plain", "tag": "idea", "subject": "the routing table",
         "statement": "Daniel suggests caching the routing table per host."}
    ]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    let listed = proposals(&setup);
    assert_eq!(listed["total"], 1, "{listed}");
    assert_eq!(listed["proposals"][0]["candidate"]["quote"], plain);
}

#[test]
fn a_claim_whose_turn_fires_no_trigger_of_its_tag_is_refused() {
    // The model names a firing turn under another tag than the one fired.
    let setup = Setup::new();
    let quote = "I always keep the release notes short.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.answer(&candidate_answer(quote, "u-1", "idea"));
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    assert_eq!(proposals(&setup)["total"], 0);
}

#[test]
fn the_trigger_is_checked_again_under_the_lock_against_the_config_then() {
    // The config changes while the model runs: the turn fired `always` when
    // the request was built, but under the lock `preferences` no longer has
    // that trigger, so the claim is refused and nothing is opened.
    let setup = Setup::new();
    let quote = "I always keep the release notes short.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.scribe("/scribe on");
    let config = setup.fx.root().join("config.toml");
    let changed = config.clone();
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.before_answer.replace(Some(Box::new(move || {
        std::fs::write(
            &changed,
            "[tags.preferences.capture]\ntriggers = [\"from now on\"]\n",
        )
        .unwrap();
        make_private(&changed);
    })));
    setup.pass_session(ON);
    assert!(setup.prompts()[0].contains("message u-1 (the user's turn): tag preferences"));
    assert!(config.exists(), "the fake model rewrote the config");
    assert_eq!(proposals(&setup)["total"], 0);
    assert_eq!(setup.record(ON).unwrap()["scribed_through"], "u-1");
}

#[test]
fn pass_proposes_no_candidate_under_task_without_a_config_declaring_it() {
    let setup = Setup::new();
    let quote = "The migration still has to be filed as work.";
    setup.write(
        ON,
        &[
            line("user", "u-1", "Please plan the migration."),
            line("assistant", "a-work", quote),
        ],
    );
    let mut body = answer();
    body["candidates"] = json!([{"quote": quote, "message": "a-work", "tag": "task"}]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    assert_eq!(proposals(&setup)["total"], 0, "task is not a shipped tag");
}

#[test]
fn no_candidate_is_opened_from_a_tool_payload() {
    let setup = Setup::new();
    let payload_text = "Measured: the cache holds 42 entries after warmup.";
    let tool_line = json!({
        "type": "assistant", "uuid": "a-tool", "timestamp": "2026-11-03T06:00:00Z",
        "cwd": "/nonexistent/work/scribe",
        "message": {"role": "assistant", "content": [
            {"type": "text", "text": "Running the check now."},
            {"type": "tool_use", "name": "Bash", "input": {"command": payload_text}}
        ]}
    });
    setup.write(
        ON,
        &[line("user", "u-1", "Please check the cache."), tool_line],
    );
    let mut body = answer();
    body["candidates"] = json!([{
        "quote": payload_text, "message": "a-tool", "tag": "preferences"
    }]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    assert_eq!(proposals(&setup)["total"], 0, "tool payloads are not turns");
}

#[test]
fn session_start_output_is_the_same_with_many_findings() {
    let setup = Setup::new();
    setup.fx.create_private_dir_all(&setup.fx.root());
    let config = setup.fx.root().join("config.toml");
    std::fs::write(&config, "[tags.finding]\nrequire_evidence = true\n").unwrap();
    make_private(&config);
    let before = setup
        .hook("session-start", &setup.payload("SessionStart"))
        .stdout;
    for count in 0..6 {
        setup.fx.check(
            Cli(&[
                "entry",
                "add",
                "--tag",
                "finding",
                "--author",
                "opus",
                "--related",
                &format!("session:s-{count}"),
                "--evidence",
                "exp-1",
                &format!("Measured widget result {count} holds under load"),
                "--json",
            ]),
            Success,
        );
    }
    let after = setup
        .hook("session-start", &setup.payload("SessionStart"))
        .stdout;
    assert_eq!(before, after, "findings never grow the start line");

    // An intake's pickup refuses a finding: it has no worker.
    let out = setup.fx.check(
        Cli(&["entry", "pickup", "finding-1", "--author", "opus", "--json"]),
        Code(1),
    );
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["code"], "not_action_tag", "{err}");
}

/// specs/preference-claim-review.md, replay fixture 8: the same terse UTC
/// instruction reaches the model as a preference turn only when it carries a
/// shipped trigger, and the turn is offered under the shipped admission text.
#[test]
fn a_terse_preference_turn_without_a_shipped_trigger_never_reaches_the_model() {
    for (said, fires) in [
        ("Show the report timestamps in UTC.", false),
        ("I prefer UTC for the report timestamps.", true),
    ] {
        let setup = Setup::new();
        setup.write(ON, &[line("user", "u-utc", said)]);
        // A model that names the turn anyway opens nothing without a trigger.
        setup.answer(&candidate_answer(said, "u-utc", "preferences"));
        setup.scribe("/scribe on");
        setup.pass_session(ON);
        let prompts = setup.prompts();
        assert_eq!(prompts.len(), 1, "{said}");
        let prompt = &prompts[0];
        assert_eq!(
            prompt.contains("message u-utc (the user's turn)"),
            fires,
            "{prompt}"
        );
        assert_eq!(
            prompt.contains("Return candidates: [] (none are requested in this window)."),
            !fires,
            "{prompt}"
        );
        assert_eq!(
            prompt.contains(support::PREFERENCE_CRITERIA),
            fires,
            "{prompt}"
        );
        assert_eq!(prompt.contains(support::PREFERENCE_NOT), fires, "{prompt}");
        assert_eq!(proposals(&setup)["total"], u64::from(fires), "{said}");
    }
}

/// A full-window retry that returns the same claim, a later pass over the
/// unchanged session, and a retried pass after the claim was rejected each
/// leave exactly the one claim, in its settled state.
#[test]
fn a_retried_preference_claim_opens_once_and_keeps_its_rejection() {
    let setup = Setup::new();
    let quote = "I prefer ISO dates on every future export.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    let mut refused = candidate_answer(quote, "u-1", "preferences");
    refused["topics"] = json!(["Invalid Topic"]);
    let claim = candidate_answer(quote, "u-1", "preferences");
    setup.answers(&[Some(refused), Some(claim.clone())]);
    setup.scribe("/scribe on");
    assert_eq!(setup.pass()["passes"][0]["result"], "written");
    assert_eq!(setup.prompts().len(), 2, "the full-window retry ran");
    let listed = proposals(&setup);
    assert_eq!(listed["total"], 1, "{listed}");
    assert_eq!(listed["proposals"][0]["state"], "open");

    // Nothing new to read: the next pass asks no model and opens nothing.
    setup.pass();
    assert_eq!(setup.prompts().len(), 2);
    assert_eq!(proposals(&setup)["total"], 1);

    // Rejected, the claim stays rejected when a failed window is retried.
    type_settlement(&setup, "#scribe reject p-1");
    setup.append(ON, &[line("user", "u-2", quote)]);
    let retried = candidate_answer(quote, "u-2", "preferences");
    setup.answers(&[None, None, None, Some(retried)]);
    let failed = setup.run_pass(&["session", "pass", "--json"], &[]);
    assert_eq!(failed.status.code(), Some(1), "{}", text(&failed.stderr));
    assert_eq!(setup.prompts().len(), 3);
    // Answers are indexed by call: the retry is the fourth model call.
    let again: Value = serde_json::from_slice(&setup.pass_session(ON).stdout).unwrap();
    assert_eq!(again["passes"][0]["result"], "written", "{again}");
    assert_eq!(setup.prompts().len(), 4);
    let listed = proposals(&setup);
    assert_eq!(listed["total"], 1, "{listed}");
    assert_eq!(listed["proposals"][0]["state"], "rejected");
    let entries: Value = setup.fx.check(Cli(&["entry", "list", "--json"]), Json);
    assert_eq!(entries["total"], 0);
}

#[test]
fn an_indented_pasted_marker_example_does_not_suppress_its_turn() {
    // §5.3: a four-space-indented `#scribe` example in a paste is code, not
    // a marker. A turn opening with one still fires its own-text trigger,
    // while an unindented pasted marker still excludes its whole turn, in
    // both preparation (the firing turns the model sees) and verification
    // (the claim the model may open).
    let setup = Setup::new();
    let quote = "I prefer short column names.";
    let indented =
        format!("<pasted_content>\n    #scribe preferences: sample\n</pasted_content>\n{quote}");
    let marked =
        format!("{quote}\n<pasted_content>\n#scribe preferences: sample\n</pasted_content>");
    setup.write(
        ON,
        &[
            line("user", "u-indented", &indented),
            line("user", "u-marked", &marked),
        ],
    );
    let mut body = answer();
    body["candidates"] = json!([
        {"quote": quote, "message": "u-indented", "tag": "preferences"},
        {"quote": quote, "message": "u-marked", "tag": "preferences"},
    ]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    let prompts = setup.prompts();
    assert!(
        prompts.iter().any(
            |prompt| prompt.contains("- message u-indented (the user's turn): tag preferences")
        ),
        "{prompts:?}"
    );
    assert!(
        prompts.iter().all(|prompt| {
            !prompt.contains("- message u-marked (the user's turn): tag preferences")
        }),
        "{prompts:?}"
    );
    let listed = proposals(&setup);
    assert_eq!(listed["total"], 1, "{listed}");
    assert_eq!(listed["proposals"][0]["candidate"]["quote"], quote);
    assert_eq!(
        listed["proposals"][0]["candidate"]["cite"]["message"],
        "u-indented"
    );
}
