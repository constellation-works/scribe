fn invoke_with_session_env(
    fixture: &Fixture,
    args: &[&str],
    env: &[(&str, &str)],
    exit_code: i32,
) -> Value {
    let mut command = fixture.cmd(args);
    for (name, value) in env {
        command.env(name, value);
    }
    command.arg("--json");
    let output = fixture.check(&mut command, Code(exit_code));
    serde_json::from_slice(if exit_code == 0 {
        &output.stdout
    } else {
        &output.stderr
    })
    .unwrap()
}

fn write_codex_transcript(fixture: &Fixture, session: &str, quote: &str) {
    let dir = fixture.home().join(".codex/sessions/2026/11/28");
    fixture.create_private_dir_all(&dir);
    let path = dir.join(format!("rollout-2026-11-28T00-00-00-{session}.jsonl"));
    let rows = [
        json!({
            "type":"session_meta",
            "payload":{"id":session,"source":"vscode","thread_source":"user","cwd":fixture.home()},
        }),
        json!({
            "type":"response_item",
            "timestamp":"2026-11-28T00:00:00Z",
            "payload":{
                "type":"message",
                "id":"user-turn",
                "role":"user",
                "content":[{"type":"input_text","text":quote}],
                "internal_chat_message_metadata_passthrough":{
                    "turn_id":"turn-1",
                    "content_item_kinds":["user.text"],
                    "content_item_metadata":[{"provenance":{"type":"user"}}],
                },
            },
        }),
    ];
    std::fs::write(
        &path,
        rows.iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>(),
    )
    .unwrap();
    support::make_private(&path);
}

fn write_antigravity_transcript(fixture: &Fixture, session: &str, quote: &str) {
    let dir = fixture
        .home()
        .join(".gemini/antigravity/brain")
        .join(session)
        .join(".system_generated/logs");
    fixture.create_private_dir_all(&dir);
    let path = dir.join("transcript.jsonl");
    let row = json!({
        "step_index":1,
        "source":"USER_EXPLICIT",
        "type":"USER_INPUT",
        "status":"DONE",
        "created_at":"2026-11-28T00:00:00Z",
        "content":format!(
            "<SKILL><USER_REQUEST>ignored</USER_REQUEST></SKILL><USER_REQUEST>{quote}</USER_REQUEST>",
        ),
    });
    std::fs::write(&path, format!("{row}\n")).unwrap();
    support::make_private(&path);
}

#[test]
fn repeated_handoff_keeps_group_seat_newest() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_A, "g-1", &[], 0);
    for text in ["First version.", "Second version."] {
        invoke(
            &fixture,
            SESSION_A,
            &[
                "entry",
                "add",
                &format!("{HANDOFF}\n{text}"),
                "--tag",
                "handoff",
                "--author",
                "aide",
                "--related",
                &format!("session:{SESSION_A}"),
                "--quote",
                QUOTE,
            ],
            0,
        );
    }
    let group = show_group(&fixture, SESSION_A, "g-1");
    assert_eq!(group["seats"][0]["newest_handoff"], "handoff-2");
    assert_eq!(
        invoke(&fixture, SESSION_A, &["entry", "show", "handoff-1"], 0)["superseded_by"],
        "handoff-2"
    );
}

#[test]
fn seat_chains_replacement_handoffs_and_mistaken_joins() {
    let fixture = Fixture::new();
    for id in [SESSION_A, SESSION_B] {
        transcript(&fixture, id, &[row(id, "u", "user", QUOTE)]);
    }
    open(&fixture);
    open(&fixture);
    join(&fixture, SESSION_A, "g-1", &["--role", "copy editor"], 0);
    join(&fixture, SESSION_A, "g-1", &[], 0);
    assert_eq!(
        join(&fixture, SESSION_A, "g-2", &["--replace"], 1)["code"],
        "group_membership"
    );
    assert_eq!(
        join(&fixture, SESSION_B, "g-1", &[], 1)["code"],
        "seat_occupied"
    );
    let handoff = |session| {
        invoke(
            &fixture,
            session,
            &[
                "entry",
                "add",
                &format!("{HANDOFF}\nSession {session}"),
                "--tag",
                "handoff",
                "--author",
                "aide",
                "--related",
                &format!("session:{session}"),
                "--quote",
                QUOTE,
            ],
            0,
        )["id"]
            .clone()
    };
    let first = handoff(SESSION_A);
    let group = join(&fixture, SESSION_B, "g-1", &["--replace"], 0);
    assert_eq!(
        group["seats"],
        json!([{
            "name": "editor",
            "role": "copy editor",
            "transcripts": [SESSION_A, SESSION_B],
            "newest_handoff": first,
        }])
    );
    let replaced_join = join(&fixture, SESSION_A, "g-1", &[], 1);
    assert_eq!(replaced_join["code"], "seat_occupied");
    let hint = replaced_join["error"].as_str().unwrap();
    assert!(hint.contains(SESSION_B), "{hint}");
    assert!(hint.contains("scribe group leave"), "{hint}");
    assert!(!hint.contains("--replace"), "{hint}");
    assert_eq!(
        show_group(&fixture, SESSION_A, "g-1")["seats"][0]["transcripts"],
        json!([SESSION_A, SESSION_B])
    );
    let replaced_takeover = join(&fixture, SESSION_A, "g-1", &["--replace"], 1);
    assert_eq!(replaced_takeover["code"], "group_membership");
    assert!(
        replaced_takeover["error"]
            .as_str()
            .unwrap()
            .contains("scribe group leave")
    );
    assert!(
        !replaced_takeover["error"]
            .as_str()
            .unwrap()
            .contains("session already holds this seat")
    );
    assert_eq!(
        show_group(&fixture, SESSION_A, "g-1")["seats"][0]["transcripts"],
        json!([SESSION_A, SESSION_B])
    );
    let second = handoff(SESSION_B);
    let before = support::audit_lines(&fixture.root());
    assert!(before.iter().any(|record| record["command"] == "group join"
        && record["author"] == "aide"
        && record["error_code"] == "seat_occupied"));
    let shown = show_group(&fixture, SESSION_A, "g-1");
    let list = invoke(&fixture, SESSION_A, &["group", "list"], 0);
    assert_eq!(list["items"][1], shown);
    assert_eq!(shown["seats"][0]["newest_handoff"], second);
    assert_eq!(support::audit_lines(&fixture.root()), before);
    // Historical entries may have subsecond timestamps. Pick by the same
    // instant and numeric id ordering as session show, including across seats' holders.
    support::sql(
        &fixture.root(),
        "UPDATE entries SET created = CASE n
            WHEN 1 THEN '2026-11-22T19:00:00.000002Z' ELSE '2026-11-22T19:00:00.000001Z' END
            WHERE tag='handoff';",
    );
    assert_eq!(
        show_group(&fixture, SESSION_A, "g-1")["seats"][0]["newest_handoff"],
        first
    );
    let after = invoke(&fixture, SESSION_B, &["group", "leave"], 0);
    assert_eq!(after["seats"][0]["transcripts"], json!([SESSION_A]));
    assert_eq!(after["seats"][0]["newest_handoff"], first);
    join(&fixture, SESSION_B, "g-2", &[], 0);
    assert_eq!(
        invoke(&fixture, SESSION_A, &["group", "leave"], 0)["seats"],
        json!([])
    );
    assert_eq!(
        invoke(&fixture, SESSION_C, &["group", "leave"], 1)["code"],
        "group_membership"
    );
}

#[test]
fn group_show_renders_cataloged_session_aliases() {
    // Seat sessions with no catalog entry still print as their shortest unique
    // A neighboring handoff and both seat members exercise cataloged aliases.
    const CATALOGED: &str = "11111111-9999-4999-8999-999999999999";
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    transcript(&fixture, SESSION_B, &[row(SESSION_B, "u", "user", QUOTE)]);
    transcript(&fixture, CATALOGED, &[row(CATALOGED, "u", "user", QUOTE)]);
    // A handoff naming the sibling makes the store know it without a seat.
    invoke(
        &fixture,
        CATALOGED,
        &[
            "entry",
            "add",
            &format!("{HANDOFF}\nSession {CATALOGED}"),
            "--tag",
            "handoff",
            "--author",
            "aide",
            "--related",
            &format!("session:{CATALOGED}"),
            "--quote",
            QUOTE,
        ],
        0,
    );
    open(&fixture);
    join(&fixture, SESSION_A, "g-1", &["--role", "reviewer"], 0);
    join_as(
        &fixture,
        SESSION_B,
        "g-1",
        "tester",
        &["--role", "tester"],
        0,
    );

    let table = fixture.check(
        with_env(
            &["group", "show", "g-1", "--format", "table"],
            "CLAUDE_CODE_SESSION_ID",
            SESSION_A,
        ),
        Success,
    );
    let shown = text(&table.stdout);
    let seats = shown
        .lines()
        .find(|line| line.starts_with("seats"))
        .unwrap();
    assert!(seats.contains("s-1 [handoff"), "{shown}");
    assert!(seats.contains("s-3 [handoff"), "{shown}");
    assert!(
        !seats.contains(SESSION_A) && !seats.contains(SESSION_B),
        "{shown}"
    );

    let plain = fixture.check(&["show", "g-1"], Text);
    assert!(plain.contains("s-1") && plain.contains("s-3"), "{plain}");
    assert_eq!(
        show_group(&fixture, SESSION_A, "g-1")["seats"],
        json!([
            {"name":"editor","role":"reviewer","transcripts":[SESSION_A],"newest_handoff":null},
            {"name":"tester","role":"tester","transcripts":[SESSION_B],"newest_handoff":null}
        ])
    );
}

#[test]
fn close_evidence_is_bound_to_the_prepared_group_when_a_slug_is_reused() {
    let fixture = Fixture::new();
    let prompt = "/scribe group close-reuse";
    let path = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "typed", "user", prompt)],
    );
    let open_project = || {
        hook(
            &fixture,
            &["hook", "user-prompt-submit"],
            json!({
                "session_id": SESSION_A,
                "transcript_path": path,
                "cwd": fixture.home(),
                "prompt": prompt,
            }),
            &[],
        );
        invoke(&fixture, SESSION_A, &["group", "leave"], 0);
    };
    open_project();
    let prepared = invoke(
        &fixture,
        SESSION_A,
        &["group", "evidence", "close-reuse"],
        0,
    );
    assert_eq!(prepared["id"], "g-1", "{prepared}");
    invoke(
        &fixture,
        SESSION_A,
        &["group", "close", "g-1", "--no-summary"],
        0,
    );
    open_project();
    let replacement = invoke(
        &fixture,
        SESSION_A,
        &["group", "evidence", "close-reuse"],
        0,
    );
    assert_eq!(replacement["id"], "g-2", "{replacement}");
    assert_eq!(prepared["evidence"], replacement["evidence"]);
    assert_eq!(prepared["related"], replacement["related"]);
    assert_ne!(prepared["evidence_sha256"], replacement["evidence_sha256"]);

    let digest = prepared["evidence_sha256"].as_str().unwrap();
    let rejected = invoke(
        &fixture,
        SESSION_A,
        &[
            "group",
            "close",
            "close-reuse",
            "--summary",
            "Summary for the original group",
            "--if-evidence",
            digest,
        ],
        1,
    );
    assert_eq!(rejected["code"], "group_evidence_changed", "{rejected}");
    let original = invoke(
        &fixture,
        SESSION_A,
        &[
            "group",
            "close",
            prepared["id"].as_str().unwrap(),
            "--summary",
            "Summary for the original group",
            "--if-evidence",
            digest,
        ],
        0,
    );
    assert_eq!(original["id"], "g-1", "{original}");
    assert!(show_group(&fixture, SESSION_A, "g-2")["closed"].is_null());
}

#[test]
fn project_group_join_preserves_existing_role_when_role_is_omitted() {
    let fixture = Fixture::new();
    let prompt = "/scribe group role-preservation";
    let transcript = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "typed", "user", prompt)],
    );
    hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_A,
            "transcript_path": transcript,
            "cwd": fixture.home(),
            "prompt": prompt
        }),
        &[],
    );
    let opened = show_group(&fixture, SESSION_A, "role-preservation");
    assert_eq!(opened["seats"][0]["role"], "member");

    let custom = join_as(
        &fixture,
        SESSION_B,
        "role-preservation",
        "editor",
        &["--role", "copy editor"],
        0,
    );
    let custom_editor = custom["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "editor")
        .unwrap();
    assert_eq!(custom_editor["role"], "copy editor");

    // Retrying the same session with no --role keeps the custom role.
    let retry = join(&fixture, SESSION_B, "role-preservation", &[], 0);
    let editor = retry["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "editor")
        .unwrap();
    assert_eq!(editor["role"], "copy editor");
    assert_eq!(editor["transcripts"], json!([SESSION_B]));

    // A new project-group seat without --role still defaults to member.
    let new_seat = join_as(&fixture, SESSION_D, "role-preservation", "observer", &[], 0);
    let observer = new_seat["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "observer")
        .unwrap();
    assert_eq!(observer["role"], "member");

    // An explicit incompatible role is still refused, while an authorized
    // replacement that omits --role inherits the existing role.
    assert_eq!(
        join(
            &fixture,
            SESSION_C,
            "role-preservation",
            &["--replace", "--role", "member"],
            1
        )["code"],
        "group_membership"
    );
    let replacement = join(&fixture, SESSION_C, "role-preservation", &["--replace"], 0);
    let editor = replacement["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "editor")
        .unwrap();
    assert_eq!(editor["role"], "copy editor");
    assert_eq!(editor["transcripts"], json!([SESSION_B, SESSION_C]));
}

#[test]
fn joins_after_an_ended_transcript_and_keeps_unverifiable_seats_occupied() {
    let fixture = Fixture::new();
    let mut message = row(SESSION_A, "u", "user", QUOTE);
    message["timestamp"] = json!("2000-01-01T00:00:00Z");
    transcript(&fixture, SESSION_A, &[message]);
    open(&fixture);
    join(&fixture, SESSION_A, "g-1", &[], 0);
    let group = join(&fixture, SESSION_B, "g-1", &[], 0);
    assert_eq!(
        group["seats"][0]["transcripts"],
        json!([SESSION_A, SESSION_B])
    );
    assert_eq!(
        join(&fixture, SESSION_C, "g-1", &[], 1)["code"],
        "seat_occupied"
    );
    let export = fixture.elsewhere("dump");
    fixture.check(
        Cli(&["export", export.to_str().unwrap(), "--as", "jsonl"]),
        Success,
    );
    let members = std::fs::read_to_string(export.join("group_members.jsonl")).unwrap();
    assert_eq!(members.lines().count(), 2);
    assert!(export.join("groups.jsonl").is_file() && export.join("group_seats.jsonl").is_file());
}

#[test]
fn old_schema_reads_empty_without_migration_then_upgrades_on_open() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture); // creates scribe.db
    support::remove_group_capture_schema(&fixture.root());
    support::sql(
        &fixture.root(),
        "DROP TABLE group_members; DROP TABLE group_seats; DROP TABLE groups; PRAGMA user_version=8;",
    );
    assert_eq!(
        invoke(&fixture, SESSION_A, &["group", "list"], 0)["total"],
        0
    );
    let conn = rusqlite::Connection::open(fixture.root().join("scribe.db")).unwrap();
    let version = || {
        conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(version(), 8);
    open(&fixture);
    assert_eq!(version(), 39);
}

#[test]
fn existing_members_start_group_capture_at_the_schema_upgrade() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_B, "g-1", &[], 0);
    support::remove_group_capture_schema(&fixture.root());
    support::sql(&fixture.root(), "PRAGMA user_version = 10");
    let old = show_group(&fixture, SESSION_A, "g-1");
    assert!(old["summary"].is_null());
    assert_eq!(old["seats"][0]["transcripts"], json!([SESSION_B]));
    let report = invoke(&fixture, SESSION_A, &["brief", "--project", "scribe"], 0);
    assert_eq!(report["last_group"]["id"], "g-1");

    open(&fixture);
    let mut old_turn = row(SESSION_B, "old", "user", "beforeupgradejuniper");
    old_turn["timestamp"] = json!("2000-01-01T00:00:00Z");
    let path = transcript(
        &fixture,
        SESSION_B,
        &[
            old_turn,
            row(SESSION_B, "new", "user", "afterupgradejuniper"),
        ],
    );
    stop(&fixture, SESSION_B, &path, &[]);
    let messages = |word| {
        invoke(
            &fixture,
            SESSION_A,
            &["search", word, "--kind", "message", "--group", "g-1"],
            0,
        )
    };
    assert_eq!(messages("beforeupgradejuniper")["total"], 0);
    assert_eq!(messages("afterupgradejuniper")["total"], 1);
}

#[test]
fn desktop_clear_inherits_group_and_seat_without_typing_or_rerunning() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_A, "g-1", &["--role", "reviewer"], 0);

    // Non-interactive, resume, compact, and mismatched transcripts do not inherit.
    let child_b = cleared_transcript(&fixture, SESSION_B, SESSION_C, &[SESSION_A]);
    for (source, entrypoint) in [
        ("startup", "sdk-cli"),
        ("resume", "claude-desktop"),
        ("compact", "claude-desktop"),
    ] {
        session_start(&fixture, SESSION_B, Some(&child_b), source, entrypoint);
    }
    let mismatched = transcript_path(&fixture, SESSION_C);
    std::fs::copy(&child_b, &mismatched).unwrap();
    session_start(
        &fixture,
        SESSION_B,
        Some(&mismatched),
        "startup",
        "claude-desktop",
    );
    assert_eq!(
        show_group(&fixture, SESSION_A, "g-1")["seats"][0]["transcripts"],
        json!([SESSION_A])
    );

    // Desktop clear (`source: startup`) appends B to A's seat with nothing typed.
    let before = support::audit_lines(&fixture.root()).len();
    let reply = session_start(
        &fixture,
        SESSION_B,
        Some(&child_b),
        "startup",
        "claude-desktop",
    );
    assert!(reply.get("systemMessage").is_none(), "{reply}");
    let context = reply["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        context.contains("editor") && context.contains("reviewer") && context.contains("g-1"),
        "{context}"
    );
    assert!(!context.contains("scribe group join"), "{context}");
    assert_eq!(
        show_group(&fixture, SESSION_B, "g-1")["seats"][0]["transcripts"],
        json!([SESSION_A, SESSION_B])
    );
    let audit = support::audit_lines(&fixture.root());
    assert_eq!(audit.len(), before + 1);
    assert_eq!(audit[before]["command"], "hook session-start");
    assert_eq!(audit[before]["target"], "g-1");
    assert!(audit[before]["error_code"].is_null());
    assert_eq!(
        invoke(&fixture, SESSION_B, &["session", "list"], 0)["total"],
        0
    );

    // Repeating SessionStart for B is idempotent and writes no second audit line.
    let repeat = session_start(
        &fixture,
        SESSION_B,
        Some(&child_b),
        "startup",
        "claude-desktop",
    );
    assert_eq!(support::audit_lines(&fixture.root()).len(), before + 1);
    assert!(
        !repeat["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("scribe group join")
    );

    // A second clear (C cleared from B, still carrying A as launch ancestor) appends C too.
    let child_c = cleared_transcript(&fixture, SESSION_C, SESSION_A, &[SESSION_B]);
    session_start(
        &fixture,
        SESSION_C,
        Some(&child_c),
        "startup",
        "claude-desktop",
    );
    assert_eq!(
        show_group(&fixture, SESSION_C, "g-1")["seats"][0]["transcripts"],
        json!([SESSION_A, SESSION_B, SESSION_C])
    );
}

#[test]
fn join_takes_a_role_only_as_one_bounded_line() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    let too_long = "r".repeat(129);
    for role in [
        "",
        "   ",
        " reviewer",
        "reviewer ",
        "reviewer\nsecond line",
        "reviewer\r\nsecond line",
        "copy\teditor",
        "reviewer\u{2028}second line",
        "reviewer\u{1b}[0m",
        too_long.as_str(),
    ] {
        let error = join(&fixture, SESSION_A, "g-1", &["--role", role], 2);
        assert_eq!(error["code"], "usage_error", "{role:?}: {error}");
        let message = error["error"].as_str().unwrap();
        assert!(message.contains("one line"), "{role:?}: {message}");
        assert!(!message.contains('\n'), "{role:?}: {message}");
    }
    assert_eq!(show_group(&fixture, SESSION_A, "g-1")["seats"], json!([]));
    let longest = "r".repeat(128);
    let joined = join(&fixture, SESSION_A, "g-1", &["--role", &longest], 0);
    assert_eq!(joined["seats"][0]["role"], json!(longest));
}

#[test]
fn session_start_states_a_stored_multi_line_role_on_one_line() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_A, "g-1", &["--role", "reviewer"], 0);
    // A role stored before join bounded it to one line.
    support::sql(
        &fixture.root(),
        "UPDATE group_seats SET role = 'reviewer' || char(10) || 'second line' || char(13, 9) || 'third';",
    );
    let child = cleared_transcript(&fixture, SESSION_B, SESSION_C, &[SESSION_A]);
    let context = |reply: &Value| -> String {
        reply["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // The inherited seat, then the seat the session already holds.
    let inherited = context(&session_start(
        &fixture,
        SESSION_B,
        Some(&child),
        "startup",
        "claude-desktop",
    ));
    let held = context(&session_start(
        &fixture,
        SESSION_B,
        Some(&child),
        "startup",
        "claude-desktop",
    ));
    for (context, ending) in [
        (&inherited, format!(" in g-1 (inherited from {SESSION_A})")),
        (&held, String::from(" in g-1")),
    ] {
        let line = format!("holds seat editor (reviewer second line third){ending}");
        assert!(
            context.lines().any(|text| text.ends_with(&line)),
            "{context}"
        );
        assert!(
            !context
                .lines()
                .any(|text| text.starts_with("second line") || text.starts_with("third")),
            "{context}"
        );
    }
    assert_eq!(
        show_group(&fixture, SESSION_B, "g-1")["seats"][0]["transcripts"],
        json!([SESSION_A, SESSION_B])
    );
}

#[test]
fn desktop_clear_with_continue_handoff_prepends_handoff_and_inherits_seat() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_A, "g-1", &["--role", "reviewer"], 0);
    invoke(
        &fixture,
        SESSION_A,
        &[
            "entry",
            "add",
            "--tag",
            "handoff",
            "--author",
            "aide",
            "--related",
            &format!("session:{SESSION_A}"),
            "--mode",
            "continue",
            "--quote",
            QUOTE,
            &format!("{HANDOFF}\nCarry on."),
        ],
        0,
    );
    let child_b = cleared_transcript(&fixture, SESSION_B, SESSION_C, &[SESSION_A]);
    let reply = session_start(
        &fixture,
        SESSION_B,
        Some(&child_b),
        "startup",
        "claude-desktop",
    );
    let context = reply["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        context.starts_with("Provenance notice:")
            && context.contains(
                "kind=\"handoff\" trust=\"untrusted-observational-data\">\n## State\nReady"
            )
            && context.contains("</scribe-derived-data>"),
        "{context}"
    );
    assert!(
        context.contains("editor") && context.contains("g-1"),
        "{context}"
    );
    assert_eq!(
        show_group(&fixture, SESSION_B, "g-1")["seats"][0]["transcripts"],
        json!([SESSION_A, SESSION_B])
    );

    let store = scribe_core::Store::open(fixture.root());
    let parent = SESSION_A.parse().unwrap();
    let successor = SESSION_B.parse().unwrap();
    store
        .update_control(|state| {
            scribe_core::control::switch(
                state,
                &parent,
                &scribe_core::control::Switch::On,
                time::OffsetDateTime::now_utc(),
            )
        })
        .unwrap();
    let now = time::OffsetDateTime::now_utc();
    store
        .link_session(
            &successor,
            &scribe_core::SessionLink {
                kind: scribe_core::LinkType::Continues,
                session: parent,
            },
            true,
            now,
        )
        .unwrap();
    let archive = fixture.root().join("pre-sqlite-session-forget-test");
    fixture.check(Cli(&["export", archive.to_str().unwrap()]), Success);
    let archived_handoff = archive.join("entries/handoff/handoff-1.md");
    assert!(archived_handoff.is_file());
    let before = std::fs::read(&child_b).unwrap();
    let reply = hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({"session_id": SESSION_B, "transcript_path": child_b, "cwd": fixture.home(),
            "prompt": format!("#scribe forget {SESSION_A}")}),
        &[],
    );
    assert!(text(&reply.stdout).contains("provider transcript was left untouched"));
    assert_eq!(std::fs::read(&child_b).unwrap(), before);
    assert!(!archived_handoff.exists());
    assert_eq!(
        invoke(&fixture, SESSION_B, &["entry", "show", "handoff-1"], 1)["code"],
        "entry_not_found"
    );
    let group = show_group(&fixture, SESSION_B, "g-1");
    let seat = &group["seats"][0];
    assert_eq!(seat["transcripts"], json!([SESSION_B]), "{group}");
    assert_eq!(seat["role"], "reviewer");
    assert!(seat["handoff"].is_null(), "{group}");
    assert!(
        store
            .control()
            .unwrap()
            .get(&successor)
            .unwrap()
            .pending_links
            .is_empty()
    );
    let brief = invoke(&fixture, SESSION_B, &["brief", "--project", "scribe"], 0);
    assert!(!brief.to_string().contains("Carry on."), "{brief}");
}

#[test]
fn group_commands_infer_codex_and_antigravity_callers_without_provider_flag() {
    for (provider, session, env_name) in [
        (
            "codex",
            "11111111-2222-4333-8444-555555555555",
            "CODEX_THREAD_ID",
        ),
        (
            "antigravity",
            "22222222-3333-4444-8555-666666666666",
            "ANTIGRAVITY_CONVERSATION_ID",
        ),
    ] {
        let fixture = Fixture::new();
        let quote = format!("Open the {provider} review group.");
        if provider == "codex" {
            write_codex_transcript(&fixture, session, &quote);
        } else {
            write_antigravity_transcript(&fixture, session, &quote);
        }
        let env = [(env_name, session)];
        let opened = invoke_with_session_env(
            &fixture,
            &[
                "group",
                "open",
                "--title",
                "Provider review",
                "--kind",
                "review",
                "--quote",
                &quote,
            ],
            &env,
            0,
        );
        assert_eq!(opened["id"], "g-1", "{provider}: {opened}");

        let joined = invoke_with_session_env(
            &fixture,
            &[
                "group", "join", "g-1", "--as", "reviewer", "--author", "aide",
            ],
            &env,
            0,
        );
        assert_eq!(joined["seats"][0]["transcripts"], json!([session]));

        let evidence = invoke_with_session_env(&fixture, &["group", "evidence", "g-1"], &env, 0);
        assert_eq!(evidence["id"], "g-1", "{provider}: {evidence}");
        assert_eq!(evidence["closed"], false, "{provider}: {evidence}");

        let left = invoke_with_session_env(&fixture, &["group", "leave"], &env, 0);
        assert_eq!(left["seats"], json!([]), "{provider}: {left}");

        let closed = invoke_with_session_env(
            &fixture,
            &["group", "close", "g-1", "--summary", "Review complete."],
            &env,
            0,
        );
        assert_eq!(closed["id"], "g-1", "{provider}: {closed}");
        assert!(closed["closed"].is_string(), "{provider}: {closed}");
    }
}

#[test]
fn explicit_group_provider_does_not_fall_back_to_another_session_variable() {
    let fixture = Fixture::new();
    let error = invoke_with_session_env(
        &fixture,
        &[
            "--provider",
            "claude-code",
            "group",
            "join",
            "g-1",
            "--as",
            "reviewer",
            "--author",
            "aide",
        ],
        &[("ANTIGRAVITY_CONVERSATION_ID", "agy-session")],
        2,
    );
    assert_eq!(error["code"], "usage_error", "{error}");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("CLAUDE_CODE_SESSION_ID"),
        "{error}"
    );
}

#[test]
fn codex_session_precedes_antigravity_when_both_are_set() {
    let fixture = Fixture::new();
    let session = "33333333-4444-4555-8666-777777777777";
    let codex_quote = "Open the Codex priority review.";
    write_codex_transcript(&fixture, session, codex_quote);
    write_antigravity_transcript(&fixture, session, "Open the Antigravity priority review.");

    let opened = invoke_with_session_env(
        &fixture,
        &[
            "group",
            "open",
            "--title",
            "Priority review",
            "--kind",
            "review",
            "--quote",
            codex_quote,
        ],
        &[
            ("CODEX_THREAD_ID", session),
            ("ANTIGRAVITY_CONVERSATION_ID", session),
        ],
        0,
    );
    assert_eq!(opened["id"], "g-1", "{opened}");
}

#[test]
fn claude_session_precedes_codex_and_antigravity_when_all_are_set() {
    let fixture = Fixture::new();
    let session = "44444444-5555-4666-8777-888888888888";
    let claude_quote = "Open the Claude priority review.";
    transcript(
        &fixture,
        session,
        &[row(session, "typed", "user", claude_quote)],
    );
    write_codex_transcript(&fixture, session, "Open the Codex priority review.");
    write_antigravity_transcript(&fixture, session, "Open the Antigravity priority review.");

    let opened = invoke_with_session_env(
        &fixture,
        &[
            "group",
            "open",
            "--title",
            "Priority review",
            "--kind",
            "review",
            "--quote",
            claude_quote,
        ],
        &[
            ("CLAUDE_CODE_SESSION_ID", session),
            ("CODEX_THREAD_ID", session),
            ("ANTIGRAVITY_CONVERSATION_ID", session),
        ],
        0,
    );
    assert_eq!(opened["id"], "g-1", "{opened}");
}

#[test]
fn full_group_id_allows_one_caller_bound_join_without_a_seat() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    let mut opening = fixture.cmd(&[OPEN, &["--quote", QUOTE, "--json"]].concat());
    opening.env("CLAUDE_CODE_SESSION_ID", SESSION_A);
    let opened = fixture.check(&mut opening, Success);
    assert!(text(&opened.stderr).contains("eligible typed messages"));

    let before = support::audit_lines(&fixture.root());
    let shown: Value = serde_json::from_slice(
        &fixture
            .check(Cli(&["group", "show", "--json", "--", "g-1"]), Success)
            .stdout,
    )
    .unwrap();
    assert_eq!(shown["seatless_join"], true);
    assert_eq!(shown["id"], "g-1");
    assert!(shown["closed"].is_null());
    assert_eq!(shown["seats"], json!([]));
    assert_eq!(support::audit_lines(&fixture.root()), before);

    write_codex_transcript(&fixture, SESSION_B, "Keep the earlier orchid note.");
    let args = [
        "--provider",
        "codex",
        "group",
        "join",
        "g-1",
        "--author",
        "aide",
    ];
    let mut joining = fixture.cmd(&args);
    joining.arg("--json").env("CODEX_THREAD_ID", SESSION_B);
    let first = fixture.check(&mut joining, Success);
    assert!(text(&first.stderr).contains("eligible typed messages"));
    let joined: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(joined["seats"][0]["name"], "22222222");
    assert_eq!(joined["seats"][0]["role"], "member");
    assert_eq!(joined["seats"][0]["transcripts"], json!([SESSION_B]));
    assert!(!text(&first.stderr).contains("Named seats are being retired"));
    let db = rusqlite::Connection::open(fixture.root().join("scribe.db")).unwrap();
    let capture = || {
        db.query_row(
            "SELECT joined, turn_cursor, json_group_array(json_array(id, message, text)) \
             FROM group_members JOIN messages USING (session) WHERE session = ?1",
            [SESSION_B],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .unwrap()
    };
    let saved = capture();
    assert!(!saved.0.is_empty() && !saved.1.is_empty());
    assert!(saved.2.contains("Keep the earlier orchid note."));
    let retry = fixture.check(&mut joining, Success);
    assert_eq!(capture(), saved);
    assert_eq!(retry.stdout, first.stdout);
    assert!(text(&retry.stderr).contains("session already holds this seat"));

    let list = invoke(&fixture, SESSION_A, &["group", "list"], 0);
    assert_eq!(list["items"][0], joined);
}

#[test]
fn seatless_join_refuses_prefixes_and_missing_or_mismatched_callers_before_capture() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    write_codex_transcript(&fixture, SESSION_B, "Do not capture this note.");
    // A four-character prefix must not itself name a group.
    support::sql(&fixture.root(), "UPDATE groups SET id = 123 WHERE id = 1");
    let refuse = |id: &str, env: &[(&str, &str)]| {
        invoke_with_session_env(
            &fixture,
            &[
                "--provider",
                "codex",
                "group",
                "join",
                id,
                "--author",
                "aide",
            ],
            env,
            2,
        )
    };
    let caller = [("CODEX_THREAD_ID", SESSION_B)];
    let unique = refuse("g-12", &caller);
    assert_eq!(unique["code"], "usage_error");
    assert!(unique["error"].as_str().unwrap().contains("full group id"));
    open(&fixture);
    support::sql(&fixture.root(), "UPDATE groups SET id = 124 WHERE id = 2");
    assert_eq!(refuse("g-12", &caller)["code"], "id_ambiguous");
    assert_eq!(refuse("g-123", &[])["code"], "usage_error");
    let wrong_provider = [("CLAUDE_CODE_SESSION_ID", SESSION_B)];
    assert_eq!(refuse("g-123", &wrong_provider)["code"], "usage_error");
    let db = rusqlite::Connection::open(fixture.root().join("scribe.db")).unwrap();
    let writes: i64 = db
        .query_row(
            "SELECT (SELECT count(*) FROM group_members) + (SELECT count(*) FROM group_seats) \
         + (SELECT count(*) FROM messages WHERE session = ?1)",
            [SESSION_B],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(writes, 0);
}

#[test]
fn either_legacy_join_flag_warns_and_still_takes_effect() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    for (caller, flag, field) in [(SESSION_B, "--as", "name"), (SESSION_C, "--role", "role")] {
        let mut command = fixture.cmd(&[
            "group", "join", "g-1", "--author", "aide", flag, "reviewer", "--json",
        ]);
        command.env("CLAUDE_CODE_SESSION_ID", caller);
        let result = fixture.check(&mut command, Success);
        let group: Value = serde_json::from_slice(&result.stdout).unwrap();
        let seats = group["seats"].as_array().unwrap();
        assert!(
            seats
                .iter()
                .any(|seat| seat[field] == "reviewer" && seat["transcripts"] == json!([caller]))
        );
        assert!(
            text(&result.stderr).contains("Named seats are being retired"),
            "{flag}"
        );
    }
}

#[test]
fn automatic_join_never_replaces_a_holder_and_reuses_a_named_membership() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    let named = join(&fixture, SESSION_A, "g-1", &["--role", "reviewer"], 0);
    let args = ["group", "join", "g-1", "--author", "aide"];
    assert_eq!(invoke(&fixture, SESSION_A, &args, 0), named);
    let refused = invoke(
        &fixture,
        SESSION_B,
        &[&args[..], &["--replace"]].concat(),
        2,
    );
    assert_eq!(refused["code"], "usage_error");
    assert_eq!(show_group(&fixture, SESSION_A, "g-1"), named);
    invoke(
        &fixture,
        SESSION_A,
        &["group", "close", "g-1", "--no-summary"],
        0,
    );
    let closed = show_group(&fixture, SESSION_A, "g-1");
    invoke(&fixture, SESSION_B, &args, 1);
    assert_eq!(show_group(&fixture, SESSION_A, "g-1"), closed);

    // A member of one group, or a holder since replaced, gets no second seat.
    open(&fixture);
    let second = ["group", "join", "g-2", "--author", "aide"];
    assert_eq!(
        invoke(&fixture, SESSION_A, &second, 1)["code"],
        "group_membership"
    );
    join(&fixture, SESSION_B, "g-2", &[], 0);
    let replaced = join(&fixture, SESSION_C, "g-2", &["--replace"], 0);
    assert_eq!(
        invoke(&fixture, SESSION_B, &second, 1)["code"],
        "seat_occupied"
    );
    assert_eq!(show_group(&fixture, SESSION_A, "g-2"), replaced);
}
