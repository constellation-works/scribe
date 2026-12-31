#[test]
fn config_only_catchers_from_the_spec_catch_from_their_speakers_with_no_code_change() {
    // The orbit collector reads the user, the todo catcher the assistant
    // and the issue example both, on an incident turn; each is only the
    // config block specs/catchers.md documents.
    let setup = Setup::new();
    setup.config(&format!(
        "{}\n{}\n{}",
        catcher_example("orbit"),
        catcher_example("todo"),
        catcher_example("issue")
    ));
    let orbit = "The orbit drain keeps stalling on big backlogs.";
    let todo = "You need to approve the GitHub app install yourself, since it needs your login.";
    let asked = "can you investigate why the drain keeps failing with HTTP 429";
    let found =
        "The root cause was parallel drains sharing one token; fixed by serialising pushes.";
    setup.write(
        ON,
        &[
            line("user", "u-orbit", orbit),
            line("assistant", "a-todo", todo),
            line("user", "u-asked", asked),
            line("assistant", "a-found", found),
            line("user", "u-plain", "Thanks, that is all."),
        ],
    );
    let mut body = answer();
    body["candidates"] = json!([
        written_claim(
            orbit,
            "u-orbit",
            "orbit",
            "The user says the Orbit drain stalls on big backlogs."
        ),
        written_claim(
            todo,
            "a-todo",
            "todo",
            "The user must approve the GitHub app install."
        ),
        written_claim(
            asked,
            "u-asked",
            "issue",
            "The user asked why the drain fails with HTTP 429."
        ),
        written_claim(
            found,
            "a-found",
            "issue",
            "Parallel drains shared one token; serialising pushes fixed it."
        ),
    ]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);

    let prompt = &setup.prompts()[0];
    for listed in [
        "- message u-orbit (the user's turn): tag orbit (written; trigger \"orbit\", matched \"orbit\")",
        "- message a-todo (the assistant's turn): tag todo (written; trigger \"you need to\", matched \"You need to\")",
        "- message u-asked (the user's turn): tag issue (written; trigger \"can you investigate\", matched \"can you investigate\")",
        "- message a-found (the assistant's turn): tag issue (written; trigger \"root cause\", matched \"root cause\")",
    ] {
        assert!(prompt.contains(listed), "{listed}\n{prompt}");
    }
    assert!(!prompt.contains("message u-plain"), "{prompt}");
    // `todo` reads only the assistant: the user's turns never reach it.
    assert!(!prompt.contains("(the user's turn): tag todo"), "{prompt}");

    assert_eq!(
        proposals(&setup)["total"],
        0,
        "write catchers open no claims"
    );
    for (tag, quotes) in [
        ("orbit", vec![(orbit, "user")]),
        ("todo", vec![(todo, "assistant")]),
        ("issue", vec![(asked, "user"), (found, "assistant")]),
    ] {
        let listed = entries_json(&setup, &["--tag", tag]);
        assert_eq!(listed["total"], quotes.len(), "{tag}: {listed}");
        for (quote, role) in quotes {
            let entry = listed["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["quote"] == quote)
                .unwrap_or_else(|| panic!("{tag}: {quote}: {listed}"));
            assert_eq!(entry["content_from"]["role"], role, "{entry}");
            assert_eq!(entry["author"]["name"], "session-pass", "{entry}");
        }
    }
    // Nobody approved what the pass wrote itself, from either speaker:
    // `--user-backed` keeps none of it (2_design.md §16.6).
    let backed = entries_json(&setup, &["--user-backed"]);
    assert_eq!(backed["total"], 0, "{backed}");
    // Readers never give the assistant's words to the user.
    let found: Value = setup.fx.check(
        Cli(&[
            "search",
            "approve GitHub app install",
            "--kind",
            "entry",
            "--json",
        ]),
        Json,
    );
    let hit = found.to_string();
    assert!(hit.contains("the assistant's turn"), "{hit}");
    assert!(hit.contains("The assistant's words:"), "{hit}");
    assert!(!hit.contains("The user's words:"), "{hit}");

    // Cross-window per-tag write allowances: three writes for tag A leave
    // tag B its full three in later windows, regardless of tag order or
    // window split; a fourth write for A stays out; a drafted-but-unwritten
    // claim (outcome = task) spends no slot; proposals keep their shared
    // three-slot cap across tags; catalog mode and per-session reset obey
    // the same rules.
    let orbit_turns = [
        (
            "u-o1",
            "The orbit scheduler drops idle workers during nightly drains.",
            "The user noted the Orbit scheduler drops idle workers during nightly drains.",
        ),
        (
            "u-o2",
            "The orbit dashboard hides retry timestamps on failed receipts.",
            "The user noted the Orbit dashboard hides retry timestamps on failed receipts.",
        ),
        (
            "u-o3",
            "The orbit lockfile lingers after a killed subshell on Linux.",
            "The user noted the Orbit lockfile lingers after a killed subshell on Linux.",
        ),
        (
            "u-o4",
            "The orbit CLI prints ANSI escapes into piped JSON logs.",
            "The user noted the Orbit CLI prints ANSI escapes into piped JSON logs.",
        ),
    ];
    let todo_turns = [
        (
            "a-t1",
            "You need to rotate the staging webhook secret before Friday.",
            "The user must rotate the staging webhook secret before Friday.",
        ),
        (
            "a-t2",
            "You need to confirm the DNS TXT record in the registrar console.",
            "The user must confirm the DNS TXT record in the registrar console.",
        ),
        (
            "a-t3",
            "You need to sign the hardware key release manifest manually.",
            "The user must sign the hardware key release manifest manually.",
        ),
        (
            "a-t4",
            "You need to archive the deprecated billing bucket in the console.",
            "The user must archive the deprecated billing bucket in the console.",
        ),
    ];
    let task_turn = (
        "u-otask",
        "The orbit queue should expose lag metrics; I filed ORB-9101 for it.",
        "The user suggested Orbit queue lag metrics and filed ORB-9101.",
    );
    let proposal_turns = [
        (
            "u-p1",
            "I prefer single-line commit trailers without emoji.",
            "preferences",
        ),
        (
            "u-p2",
            "I always keep migration files numbered sequentially.",
            "preferences",
        ),
        (
            "u-s1",
            "As a standard every release notes file lists breaking changes first.",
            "standard",
        ),
        (
            "u-s2",
            "As a rule every background daemon writes structured JSON logs.",
            "standard",
        ),
    ];

    let build_answer = |claims: Vec<Value>| {
        let mut body = answer();
        body["candidates"] = json!(claims);
        Some(body)
    };

    for (reverse, window_messages, use_catalog) in [
        (false, 3_usize, false),
        (false, 2_usize, false),
        (true, 3_usize, false),
        (false, 3_usize, true),
    ] {
        let setup = Setup::new();
        setup.config(&format!(
            "[catalog]\nwindow_messages = {window_messages}\n{}\n{}",
            catcher_example("orbit"),
            catcher_example("todo"),
        ));
        let mut all_lines = Vec::new();
        let mut all_claims = Vec::new();
        let push_orbit = |lines: &mut Vec<Value>, claims: &mut Vec<Value>| {
            // Three distinct orbit writes plus a 4th that must stay out.
            for (id, quote, statement) in orbit_turns {
                lines.push(line("user", id, quote));
                claims.push(written_claim(quote, id, "orbit", statement));
            }
        };
        let push_todo = |lines: &mut Vec<Value>, claims: &mut Vec<Value>| {
            for (id, quote, statement) in todo_turns {
                lines.push(line("assistant", id, quote));
                claims.push(written_claim(quote, id, "todo", statement));
            }
        };
        if reverse {
            push_todo(&mut all_lines, &mut all_claims);
            push_orbit(&mut all_lines, &mut all_claims);
        } else {
            push_orbit(&mut all_lines, &mut all_claims);
            push_todo(&mut all_lines, &mut all_claims);
        }
        for (id, quote, tag) in proposal_turns {
            all_lines.push(line("user", id, quote));
            all_claims.push(json!({"quote": quote, "message": id, "tag": tag}));
        }
        setup.write(ON, &all_lines);

        let window_answers: Vec<Option<Value>> = all_claims
            .chunks(window_messages)
            .map(|chunk| build_answer(chunk.to_vec()))
            .collect();
        setup.answers(&window_answers);

        if use_catalog {
            let out = setup.run_catalog(&["session", "catalog", ON, "--author", "opus", "--json"]);
            assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        } else {
            setup.scribe("/scribe on");
            setup.pass_session(ON);
        }

        let orbit_entries = entries_json(&setup, &["--tag", "orbit"]);
        let todo_entries = entries_json(&setup, &["--tag", "todo"]);
        let mut orbit_quotes: Vec<&str> = orbit_entries["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["quote"].as_str().unwrap())
            .collect();
        orbit_quotes.sort_unstable();
        let mut expected_orbit: Vec<&str> = orbit_turns[..3]
            .iter()
            .map(|(_, quote, _)| *quote)
            .collect();
        expected_orbit.sort_unstable();
        let mut todo_quotes: Vec<&str> = todo_entries["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["quote"].as_str().unwrap())
            .collect();
        todo_quotes.sort_unstable();
        let mut expected_todo: Vec<&str> =
            todo_turns[..3].iter().map(|(_, quote, _)| *quote).collect();
        expected_todo.sort_unstable();
        assert_eq!(
            orbit_quotes, expected_orbit,
            "reverse={reverse} window_messages={window_messages} catalog={use_catalog}: {orbit_entries}"
        );
        assert_eq!(
            todo_quotes, expected_todo,
            "reverse={reverse} window_messages={window_messages} catalog={use_catalog}: {todo_entries}"
        );
        assert!(
            !orbit_quotes.contains(&orbit_turns[3].1),
            "4th orbit write must stay out"
        );
        assert!(
            !todo_quotes.contains(&todo_turns[3].1),
            "4th todo write must stay out"
        );
        // Proposals retain their shared 3-slot limit across tags.
        let open_proposals = proposals(&setup);
        assert_eq!(
            open_proposals["total"], 3,
            "reverse={reverse} window_messages={window_messages} catalog={use_catalog}: {open_proposals}"
        );
        // When window 1 exhausts orbit (3 orbit in window_messages=3),
        // window 2 holds [u-o4, a-t1, a-t2]: it must omit exhausted u-o4
        // while still listing todo's turns.
        if !reverse && window_messages == 3 && !use_catalog {
            let prompts = setup.prompts();
            assert!(
                !prompts[1].contains("message u-o4"),
                "exhausted orbit turn should be omitted in window 2:\n{}",
                prompts[1]
            );
            assert!(
                prompts[1].contains("message a-t1 (the assistant's turn): tag todo"),
                "todo turn must remain eligible in window 2:\n{}",
                prompts[1]
            );
        }
    }

    // Only committed entries spend slots: a drafted-but-unwritten task claim
    // in window 1 leaves all three orbit slots available across later windows,
    // alongside todo's independent three slots.
    let setup = Setup::new();
    setup.config(&format!(
        "[catalog]\nwindow_messages = 2\n{}\n{}",
        catcher_example("orbit"),
        catcher_example("todo"),
    ));
    let mut task_claim = written_claim(task_turn.1, task_turn.0, "orbit", task_turn.2);
    task_claim["outcome"] = json!("task");
    task_claim["task"] = json!("ORB-9101");
    setup.write(
        ON,
        &[
            line("user", task_turn.0, task_turn.1),
            line("user", orbit_turns[0].0, orbit_turns[0].1),
            line("user", orbit_turns[1].0, orbit_turns[1].1),
            line("user", orbit_turns[2].0, orbit_turns[2].1),
            line("assistant", todo_turns[0].0, todo_turns[0].1),
            line("assistant", todo_turns[1].0, todo_turns[1].1),
            line("assistant", todo_turns[2].0, todo_turns[2].1),
        ],
    );
    setup.answers(&[
        build_answer(vec![
            task_claim,
            written_claim(
                orbit_turns[0].1,
                orbit_turns[0].0,
                "orbit",
                orbit_turns[0].2,
            ),
        ]),
        build_answer(vec![
            written_claim(
                orbit_turns[1].1,
                orbit_turns[1].0,
                "orbit",
                orbit_turns[1].2,
            ),
            written_claim(
                orbit_turns[2].1,
                orbit_turns[2].0,
                "orbit",
                orbit_turns[2].2,
            ),
        ]),
        build_answer(vec![
            written_claim(todo_turns[0].1, todo_turns[0].0, "todo", todo_turns[0].2),
            written_claim(todo_turns[1].1, todo_turns[1].0, "todo", todo_turns[1].2),
        ]),
        build_answer(vec![written_claim(
            todo_turns[2].1,
            todo_turns[2].0,
            "todo",
            todo_turns[2].2,
        )]),
    ]);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    assert_eq!(entries_json(&setup, &["--tag", "orbit"])["total"], 3);
    assert_eq!(entries_json(&setup, &["--tag", "todo"])["total"], 3);

    // Per-session reset: a second session in the same pass run gets its own
    // full per-tag write allowances after the first session exhausts orbit.
    let setup = Setup::new();
    setup.config(&format!(
        "[catalog]\nwindow_messages = 3\n{}\n{}",
        catcher_example("orbit"),
        catcher_example("todo"),
    ));
    let session_one_lines: Vec<Value> = orbit_turns[..3]
        .iter()
        .map(|(id, quote, _)| line("user", id, quote))
        .collect();
    let session_two_lines: Vec<Value> = [
        line(
            "user",
            "c-o1",
            "The orbit worker cache ignores custom TLS roots.",
        ),
        line(
            "assistant",
            "c-t1",
            "You need to verify the staging certificate chain after upload.",
        ),
    ]
    .to_vec();
    setup.write(ON, &session_one_lines);
    setup.write(CHILD, &session_two_lines);
    setup.answers(&[
        build_answer(
            orbit_turns[..3]
                .iter()
                .map(|(id, quote, statement)| written_claim(quote, id, "orbit", statement))
                .collect(),
        ),
        build_answer(vec![
            written_claim(
                "The orbit worker cache ignores custom TLS roots.",
                "c-o1",
                "orbit",
                "The user noted the Orbit worker cache ignores custom TLS roots.",
            ),
            written_claim(
                "You need to verify the staging certificate chain after upload.",
                "c-t1",
                "todo",
                "The user must verify the staging certificate chain after upload.",
            ),
        ]),
    ]);
    setup.scribe_in(ON, "/scribe on");
    setup.scribe_in(CHILD, "/scribe on");
    setup.run(
        &[
            "session",
            "pass",
            "--session",
            ON,
            "--session",
            CHILD,
            "--json",
        ],
        b"",
    );
    assert_eq!(entries_json(&setup, &["--tag", "orbit"])["total"], 4);
    assert_eq!(entries_json(&setup, &["--tag", "todo"])["total"], 1);
}

#[test]
fn an_assistant_quote_under_a_user_catcher_is_refused() {
    // `orbit` reads the user only: a claim quoting the assistant's turn is
    // not one of the listed turns, and the store writes nothing.
    let setup = Setup::new();
    setup.config(&catcher_example("orbit"));
    let said = "I restarted the orbit drain on the box.";
    setup.write(
        ON,
        &[
            line("user", "u-1", "Please restart it."),
            line("assistant", "a-1", said),
        ],
    );
    let mut body = answer();
    body["candidates"] = json!([written_claim(
        said,
        "a-1",
        "orbit",
        "The drain was restarted."
    )]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    assert!(
        setup.prompts()[0].contains("Return candidates: [] (none are requested in this window)."),
        "{}",
        setup.prompts()[0]
    );
    assert_eq!(entries_json(&setup, &["--tag", "orbit"])["total"], 0);
}

#[test]
fn max_open_caps_one_tags_open_claims_and_leaves_the_others_theirs() {
    let setup = Setup::new();
    setup.config("[tags.preferences.capture]\nmax_open = 1\n");
    let quotes = [
        ("u-1", "I always want short commit subjects.", "preferences"),
        (
            "u-2",
            "I prefer tabs to spaces in Makefiles.",
            "preferences",
        ),
        (
            "u-3",
            "As a standard every repo keeps a CHANGELOG.",
            "standard",
        ),
    ];
    setup.write(
        ON,
        &quotes
            .iter()
            .map(|(id, quote, _)| line("user", id, quote))
            .collect::<Vec<_>>(),
    );
    let mut body = answer();
    body["candidates"] = json!(
        quotes
            .iter()
            .map(|(id, quote, tag)| json!({"quote": quote, "message": id, "tag": tag}))
            .collect::<Vec<_>>()
    );
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    let open = proposals(&setup);
    let tags: Vec<&str> = open["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|payload| payload["candidate"]["tag"].as_str().unwrap())
        .collect();
    assert_eq!(tags, ["preferences", "standard"], "{open}");
    assert_eq!(open["proposals"][0]["candidate"]["quote"], quotes[0].1);
}

#[test]
fn approved_assistant_claim_shows_statement_and_assistant_words_in_ask_and_search() {
    let setup = Setup::new();
    setup.config(
        "[tags.notes]\n\
         description = \"Noteworthy assistant observations.\"\n\n\
         [tags.notes.capture]\n\
         from = \"assistant\"\n\
         route = \"propose\"\n\
         triggers = [\"root cause\"]\n",
    );
    let quote = "The root cause is that parallel drains share a single auth token.";
    let context = concat!(
        "The user and the agent investigated repeated drain stalls. The agent reported that ",
        "parallel drains share one auth token and collide on refresh.",
    );
    setup.write(
        ON,
        &[
            line("user", "u-1", "Why does the drain stall?"),
            line("assistant", "a-1", quote),
        ],
    );
    let mut pass_body = answer();
    pass_body["candidates"] = json!([{
        "quote": quote,
        "message": "a-1",
        "tag": "notes",
        "context": context,
        "subject": "shared drain auth token"
    }]);
    setup.answer(&pass_body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);

    let open = proposals(&setup);
    assert_eq!(open["total"], 1, "{open}");
    assert_eq!(open["proposals"][0]["candidate"]["role"], "assistant");
    let id = open["proposals"][0]["id"].as_str().unwrap().to_owned();
    type_settlement(&setup, &format!("#scribe approve {id}"));

    let shown: Value = setup.entry_json("notes-1");
    assert_eq!(shown["author"]["kind"], "agent");
    assert_eq!(shown["author"]["name"], "assistant");
    assert_eq!(shown["content"], context);
    assert_eq!(shown["quote"], quote);
    assert_eq!(
        shown["stated_by"],
        json!({"kind": "scribe", "name": "session-pass"})
    );

    // The user approved the claim, so it is user-backed though the words
    // are the assistant's.
    let backed = entries_json(&setup, &["--user-backed"]);
    assert_eq!(backed["total"], 1, "{backed}");
    assert_eq!(backed["entries"][0]["id"], "notes-1", "{backed}");

    let table = setup.fx.check(
        Cli(&["entry", "show", "notes-1", "--format", "table"]),
        Text,
    );
    assert!(
        table.contains("scribe's statement of the assistant's turn"),
        "{table}"
    );
    assert!(!table.contains("the user's turn"), "{table}");

    // `scribe search` labels it as scribe's statement of the assistant's turn
    // with the assistant's quote, never as an agent note or the user's words.
    let found: Value = setup.fx.check(
        Cli(&[
            "search",
            "parallel drains share",
            "--kind",
            "entry",
            "--json",
        ]),
        Json,
    );
    assert_eq!(found["total"], 1, "{found}");
    let snippet = found["hits"][0]["snippet"].as_str().unwrap();
    assert!(
        snippet.contains("scribe's statement of the assistant's turn:"),
        "{snippet}"
    );
    assert!(
        snippet.contains(&format!("The assistant's words: \"{quote}\"")),
        "{snippet}"
    );
    assert!(!snippet.contains("agent note"), "{snippet}");
    assert!(!snippet.contains("The user's words"), "{snippet}");
    assert!(!snippet.contains("the user's turn"), "{snippet}");
}

#[test]
fn approved_assistant_claim_refuses_content_update_and_stays_readable() {
    let setup = Setup::new();
    setup.config(
        "[tags.notes]\n\
         description = \"Noteworthy assistant observations.\"\n\n\
         [tags.notes.capture]\n\
         from = \"assistant\"\n\
         route = \"propose\"\n\
         triggers = [\"root cause\"]\n",
    );
    let quote = "The root cause is that parallel drains share a single auth token.";
    let context = concat!(
        "The user and the agent investigated repeated drain stalls. The agent reported that ",
        "parallel drains share one auth token and collide on refresh.",
    );
    setup.write(
        ON,
        &[
            line("user", "u-1", "Why does the drain stall?"),
            line("assistant", "a-1", quote),
        ],
    );
    let mut pass_body = answer();
    pass_body["candidates"] = json!([{
        "quote": quote,
        "message": "a-1",
        "tag": "notes",
        "context": context,
        "subject": "shared drain auth token"
    }]);
    setup.answer(&pass_body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);

    let open = proposals(&setup);
    let id = open["proposals"][0]["id"].as_str().unwrap().to_owned();
    type_settlement(&setup, &format!("#scribe approve {id}"));

    let before: Value = setup.entry_json("notes-1");

    // Content edits (even alongside metadata flags) must be refused before
    // changing the approved assistant-context entry, keeping it readable.
    let out = setup.fx.check(
        Cli(&[
            "entry",
            "update",
            "notes-1",
            "--author",
            "opus",
            "--content",
            "Rewritten by opus.",
            "--add-topic",
            "drains",
            "--json",
        ]),
        Capture,
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["code"], "not_agent_note", "{err}");

    let after_refusal: Value = setup.entry_json("notes-1");
    assert_eq!(after_refusal, before);

    // Metadata-only updates remain allowed and keep `stated_by` intact.
    let patched: Value = setup.fx.check(
        Cli(&[
            "entry",
            "update",
            "notes-1",
            "--author",
            "opus",
            "--add-topic",
            "drains",
            "--add-related",
            "repo:scribe",
            "--json",
        ]),
        Json,
    );
    assert_eq!(patched["content"], context);
    assert_eq!(
        patched["stated_by"],
        json!({"kind": "scribe", "name": "session-pass"})
    );
    assert_eq!(patched["topics"], json!(["drains"]));
    assert_eq!(patched["related"], json!(["repo:scribe"]));
    let reread: Value = setup.entry_json("notes-1");
    assert_eq!(reread["content"], context);
    assert_eq!(
        reread["stated_by"],
        json!({"kind": "scribe", "name": "session-pass"})
    );
    assert_eq!(reread["topics"], json!(["drains"]));
    assert_eq!(reread["related"], json!(["repo:scribe"]));
    assert_eq!(reread["admitted"], before["admitted"]);
}

#[test]
fn older_approved_assistant_finding_refuses_content_update() {
    let quote = "Measured: the reviewer mix alone predicts a 7-point first-pass gap.";
    let setup = setup_stored_assistant_finding_candidate(quote);
    type_settlement(&setup, "#scribe approve p-1");
    let before: Value = setup.entry_json("finding-1");

    let out = setup.fx.check(
        Cli(&[
            "entry",
            "update",
            "finding-1",
            "--author",
            "opus",
            "--content",
            "Rewritten finding.",
            "--json",
        ]),
        Capture,
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["code"], "not_agent_note", "{err}");

    let after: Value = setup.entry_json("finding-1");
    assert_eq!(after, before);
}

#[test]
fn unmatched_session_matrix_outcomes() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    let before = setup.control_bytes();
    let reason = setup.scribe(&format!("/scribe link {UNKNOWN}"));
    let expected = support::session_id_outcome("manual_link");
    assert_eq!(expected["exit"], 0); // scribe observed hook exit 0
    assert!(
        reason.contains(expected["value"].as_str().unwrap()),
        "{reason}"
    );
    assert_eq!(setup.audit_codes().last().unwrap(), &expected["code"]);
    assert_eq!(setup.control_bytes(), before);
    let out = setup.run_any(&["session", "pass", "--session", UNKNOWN, "--json"], b"");
    let expected = support::session_id_outcome("session_pass");
    assert_eq!(
        out.status.code(),
        expected["exit"]
            .as_i64()
            .map(|count| i32::try_from(count).unwrap())
    );
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], expected["code"]);
}
