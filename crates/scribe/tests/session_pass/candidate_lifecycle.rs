#[test]
fn candidate_sources_and_existing_statements_are_checked_at_the_binary_boundary() {
    let quote = "I prefer concise messages during lengthy builds.";
    let cases = [
        ("assistant", quote.to_owned(), "u-1", "preferences", false),
        (
            "user",
            format!("Read this: <pasted_content>{quote}</pasted_content>"),
            "u-1",
            "preferences",
            false,
        ),
        (
            "user",
            format!("```text\n{quote}\n```"),
            "u-1",
            "preferences",
            false,
        ),
        ("user", format!("> {quote}"), "u-1", "preferences", false),
        (
            "user",
            quote.to_owned(),
            "missing-turn",
            "preferences",
            false,
        ),
        (
            "user",
            "I never said the model's proposed sentence.".to_owned(),
            "u-1",
            "preferences",
            false,
        ),
        ("user", quote.to_owned(), "u-1", "task", false),
        (
            "user",
            format!("#scribe preferences: {quote}"),
            "u-1",
            "preferences",
            false,
        ),
        ("user", quote.to_owned(), "u-1", "preferences", true),
    ];
    for (role, text, message, tag, existing) in cases {
        let setup = Setup::new();
        setup.write(ON, &[line(role, "u-1", &text)]);
        if existing {
            support::seed_records(&setup.fx.root(), &[&support::entry_text(1, quote)]);
        }
        setup.answer(&candidate_answer(quote, message, tag));
        setup.scribe("/scribe on");
        setup.pass_session(ON);
        assert_eq!(
            proposals(&setup)["total"],
            0,
            "unsafe source or duplicate: {role} {text}"
        );
    }
}

#[test]
fn rejected_candidates_are_never_repeated_and_are_counted_at_session_start() {
    let setup = Setup::new();
    let quote = "I prefer concise messages during lengthy builds.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.scribe("/scribe on");
    setup.run(&["session", "pass", "--session", ON], b"");
    let start = setup.hook("session-start", &setup.payload("SessionStart"));
    assert!(text(&start.stdout).contains("1 proposal to review"));
    type_settlement(&setup, "#scribe reject p-1");
    type_settlement(&setup, "#scribe reject p-1");
    // New turn and punctuation/case changes still name the same statement.
    let repeated = "I prefer concise messages during lengthy builds!";
    setup.append(ON, &[line("user", "u-2", repeated)]);
    setup.answer(&candidate_answer(repeated, "u-2", "preferences"));
    setup.run(&["session", "pass", "--session", ON], b"");
    let ps = proposals(&setup);
    assert_eq!(ps["total"], 1);
    assert_eq!(ps["proposals"][0]["state"], "rejected");
    let es: Value = setup.fx.check(Cli(&["entry", "list", "--json"]), Json);
    assert_eq!(es["total"], 0);
    assert_eq!(
        setup
            .hook("session-start", &setup.payload("SessionStart"))
            .stdout,
        b""
    );
}

#[test]
fn candidates_share_a_three_slot_budget_across_windows_and_keep_cataloging() {
    let setup = Setup::new();
    let lines: Vec<_> = (0..5)
        .map(|count| {
            line(
                "user",
                &format!("u-{count}"),
                &format!("I always choose option {count}."),
            )
        })
        .collect();
    setup.write(ON, &lines);
    let answers: Vec<_> = (0..5)
        .map(|count| {
            Some(candidate_answer(
                &format!("I always choose option {count}."),
                &format!("u-{count}"),
                "preferences",
            ))
        })
        .collect();
    setup.answers(&answers);
    setup.scribe("/scribe on");
    let config = setup.fx.root().join("config.toml");
    std::fs::write(&config, "[catalog]\nwindow_messages = 1\n").unwrap();
    make_private(&config);
    setup.run(&["session", "pass", "--session", ON], b"");
    assert_eq!(proposals(&setup)["total"], 3);
    assert_eq!(setup.record(ON).unwrap()["passes"], 5);
    assert!(!setup.control()["due"].as_bool().unwrap());
}

#[test]
fn candidate_open_cap_is_enforced_even_when_the_model_ignores_it() {
    let setup = Setup::new();
    // The store-wide cap, not the per-tag one.
    setup.config("[tags.preferences.capture]\nmax_open = 20\n");
    setup.write(ON, &[line("user", "u-1", "I always choose option zero.")]);
    setup.answer(&candidate_answer(
        "I always choose option zero.",
        "u-1",
        "preferences",
    ));
    setup.scribe("/scribe on");
    setup.run(&["session", "pass", "--session", ON], b"");
    let template = proposals(&setup)["proposals"][0].clone();
    let full: Vec<_> = (1..=19)
        .map(|count| {
            let mut payload = template.clone();
            payload["id"] = json!(format!("p-{count}"));
            payload["older"] = json!(format!("preferences-{count}"));
            payload["candidate"]["quote"] = json!(format!("Stored preference {count}."));
            payload["candidate"]["statement"] = json!(format!("Stored preference {count}."));
            // A format-14 claim has no `context` (format 24).
            payload["candidate"]
                .as_object_mut()
                .unwrap()
                .remove("context");
            payload
        })
        .collect();
    // The stored claims replace the pass's own: p-1 .. p-19.
    support::sql(&setup.fx.root(), "DELETE FROM claims;");
    seed_claims(&setup.fx.root(), &full);
    let quotes = [
        "I prefer faster incremental compilation.",
        "I always choose a blue interface.",
        "Always retain descriptive error messages.",
    ];
    let turns: Vec<_> = quotes
        .iter()
        .enumerate()
        .map(|(count, quote)| line("user", &format!("cap-{count}"), quote))
        .collect();
    setup.append(ON, &turns);
    let mut body = answer();
    body["candidates"] = json!(
        quotes
            .iter()
            .enumerate()
            .map(|(count, quote)| json!({
                "quote":quote,
                "message":format!("cap-{count}"),
                "tag":"preferences",
            }))
            .collect::<Vec<_>>()
    );
    setup.answer(&body);
    setup.run(&["session", "pass", "--session", ON], b"");
    assert_eq!(proposals(&setup)["total"], 20);
    setup.append(
        ON,
        &[line("user", "u-2", "I prefer detailed release notes.")],
    );
    setup.answer(&candidate_answer(
        "I prefer detailed release notes.",
        "u-2",
        "preferences",
    ));
    setup.run(&["session", "pass", "--session", ON], b"");
    assert_eq!(proposals(&setup)["total"], 20);
    assert_eq!(setup.record(ON).unwrap()["scribed_through"], "u-2");
}

#[test]
fn an_instructed_rejection_keeps_the_claim_from_being_proposed_again() {
    let setup = Setup::new();
    let quote = "I always choose smaller pull requests for easier review.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.scribe("/scribe on");
    setup.run(&["session", "pass", "--session", ON], b"");
    assert_eq!(proposals(&setup)["total"], 1);
    // Daniel's instruction, typed in the aide's interactive session after
    // the pass opened the claim (2_design.md §12.2).
    let aide = "5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e61";
    let words = "reject p-1, it was a one-off";
    let at = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let mut turn = line("user", "aide-1", words);
    turn["timestamp"] = json!(at);
    turn["entrypoint"] = json!("claude-desktop");
    setup.write(aide, &[turn]);
    let rejected: Value = setup.fx.check(
        Cli(&[
            "proposal",
            "settle",
            "p-1",
            "--reject",
            "--author",
            "opus",
            "--session",
            aide,
            "--instruction",
            words,
            "--json",
        ]),
        Json,
    );
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(rejected["closed_reason"], "instructed");
    assert_eq!(setup.entry_count(), 0, "no entry is written");
    // He says it again; the next pass finds the claim and proposes nothing.
    setup.append(ON, &[line("user", "u-2", quote)]);
    setup.answer(&candidate_answer(quote, "u-2", "preferences"));
    setup.run(&["session", "pass", "--session", ON], b"");
    assert_eq!(setup.record(ON).unwrap()["scribed_through"], "u-2");
    let listed = proposals(&setup);
    assert_eq!(listed["total"], 1, "{listed}");
    assert_eq!(listed["proposals"][0]["closed_reason"], "instructed");
}

#[test]
fn candidate_ids_are_reserved_for_approval_and_agent_settlement_is_refused() {
    let setup = Setup::new();
    let quote = "I always choose smaller pull requests for easier review.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.scribe("/scribe on");
    setup.run(&["session", "pass", "--session", ON], b"");
    let denied = setup.fx.check(
        Cli(&[
            "proposal",
            "settle",
            "p-1",
            "--approve",
            "--author",
            "agent",
            "--json",
        ]),
        Code(1),
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&denied.stderr).unwrap()["code"],
        "user_only"
    );
    let direct: Value = setup.fx.check(
        Cli(&[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "agent",
            "Agent analysis with a different content.",
            "--json",
        ]),
        Json,
    );
    assert_eq!(direct["id"], "preferences-2");
    // A line he marks is handed to the agent at Stop, and the entry the
    // agent records for it too skips the id the candidate reserved.
    let id = mark(
        &setup,
        "u-2",
        "A separate decision Daniel explicitly marks. #scribe preferences",
        "preferences",
        "Daniel marks a separate decision.",
        "A separate decision Daniel explicitly marks.",
    );
    assert_eq!(id, "preferences-3");
    assert!(support::exported(&setup.fx.root(), "entries/preferences/preferences-3.md").is_some());
    type_settlement(&setup, "#scribe approve p-1");
    let entry: Value = setup.entry_json("preferences-1");
    assert_eq!(entry["content"], context_of(quote));
    type_settlement(&setup, "#scribe forget preferences-1");
    assert_eq!(proposals(&setup)["proposals"][0]["candidate"]["quote"], "");
    type_settlement(&setup, "#scribe approve p-1");
    let forgotten: Value = setup.entry_json("preferences-1");
    assert_eq!(forgotten["status"], "forgotten");
    assert_eq!(forgotten["content"], "");
}

#[test]
fn interrupted_candidate_approval_is_replayed_once_from_the_durable_proposal() {
    let setup = Setup::new();
    let quote = "I prefer short explanations beside each changed behavior.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.scribe("/scribe on");
    setup.run(&["session", "pass", "--session", ON], b"");
    // Approved journal durable; entry file not yet written at the crash point.
    approve_claim_in_db(&setup.fx.root(), 1);
    setup.run(&["consistency", "scan", "--json"], b"");
    setup.run(&["consistency", "scan", "--json"], b"");
    let es: Value = setup.fx.check(Cli(&["entry", "list", "--json"]), Json);
    assert_eq!(es["total"], 1);
    let entry: Value = setup.entry_json("preferences-1");
    assert_eq!(entry["content"], context_of(quote));
    assert_eq!(entry["author"]["kind"], "user");
}

#[test]
fn approving_a_candidate_covered_by_a_later_entry_writes_no_second_entry() {
    let setup = Setup::new();
    let quote = "I prefer concise commit subjects on every change.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.scribe("/scribe on");
    setup.run(&["session", "pass", "--session", ON], b"");
    assert_eq!(proposals(&setup)["proposals"][0]["older"], "preferences-1");
    let added: Value = setup.fx.check(
        Cli(&[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--project",
            "scribe",
            "--author",
            "opus",
            quote,
            "--json",
        ]),
        Json,
    );
    assert_eq!(added["id"], "preferences-2");
    let out = type_settlement(&setup, "#scribe approve p-1");
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        reply["systemMessage"],
        "scribe: approved p-1 — already covered by preferences-2; no new entry"
    );
    assert!(support::exported(&setup.fx.root(), "entries/preferences/preferences-1.md").is_none());
    let listed: Value = setup.fx.check(Cli(&["entry", "list", "--json"]), Json);
    assert_eq!(listed["total"], 1);
    let proposal = &proposals(&setup)["proposals"][0];
    assert_eq!(proposal["state"], "rejected");
    assert!(proposal["newer"].is_null());
    let replay = type_settlement(&setup, "#scribe approve p-1");
    let again: Value = serde_json::from_slice(&replay.stdout).unwrap();
    let message = again["systemMessage"].as_str().unwrap();
    assert!(message.contains("refused"), "{message}");
    assert!(message.contains("already rejected"), "{message}");
    assert!(!message.contains("preferences-2"), "{message}");
}

fn proposal_with_id<'a>(proposals: &'a [Value], id: &str) -> &'a Value {
    proposals
        .iter()
        .find(|proposal| proposal["id"] == id)
        .unwrap_or_else(|| panic!("missing proposal {id}"))
}

#[test]
fn a_longer_refinement_of_a_rejected_candidate_still_opens() {
    let setup = Setup::new();
    let quote = "I prefer concise messages during lengthy builds";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.scribe("/scribe on");
    setup.run(&["session", "pass", "--session", ON], b"");
    type_settlement(&setup, "#scribe reject p-1");
    let refined = "I prefer concise messages during lengthy builds in every repository";
    setup.append(ON, &[line("user", "u-2", refined)]);
    setup.answer(&candidate_answer(refined, "u-2", "preferences"));
    setup.run(&["session", "pass", "--session", ON], b"");
    let ps = proposals(&setup);
    assert_eq!(ps["total"], 2, "{ps}");
    let list = ps["proposals"].as_array().unwrap();
    assert_eq!(proposal_with_id(list, "p-1")["state"], "rejected");
    let latest = proposal_with_id(list, "p-2");
    assert_eq!(latest["state"], "open");
    assert_eq!(latest["candidate"]["quote"], refined);
}

#[test]
fn consistency_scan_reports_an_approved_candidate_closed_as_covered() {
    let setup = Setup::new();
    let quote = "I prefer short explanations beside each changed behavior.";
    setup.write(ON, &[line("user", "u-1", quote)]);
    setup.answer(&candidate_answer(quote, "u-1", "preferences"));
    setup.scribe("/scribe on");
    setup.run(&["session", "pass", "--session", ON], b"");
    let added: Value = setup.fx.check(
        Cli(&[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--project",
            "scribe",
            "--author",
            "opus",
            quote,
            "--json",
        ]),
        Json,
    );
    assert_eq!(added["id"], "preferences-2");
    approve_claim_in_db(&setup.fx.root(), 1);
    let first = setup.run(&["consistency", "scan", "--json"], b"");
    let report: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(report["covered"][0]["proposal"], "p-1");
    assert_eq!(report["covered"][0]["by"], "preferences-2");
    assert!(report["reapplied"].as_array().unwrap().is_empty());
    assert!(support::exported(&setup.fx.root(), "entries/preferences/preferences-1.md").is_none());
    let settled = &proposals(&setup)["proposals"][0];
    assert_eq!(settled["state"], "rejected");
    assert!(settled["newer"].is_null());
    let listed: Value = setup.fx.check(Cli(&["entry", "list", "--json"]), Json);
    assert_eq!(listed["total"], 1);
    let audit = support::audit_text(&setup.fx.root());
    let covered_lines = audit
        .lines()
        .filter(|line| {
            line.contains("\"command\":\"consistency scan\"")
                && line.contains("\"target\":\"p-1\"")
                && line.contains("\"status\":\"success\"")
        })
        .count();
    assert_eq!(covered_lines, 1, "{audit}");
    setup.run(&["consistency", "scan", "--json"], b"");
    let again = support::audit_text(&setup.fx.root());
    let covered_again = again
        .lines()
        .filter(|line| {
            line.contains("\"command\":\"consistency scan\"")
                && line.contains("\"target\":\"p-1\"")
                && line.contains("\"status\":\"success\"")
        })
        .count();
    assert_eq!(covered_again, 1, "{again}");
    assert_eq!(
        setup.fx.check(Cli(&["entry", "list", "--json"]), Json)["total"],
        1
    );
}

#[test]
fn pass_closes_retired_tag_candidates_before_cap_and_suppresses_their_quotes() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    let cite = |msg: &str| {
        json!({
            "session": ON,
            "message": msg,
            "at": "2026-11-15T00:00:00Z",
            "prompt_sha256": "0".repeat(64),
            "line": 1,
            "cwd": "/nonexistent/work/scribe"
        })
    };
    let mut initial = Vec::new();
    let tags = [
        ("decisions", 7),
        ("task", 7),
        ("finding", 2),
        ("preferences", 2),
        ("standard", 2),
    ];
    let mut other_count = 0usize;
    let mut retired_counts: std::collections::BTreeMap<&str, usize> =
        std::collections::BTreeMap::new();
    for (tag, count) in tags {
        for index in 1..=count {
            other_count += 1;
            let quote = if other_count == 1 {
                String::from("I always prefer retired rule one for builds.")
            } else {
                format!("I always keep {tag} item {index} in the store.")
            };
            let is_active = matches!(tag, "preferences" | "standard");
            if !is_active {
                *retired_counts.entry(tag).or_default() += 1;
            }
            initial.push(json!({
                "id": format!("p-{other_count}"),
                "kind": "candidate",
                "older": format!("{tag}-{index}"),
                "newer": null,
                "candidate": {
                    "tag": tag,
                    "role": "user",
                    "quote": quote,
                    "evidence": null,
                    "cite": cite(&format!("seed-{other_count}")),
                    "project": "scribe",
                    "provider": "claude-code",
                    "host": "host",
                    "admitted": null
                },
                "reason": format!("Unmarked {tag} statement: {quote}"),
                "quotes": [],
                "state": "open",
                "opened_at": "2026-11-15T00:01:00Z",
                "settled_at": null,
                "settled_by": null,
                "author": {"kind": "scribe", "name": "session-pass"},
                "updated_by": null,
                "settled_author": null,
                "closed_reason": null
            }));
        }
    }
    assert_eq!(initial.len(), 20);
    assert_eq!(retired_counts.values().sum::<usize>(), 16);
    seed_claims(&setup.fx.root(), &initial);

    let new_quote = "I prefer concise summaries in every session pass.";
    setup.write(ON, &[line("user", "u-new", new_quote)]);
    setup.answer(&candidate_answer(new_quote, "u-new", "preferences"));
    let audit_before = setup.audit_lines();
    setup.pass_session(ON);

    let listed = proposals(&setup);
    assert_eq!(listed["total"], 21, "{listed}");
    let list = listed["proposals"].as_array().unwrap();
    for number in 1..=16 {
        let payload = proposal_with_id(list, &format!("p-{number}"));
        assert_eq!(payload["state"], "rejected", "{payload}");
        assert_eq!(payload["closed_reason"], "tag_retired", "{payload}");
        assert_eq!(
            payload["settled_author"],
            json!({"kind": "scribe", "name": "tag-retired"}),
            "{payload}"
        );
        assert!(payload["settled_by"].is_null(), "{payload}");
        assert!(!payload["settled_at"].is_null(), "{payload}");
    }
    for number in 17..=20 {
        let payload = proposal_with_id(list, &format!("p-{number}"));
        assert_eq!(payload["state"], "open", "{payload}");
        assert!(payload["closed_reason"].is_null(), "{payload}");
        assert!(payload["settled_author"].is_null(), "{payload}");
    }
    let latest = proposal_with_id(list, "p-21");
    assert_eq!(latest["older"], "preferences-3");
    assert_eq!(latest["state"], "open");
    assert_eq!(latest["candidate"]["quote"], new_quote);
    assert_eq!(setup.entry_count(), 0, "pass writes no entries");

    let new_audit: Vec<Value> = support::audit_lines(&setup.fx.root())
        .into_iter()
        .skip(audit_before)
        .collect();
    let closed_audit_targets: Vec<&str> = new_audit
        .iter()
        .filter(|entry| {
            entry["command"] == "session pass"
                && entry["status"] == "success"
                && entry["target"]
                    .as_str()
                    .is_some_and(|token| token.starts_with("p-"))
        })
        .map(|entry| entry["target"].as_str().unwrap())
        .collect();
    assert_eq!(closed_audit_targets.len(), 16, "{new_audit:?}");
    for index in 1..=16 {
        assert!(closed_audit_targets.contains(&format!("p-{index}").as_str()));
    }

    // A closed candidate's quote stays in the suppression set, and a second
    // pass writes no more closes.
    let dup_quote = "I always prefer retired rule one for builds.";
    setup.append(ON, &[line("user", "u-dup", dup_quote)]);
    setup.answer(&candidate_answer(dup_quote, "u-dup", "preferences"));
    let audit_before_second = setup.audit_lines();
    setup.pass_session(ON);
    assert_eq!(
        proposals(&setup)["total"],
        21,
        "closed candidate quote is still suppressed"
    );
    let second_audit: Vec<Value> = support::audit_lines(&setup.fx.root())
        .into_iter()
        .skip(audit_before_second)
        .collect();
    assert_eq!(second_audit.len(), 1, "only the session pass line");
    assert_eq!(second_audit[0]["target"], format!("session:{ON}"));

    // `proposal list --state rejected` shows `tag_retired` in table and JSON.
    let rejected_json: Value = setup.fx.check(
        Cli(&["proposal", "list", "--state", "rejected", "--json"]),
        Json,
    );
    assert_eq!(rejected_json["total"], 16);
    assert!(
        rejected_json["proposals"]
            .as_array()
            .unwrap()
            .iter()
            .all(|payload| payload["closed_reason"] == "tag_retired")
    );
    let rejected_table = setup.fx.check(
        Cli(&[
            "proposal", "list", "--state", "rejected", "--format", "table",
        ]),
        Text,
    );
    assert!(rejected_table.contains("CLOSED REASON"), "{rejected_table}");
    assert_eq!(
        rejected_table.matches("tag_retired").count(),
        16,
        "{rejected_table}"
    );
}

#[test]
fn pass_with_custom_tag_config_keeps_open_preferences_candidates() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    let config = setup.fx.root().join("config.toml");
    std::fs::write(&config, "[tags.remind]\naction = true\n").unwrap();
    make_private(&config);

    let open_pref = json!({
        "id": "p-1",
        "kind": "candidate",
        "older": "preferences-1",
        "newer": null,
        "candidate": {
            "tag": "preferences",
            "role": "user",
            "quote": "I always prefer clear commit messages.",
            "evidence": null,
            "cite": {
                "session": ON,
                "message": "seed-1",
                "at": "2026-11-15T00:00:00Z",
                "prompt_sha256": "0".repeat(64),
                "line": 1,
                "cwd": "/nonexistent/work/scribe"
            },
            "project": "scribe",
            "provider": "claude-code",
            "host": "host",
            "admitted": null
        },
        "reason": "Unmarked preferences statement: I always prefer clear commit messages.",
        "quotes": [],
        "state": "open",
        "opened_at": "2026-11-15T00:01:00Z",
        "settled_at": null,
        "settled_by": null,
        "author": {"kind": "scribe", "name": "session-pass"},
        "updated_by": null,
        "settled_author": null,
        "closed_reason": null
    });
    seed_claims(&setup.fx.root(), &[open_pref]);

    let new_quote = "I prefer concise summaries in every session pass.";
    setup.write(ON, &[line("user", "u-new", new_quote)]);
    setup.answer(&candidate_answer(new_quote, "u-new", "preferences"));
    setup.pass_session(ON);

    let listed = proposals(&setup);
    assert_eq!(listed["total"], 2, "{listed}");
    let list = listed["proposals"].as_array().unwrap();
    let original = proposal_with_id(list, "p-1");
    assert_eq!(original["state"], "open");
    assert!(original["closed_reason"].is_null());
    let latest = proposal_with_id(list, "p-2");
    assert_eq!(latest["state"], "open");
    assert_eq!(latest["candidate"]["tag"], "preferences");
}
