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

    // Across multiple windows of one session run, each write catcher keeps its
    // own three-entry allowance, independent of tag order and window split.
    let orbit_turns = [
        (
            "u-o1",
            "Orbit scheduler queues drop stalled leases after thirty seconds.",
            "The user reports Orbit scheduler queues drop stalled leases.",
        ),
        (
            "u-o2",
            "Orbit plugin sandbox denies outbound sockets during prepare.",
            "The user notes Orbit plugin sandbox denies outbound sockets.",
        ),
        (
            "u-o3",
            "Orbit routine breakers pause after three consecutive timeouts.",
            "The user observes Orbit routine breakers pause after three timeouts.",
        ),
        (
            "u-o4",
            "Orbit workspace doctor verifies lockfile digests on startup.",
            "The user mentions Orbit workspace doctor verifies lockfile digests.",
        ),
    ];
    let todo_turns = [
        (
            "a-t1",
            "You need to rotate the staging webhook signing certificate today.",
            "The user must rotate the staging webhook signing certificate.",
        ),
        (
            "a-t2",
            "You must approve the billing threshold increase in the console.",
            "The user must approve the billing threshold increase.",
        ),
        (
            "a-t3",
            "Manual step: confirm the DNS TXT verification record on the registrar.",
            "The user must confirm the DNS TXT verification record.",
        ),
    ];
    let prop_turns = [
        (
            "u-p1",
            "I prefer tabular summaries with aligned numeric columns.",
            "preferences",
        ),
        (
            "u-p2",
            "I always want deterministic UTC timestamps in audit logs.",
            "preferences",
        ),
        (
            "u-s1",
            "As a standard every crate declares explicit dependency boundaries.",
            "standard",
        ),
        (
            "u-s2",
            "Our standard requires explicit schema migrations for column additions.",
            "standard",
        ),
    ];

    // Matrix: (reverse tag order, window_messages, with_task_claim, use_catalog).
    // Three committed writes for A leave B its full three; reversing tags or
    // changing the window split preserves eligible writes; a fourth for A
    // stays out; a drafted-but-unwritten task claim spends no slot; proposals
    // retain their shared 3-slot limit across tags.
    for (reverse, window_messages, with_task_claim, use_catalog) in [
        (false, 3, false, false),
        (true, 3, false, false),
        (false, 2, false, false),
        (false, 3, true, false),
        (false, 3, false, true),
    ] {
        let setup = Setup::new();
        setup.config(&format!(
            "[catalog]\nwindow_messages = {window_messages}\n{}\n{}",
            catcher_example("orbit"),
            catcher_example("todo"),
        ));
        let task_turn = (
            "u-otask",
            "Orbit backlog pruning keeps stale drafts out; filed ORB-9901 for that.",
            "The user suggests Orbit backlog pruning, already filed as ORB-9901.",
        );
        let mut all_turns: Vec<(Value, Value)> = Vec::new();
        let make_orbit = || {
            let mut items: Vec<(Value, Value)> = Vec::new();
            if with_task_claim {
                let mut task_claim = written_claim(task_turn.1, task_turn.0, "orbit", task_turn.2);
                task_claim["outcome"] = json!("task");
                task_claim["task"] = json!("ORB-9901");
                items.push((line("user", task_turn.0, task_turn.1), task_claim));
            }
            for (id, quote, stmt) in orbit_turns {
                items.push((
                    line("user", id, quote),
                    written_claim(quote, id, "orbit", stmt),
                ));
            }
            items
        };
        let make_todo = || {
            todo_turns
                .iter()
                .map(|(id, quote, stmt)| {
                    (
                        line("assistant", id, quote),
                        written_claim(quote, id, "todo", stmt),
                    )
                })
                .collect::<Vec<_>>()
        };
        if reverse {
            all_turns.extend(make_todo());
            all_turns.extend(make_orbit());
        } else {
            all_turns.extend(make_orbit());
            all_turns.extend(make_todo());
        }
        for (id, quote, tag) in prop_turns {
            all_turns.push((
                line("user", id, quote),
                json!({"quote": quote, "message": id, "tag": tag}),
            ));
        }

        let session_id = if use_catalog { NEVER } else { ON };
        let transcript_lines: Vec<Value> = all_turns.iter().map(|(turn, _)| turn.clone()).collect();
        setup.write(session_id, &transcript_lines);

        // One scripted model answer per window supplying every candidate in that window.
        let window_answers: Vec<Option<Value>> = all_turns
            .chunks(window_messages)
            .map(|chunk| {
                let mut body = answer();
                body["candidates"] = json!(
                    chunk
                        .iter()
                        .map(|(_, claim)| claim.clone())
                        .collect::<Vec<_>>()
                );
                Some(body)
            })
            .collect();
        setup.answers(&window_answers);

        if use_catalog {
            let out = setup.run_catalog(&["session", "catalog", NEVER, "--author", "opus"]);
            assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        } else {
            setup.scribe("/scribe on");
            setup.pass_session(ON);
        }

        let case = format!(
            "reverse={reverse} window_messages={window_messages} task={with_task_claim} catalog={use_catalog}"
        );
        let orbit_entries = entries_json(&setup, &["--tag", "orbit"]);
        let mut orbit_by_id: Vec<(&str, &str)> = orbit_entries["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["id"].as_str().unwrap(),
                    entry["quote"].as_str().unwrap(),
                )
            })
            .collect();
        orbit_by_id.sort_by_key(|(id, _)| *id);
        assert_eq!(
            orbit_by_id,
            vec![
                ("orbit-1", orbit_turns[0].1),
                ("orbit-2", orbit_turns[1].1),
                ("orbit-3", orbit_turns[2].1),
            ],
            "{case}: task-outcome claim must not spend a slot and fourth orbit write stays out: {orbit_entries}"
        );

        let todo_entries = entries_json(&setup, &["--tag", "todo"]);
        let mut todo_by_id: Vec<(&str, &str)> = todo_entries["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["id"].as_str().unwrap(),
                    entry["quote"].as_str().unwrap(),
                )
            })
            .collect();
        todo_by_id.sort_by_key(|(id, _)| *id);
        assert_eq!(
            todo_by_id,
            vec![
                ("todo-1", todo_turns[0].1),
                ("todo-2", todo_turns[1].1),
                ("todo-3", todo_turns[2].1),
            ],
            "{case}: three orbit writes must leave todo its full three slots: {todo_entries}"
        );

        // Proposals retain their shared 3-slot limit across tags.
        let open = proposals(&setup);
        assert_eq!(
            open["total"], 3,
            "{case}: proposals keep shared 3-slot cap across tags: {open}"
        );

        // When orbit filled its 3 slots in window 1, window 2 omits exhausted
        // orbit turns from its prompt and gives todo its full 3-slot allowance.
        if !reverse && window_messages == 3 && !with_task_claim && !use_catalog {
            let prompts = setup.prompts();
            assert!(
                !prompts[1].contains("message u-o4"),
                "exhausted orbit turn must be omitted from window 2 prompt:\n{}",
                prompts[1]
            );
            assert!(
                prompts[1].contains("at most 3 under written tags (todo: 3)"),
                "window 2 prompt must still grant todo its full allowance:\n{}",
                prompts[1]
            );
        }
    }

    // Per-session reset: a second switched-on session in the same pass run
    // gets a fresh 3-write allowance for orbit after the first spent its 3.
    let reset_setup = Setup::new();
    reset_setup.config(&catcher_example("orbit"));
    let second_orbit = [
        (
            "u-s2-1",
            "Orbit lease renewal retries cleanly after transient SQLite busy.",
            "The user says Orbit lease renewal retries cleanly.",
        ),
        (
            "u-s2-2",
            "Orbit fan-in joins skipped branches without dropping errors.",
            "The user notes Orbit fan-in preserves worker errors.",
        ),
        (
            "u-s2-3",
            "Orbit job steps bound output payloads before checkpointing.",
            "The user mentions Orbit job steps bound output payloads.",
        ),
    ];
    reset_setup.write(
        ON,
        &orbit_turns[..3]
            .iter()
            .map(|(id, quote, _)| line("user", id, quote))
            .collect::<Vec<_>>(),
    );
    reset_setup.write(
        NEVER,
        &second_orbit
            .iter()
            .map(|(id, quote, _)| line("user", id, quote))
            .collect::<Vec<_>>(),
    );
    let mut first_body = answer();
    first_body["candidates"] = json!(
        orbit_turns[..3]
            .iter()
            .map(|(id, quote, stmt)| written_claim(quote, id, "orbit", stmt))
            .collect::<Vec<_>>()
    );
    let mut second_body = answer();
    second_body["candidates"] = json!(
        second_orbit
            .iter()
            .map(|(id, quote, stmt)| written_claim(quote, id, "orbit", stmt))
            .collect::<Vec<_>>()
    );
    reset_setup.answers(&[Some(first_body), Some(second_body)]);
    reset_setup.scribe_in(ON, "/scribe on");
    reset_setup.scribe_in(NEVER, "/scribe on");
    reset_setup.pass();
    assert_eq!(
        entries_json(&reset_setup, &["--tag", "orbit"])["total"],
        6,
        "each session in one pass run gets its own three orbit write slots"
    );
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
