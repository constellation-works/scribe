// One membership rule (docs/design/0-scribe/specs/session-labels.md §3): every
// join adds its own member, and only a proven clear moves capture on.

/// A session's typed line `text`, dated far after every join.
fn said(session: &str, text: &str) -> Value {
    row(session, text, "user", &format!("{text} typed by the user"))
}

/// The `ended`, cursor and byte progress of `session`'s membership.
fn frozen_state(fixture: &Fixture, session: &str) -> (Option<String>, Option<String>, Option<i64>) {
    rusqlite::Connection::open(fixture.root().join("scribe.db"))
        .unwrap()
        .query_row(
            "SELECT m.ended, m.turn_cursor, p.offset FROM group_members m
             LEFT JOIN group_claude_progress p USING (position) WHERE m.session = ?1",
            [session],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}

fn typed_line(fixture: &Fixture, session: &str, line: &str) -> Value {
    let path = transcript_path(fixture, session);
    let out = hook(
        fixture,
        &["hook", "user-prompt-submit"],
        json!({"session_id":session,"transcript_path":path,"cwd":fixture.home(),"prompt":line}),
        &[],
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// `session`'s seat in `group`: its name, role and chain.
fn place(group: &Value, session: &str) -> (String, String, Value) {
    let seats = group["seats"].as_array().unwrap();
    let mut found = seats.iter().filter(|seat| {
        let members = seat["transcripts"].as_array().unwrap();
        members.contains(&json!(session))
    });
    let seat = found.next().unwrap();
    assert!(found.next().is_none(), "{group}");
    let field = |name: &str| seat[name].as_str().unwrap().to_owned();
    (field("name"), field("role"), seat["transcripts"].clone())
}

#[test]
fn a_handed_over_seat_leaves_both_sessions_saved_and_says_so() {
    let fixture = seated_group();
    let b_flags = ["--role", "lead", "--replace"];
    let args = [
        &["group", "join", "g-1", "--author", "aide", "--as", "chief"][..],
        &b_flags,
    ]
    .concat();
    let out = fixture.check(
        with_env(&args, "CLAUDE_CODE_SESSION_ID", SESSION_B),
        Success,
    );
    let told = text(&out.stderr);
    for notice in [
        "until it runs `scribe group leave` or the group closes",
        "Handing its work to another chat does not stop this",
        "--as and --role are ignored",
        "no other session was removed",
    ] {
        assert!(told.contains(notice), "{notice}: {told}");
    }
    let group = show_group(&fixture, SESSION_A, "g-1");
    let own = |id: &str| (id[..8].to_owned(), String::from("member"), json!([id]));
    assert_eq!(place(&group, SESSION_A), own(SESSION_A));
    assert_eq!(place(&group, SESSION_B), own(SESSION_B));
    // The successor holds nothing of the opener's, so it cannot close.
    assert_close_refused(&fixture, SESSION_B);

    // Both go on typing, and both are saved.
    let switches = invoke(&fixture, SESSION_A, &["session", "list"], 0);
    for (id, word) in [(SESSION_A, "earlierorchid"), (SESSION_B, "laterorchid")] {
        let path = transcript(&fixture, id, &[row(id, "u", "user", QUOTE), said(id, word)]);
        stop(&fixture, id, &path, &[]);
        assert_eq!(stored_turns(&fixture, id), ["u", word]);
    }
    assert_eq!(
        invoke(&fixture, SESSION_A, &["session", "list"], 0),
        switches,
        "a group switches no recording on"
    );
    // Only its own leave ends the earlier one, and it takes no one along.
    invoke(&fixture, SESSION_A, &["group", "leave"], 0);
    assert!(stored_turns(&fixture, SESSION_A).is_empty());
    assert_eq!(stored_turns(&fixture, SESSION_B), ["u", "laterorchid"]);
}

#[test]
fn a_join_keeps_an_older_named_membership_and_joins_no_second_group() {
    let fixture = seated_group();
    older_seat(&fixture, "chief", "lead", &[SESSION_A]);
    let before = show_group(&fixture, SESSION_A, "g-1");
    let plain = ["group", "join", "g-1", "--author", "aide"];
    for flags in [
        &[][..],
        &["--as", "other"],
        &["--role", "other"],
        &["--replace"],
    ] {
        let joined = invoke(&fixture, SESSION_A, &[&plain[..], flags].concat(), 0);
        assert_eq!(joined, before, "{flags:?}");
    }
    open(&fixture);
    let refused = join(&fixture, SESSION_A, "g-2", &["--replace"], 1);
    assert_eq!(refused["code"], "group_membership");

    // One an older build displaced leaves before it joins again.
    join(&fixture, SESSION_B, "g-1", &[], 0);
    older_seat(&fixture, "chief", "lead", &[SESSION_A, SESSION_B]);
    for flags in [&[][..], &["--replace"]] {
        let refused = join(&fixture, SESSION_A, "g-1", flags, 1);
        assert_eq!(refused["code"], "seat_occupied", "{flags:?}");
        assert!(
            refused["error"]
                .as_str()
                .unwrap()
                .contains("scribe group leave")
        );
    }
    close_as(&fixture, SESSION_A);
    let closed = show_group(&fixture, SESSION_A, "g-1");
    join(&fixture, SESSION_C, "g-1", &[], 1);
    assert_eq!(show_group(&fixture, SESSION_A, "g-1"), closed);
}

#[test]
fn a_clear_moves_capture_to_one_successor_once_and_freezes_the_predecessor() {
    let fixture = seated_group();
    let a_rows = [
        row(SESSION_A, "u", "user", QUOTE),
        said(SESSION_A, "beforeorchid"),
    ];
    let a_path = transcript(&fixture, SESSION_A, &a_rows);
    stop(&fixture, SESSION_A, &a_path, &[]);
    let (_, cursor, offset) = frozen_state(&fixture, SESSION_A);
    assert_eq!(cursor.as_deref(), Some("beforeorchid"));

    // B typed before the edge was read. That gap is not filled.
    let edge = json!({"type":"derived-from","sessions":[{"via":"clear","id":SESSION_A}]});
    let b_rows = |extra: &[Value]| {
        let mut rows = vec![
            edge.clone(),
            row_at(SESSION_B, "gap", "user", "gaporchid", OLD),
        ];
        rows.extend_from_slice(extra);
        transcript(&fixture, SESSION_B, &rows)
    };
    let b_path = b_rows(&[]);
    let start = || {
        session_start(
            &fixture,
            SESSION_B,
            Some(&b_path),
            "clear",
            "claude-desktop",
        )
    };
    let audits = support::audit_lines(&fixture.root()).len();
    let told = start().to_string();
    for notice in [
        "saved to g-1 from now",
        "earlier ones here were not added",
        "saves no more there",
    ] {
        assert!(told.contains(notice), "{notice}: {told}");
    }
    let moved = (member_rows(&fixture), frozen_state(&fixture, SESSION_A));
    assert!(moved.1.0.is_some());
    assert_eq!((&moved.1.1, &moved.1.2), (&cursor, &offset));
    assert_eq!(support::audit_lines(&fixture.root()).len(), audits + 1);
    start();
    join(&fixture, SESSION_B, "g-1", &[], 0);
    assert_eq!(
        (member_rows(&fixture), frozen_state(&fixture, SESSION_A)),
        moved
    );

    // A second successor of A, and one of two predecessors, need their own join.
    for (id, clears) in [
        (SESSION_C, &[SESSION_A][..]),
        (SESSION_D, &[SESSION_A, SESSION_B]),
    ] {
        let path = cleared_transcript(&fixture, id, id, clears);
        let reply = session_start(&fixture, id, Some(&path), "clear", "claude-desktop");
        assert!(reply.to_string().contains("scribe group join"), "{reply}");
        assert_eq!(member_rows(&fixture), moved.0);
    }
    join(&fixture, SESSION_C, "g-1", &[], 0);
    let group = show_group(&fixture, SESSION_A, "g-1");
    assert_eq!(place(&group, SESSION_B).2, json!([SESSION_A, SESSION_B]));
    assert_eq!(place(&group, SESSION_C).2, json!([SESSION_C]));

    // The predecessor goes on typing: nothing is saved, and its row stays put.
    let mut rows = a_rows.to_vec();
    rows.push(said(SESSION_A, "afterorchid"));
    transcript(&fixture, SESSION_A, &rows);
    stop(&fixture, SESSION_A, &a_path, &[]);
    assert_eq!(frozen_state(&fixture, SESSION_A), moved.1);
    assert_eq!(stored_turns(&fixture, SESSION_A), ["u", "beforeorchid"]);
    b_rows(&[said(SESSION_B, "successororchid")]);
    stop(&fixture, SESSION_B, &b_path, &[]);
    assert_eq!(stored_turns(&fixture, SESSION_B), ["successororchid"]);
    for (word, total) in [
        ("beforeorchid", 1),
        ("successororchid", 1),
        ("afterorchid", 0),
        ("gaporchid", 0),
    ] {
        assert_eq!(search_group(&fixture, word)["total"], total, "{word}");
    }
    // The verified continuation of the opener closes; its fork does not.
    assert_close_refused(&fixture, SESSION_C);
    assert_eq!(close_as(&fixture, SESSION_B).status.code(), Some(0));
}

#[test]
fn a_join_in_another_group_leaves_the_cleared_predecessor_saved_in_its_own() {
    let fixture = seated_group();
    open(&fixture);
    cleared_transcript(&fixture, SESSION_B, SESSION_C, &[SESSION_A]);
    join(&fixture, SESSION_B, "g-2", &[], 0);
    assert!(frozen_state(&fixture, SESSION_A).0.is_none());
    let group = show_group(&fixture, SESSION_B, "g-2");
    assert_eq!(place(&group, SESSION_B).2, json!([SESSION_B]));
}

#[test]
fn no_member_is_saved_again_when_the_one_after_it_goes() {
    for by_clear in [true, false] {
        for ending in ["leave", "forget", "move"] {
            let case = format!("cleared: {by_clear}, {ending}");
            let fixture = seated_group();
            let mut rows = vec![row(SESSION_A, "u", "user", QUOTE)];
            let path = transcript(&fixture, SESSION_A, &rows);
            if by_clear {
                cleared_transcript(&fixture, SESSION_B, SESSION_C, &[SESSION_A]);
            }
            join(&fixture, SESSION_B, "g-1", &[], 0);
            if !by_clear {
                older_seat(&fixture, "chief", "lead", &[SESSION_A, SESSION_B]);
            }
            rows.push(said(SESSION_A, "duringorchid"));
            transcript(&fixture, SESSION_A, &rows);
            stop(&fixture, SESSION_A, &path, &[]);

            let line = match ending {
                "forget" => format!("#scribe forget {SESSION_B}"),
                "move" => format!("/scribe group move {SESSION_B} elsewhere"),
                _ => format!("/scribe group remove {SESSION_B}"),
            };
            typed_line(&fixture, SESSION_D, &line);
            assert!(frozen_state(&fixture, SESSION_A).0.is_some(), "{case}");
            rows.push(said(SESSION_A, "afterorchid"));
            transcript(&fixture, SESSION_A, &rows);
            stop(&fixture, SESSION_A, &path, &[]);
            let start = session_start(
                &fixture,
                SESSION_A,
                Some(&path),
                "startup",
                "claude-desktop",
            );
            assert!(
                start.to_string().contains("not saved to a group"),
                "{case}: {start}"
            );
            assert_eq!(stored_turns(&fixture, SESSION_A), ["u"], "{case}");
            // The one that went is not put back by the edge it came from.
            if ending == "leave" && by_clear {
                let b_path = transcript_path(&fixture, SESSION_B);
                session_start(
                    &fixture,
                    SESSION_B,
                    Some(&b_path),
                    "startup",
                    "claude-desktop",
                );
                assert_eq!(member_rows(&fixture), 1, "{case}");
            }
        }
    }
}

#[test]
fn a_clear_is_not_carried_over_after_a_leave_a_close_or_a_forget() {
    for ending in ["leave", "close", "forget"] {
        let fixture = seated_group();
        join(&fixture, SESSION_C, "g-1", &[], 0);
        match ending {
            "leave" => drop(invoke(&fixture, SESSION_A, &["group", "leave"], 0)),
            "close" => assert_eq!(close_as(&fixture, SESSION_A).status.code(), Some(0)),
            _ => drop(typed_line(
                &fixture,
                SESSION_D,
                &format!("#scribe forget {SESSION_A}"),
            )),
        }
        let before = member_rows(&fixture);
        let path = cleared_transcript(&fixture, SESSION_B, SESSION_D, &[SESSION_A]);
        session_start(&fixture, SESSION_B, Some(&path), "clear", "claude-desktop");
        assert_eq!(member_rows(&fixture), before, "{ending}");
        let path = transcript(
            &fixture,
            SESSION_B,
            &[
                json!({"type":"derived-from","sessions":[{"via":"clear","id":SESSION_A}]}),
                said(SESSION_B, "unsavedorchid"),
            ],
        );
        stop(&fixture, SESSION_B, &path, &[]);
        assert!(stored_turns(&fixture, SESSION_B).is_empty(), "{ending}");
    }
}

#[test]
fn a_clear_moves_nothing_when_its_audit_record_is_refused() {
    let fixture = seated_group();
    let path = cleared_transcript(&fixture, SESSION_B, SESSION_C, &[SESSION_A]);
    let audit = fixture.root().join("audit.jsonl");
    let kept = std::fs::read(&audit).unwrap();
    std::fs::remove_file(&audit).unwrap();
    fixture.create_private_dir_all(&audit);
    let payload = json!({"session_id":SESSION_B,"hook_event_name":"SessionStart",
        "source":"clear","transcript_path":path});
    let mut start = fixture.cmd(&["hook", "session-start", "--json"]);
    start.env("CLAUDE_CODE_ENTRYPOINT", "claude-desktop");
    let out = fixture.check(&mut start, Code(1).stdin(payload.to_string().as_bytes()));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "audit_start_failed");
    assert_eq!(member_rows(&fixture), 1);
    assert!(frozen_state(&fixture, SESSION_A).0.is_none());

    std::fs::remove_dir(&audit).unwrap();
    std::fs::write(&audit, kept).unwrap();
    support::make_private(&audit);
    session_start(&fixture, SESSION_B, Some(&path), "clear", "claude-desktop");
    assert_eq!(member_rows(&fixture), 2);
    assert!(frozen_state(&fixture, SESSION_A).0.is_some());
}

#[test]
fn typed_move_remove_and_update_keep_each_kind_of_saved_message() {
    const MEMBER: &str = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02";
    let fixture = Fixture::seeded();
    fixture.config("");
    for id in [SESSION_A, SESSION_D] {
        transcript(&fixture, id, &[row(id, "u", "user", QUOTE)]);
    }
    open(&fixture);
    join(&fixture, MEMBER, "g-1", &[], 0);
    support::set_switch(&fixture.root(), MEMBER, "on", "0");
    // A pass wrote this one on its own, so group consent does not own it.
    let kept = scribe_core::message::NewMessage {
        session: MEMBER.parse().unwrap(),
        message: "keptorchid".into(),
        role: scribe_core::Speaker::User,
        at: time::macros::datetime!(2090-11-20 1:00 UTC),
        source_order: None,
        text: "keptorchid typed by the user".into(),
    };
    scribe_core::Store::open(fixture.root())
        .write_messages(&[kept], &scribe_core::Redactor::default())
        .unwrap();
    let path = transcript_path(&fixture, MEMBER);
    let mut rows = vec![row(MEMBER, "u", "user", QUOTE), said(MEMBER, "keptorchid")];
    rows.push(said(MEMBER, "onlyorchid"));
    transcript(&fixture, MEMBER, &rows);
    stop(&fixture, MEMBER, &path, &[]);
    let (_, cursor, _) = frozen_state(&fixture, MEMBER);

    assert_eq!(search_group(&fixture, "keptorchid")["total"], 1);
    // An agent's line has no consent to give.
    let agent = format!("<peer>/scribe group move {MEMBER} planning</peer>");
    hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({"session_id":SESSION_D,"transcript_path":transcript_path(&fixture, SESSION_D),
            "cwd":fixture.home(),"prompt":agent}),
        &[],
    );
    assert_eq!(search_group(&fixture, "onlyorchid")["total"], 1);

    let moved = typed_line(
        &fixture,
        SESSION_D,
        &format!("/scribe group move {MEMBER} planning"),
    );
    assert!(moved.to_string().contains("moved"), "{moved}");
    assert_eq!(search_group(&fixture, "onlyorchid")["total"], 0);
    let planning = |word: &str| {
        let args = ["search", word, "--kind", "message", "--group", "planning"];
        invoke(&fixture, SESSION_D, &args, 0)["total"].clone()
    };
    assert_eq!(
        (planning("onlyorchid"), planning("keptorchid")),
        (json!(1), json!(1))
    );
    assert_eq!(frozen_state(&fixture, MEMBER).1, cursor);
    rows.push(said(MEMBER, "movedorchid"));
    transcript(&fixture, MEMBER, &rows);
    stop(&fixture, MEMBER, &path, &[]);
    assert_eq!(planning("movedorchid"), 1);

    let line = format!("/scribe session update {MEMBER} title Renamed");
    let updated = typed_line(&fixture, SESSION_D, &line);
    assert!(updated.to_string().contains("updated"), "{updated}");
    assert_eq!(planning("onlyorchid"), 1);

    let line = format!("/scribe group remove {MEMBER}");
    let removed = typed_line(&fixture, SESSION_D, &line);
    assert!(removed.to_string().contains("removed"), "{removed}");
    assert_eq!(stored_turns(&fixture, MEMBER), ["keptorchid"]);
    let everywhere = invoke(
        &fixture,
        SESSION_D,
        &["search", "keptorchid", "--kind", "message"],
        0,
    );
    assert_eq!(everywhere["total"], 1);
}

#[test]
fn a_typed_move_of_a_member_whose_capture_ended_saves_it_only_from_the_move_on() {
    for ending in ["continued", "closed"] {
        let fixture = seated_group();
        let mut rows = vec![
            row(SESSION_A, "u", "user", QUOTE),
            row(SESSION_A, "before", "user", "beforeorchid"),
        ];
        let path = transcript(&fixture, SESSION_A, &rows);
        stop(&fixture, SESSION_A, &path, &[]);
        // The member has a cursor, which reads on whatever a row's time is.
        assert!(frozen_state(&fixture, SESSION_A).1.is_some(), "{ending}");
        if ending == "continued" {
            cleared_transcript(&fixture, SESSION_B, SESSION_C, &[SESSION_A]);
            join(&fixture, SESSION_B, "g-1", &[], 0);
        } else {
            assert_eq!(close_as(&fixture, SESSION_A).status.code(), Some(0));
        }
        rows.push(row_at(SESSION_A, "while", "user", "whileorchid", OLD));
        transcript(&fixture, SESSION_A, &rows);
        stop(&fixture, SESSION_A, &path, &[]);
        typed_line(
            &fixture,
            SESSION_D,
            &format!("/scribe group move {SESSION_A} planning"),
        );
        stop(&fixture, SESSION_A, &path, &[]);
        rows.push(said(SESSION_A, "newlyorchid"));
        transcript(&fixture, SESSION_A, &rows);
        stop(&fixture, SESSION_A, &path, &[]);
        let stored = stored_turns(&fixture, SESSION_A);
        for (turn, kept) in [("before", true), ("while", false), ("newlyorchid", true)] {
            assert_eq!(stored.iter().any(|id| id == turn), kept, "{ending}: {turn}");
        }
        if ending == "continued" {
            // Its successor stays where it is and goes on.
            let group = show_group(&fixture, SESSION_B, "g-1");
            assert_eq!(place(&group, SESSION_B).2, json!([SESSION_B]));
            assert!(frozen_state(&fixture, SESSION_B).0.is_none());
        }
    }
}
