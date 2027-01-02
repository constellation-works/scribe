#[test]
fn prompt_hooks_audit_newly_persisted_member_turns_once_per_turn_for_each_provider() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_B, "g-1", &[], 0);

    // Claude Code: UserPromptSubmit persists a plain typed turn already in the
    // transcript, prints nothing, writes one content-free audit line, and
    // neither replay nor Stop writes a second line.
    let claude_path = transcript(
        &fixture,
        SESSION_B,
        &[row(SESSION_B, "c-1", "user", "Keep claudepromptorchid.")],
    );
    let before_claude = support::audit_lines(&fixture.root());
    let prompt_out = hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_B,
            "transcript_path": claude_path,
            "cwd": fixture.home(),
            "prompt": "Keep claudepromptorchid."
        }),
        &[],
    );
    assert!(prompt_out.stdout.is_empty(), "{}", text(&prompt_out.stdout));
    let after_claude = support::audit_lines(&fixture.root());
    assert_eq!(
        after_claude.len(),
        before_claude.len() + 1,
        "{after_claude:?}"
    );
    let line = after_claude.last().unwrap();
    assert_eq!(line["command"], "hook user-prompt-submit");
    assert_eq!(line["status"], "success");
    assert_eq!(line["target"], format!("messages:{SESSION_B}"));
    assert!(line["error_code"].is_null());
    assert!(!support::audit_text(&fixture.root()).contains("claudepromptorchid"));

    // Replay UserPromptSubmit and then Stop on the unchanged transcript.
    hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_B,
            "transcript_path": claude_path,
            "cwd": fixture.home(),
            "prompt": "Keep claudepromptorchid."
        }),
        &[],
    );
    stop(&fixture, SESSION_B, &claude_path, &[]);
    assert_eq!(support::audit_lines(&fixture.root()), after_claude);
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &[
                "search",
                "claudepromptorchid",
                "--kind",
                "message",
                "--group",
                "g-1"
            ],
            0
        )["total"],
        1
    );

    // Codex: join another member session C and verify both UserPromptSubmit
    // (before vs after rollout persistence) and Stop replay idempotency.
    let join_c = fixture.check(
        with_env(
            &[
                "--provider",
                "codex",
                "group",
                "join",
                "g-1",
                "--as",
                "reviewer",
                "--author",
                "aide",
            ],
            "CODEX_THREAD_ID",
            SESSION_C,
        ),
        Capture,
    );
    assert!(join_c.status.success(), "{}", text(&join_c.stderr));

    let dir = fixture.home().join(".codex/sessions/2090/11/20");
    fixture.create_private_dir_all(&dir);
    let codex_path = dir.join(format!("rollout-2090-11-20T01-00-00-{SESSION_C}.jsonl"));
    let meta = json!({
        "type":"session_meta",
        "payload":{"id":SESSION_C,"source":"vscode","thread_source":"user","cwd":fixture.home()},
    });
    let write_rollout = |rows: &[Value]| {
        std::fs::write(
            &codex_path,
            rows.iter()
                .map(|row| format!("{row}\n"))
                .collect::<String>(),
        )
        .unwrap();
        support::make_private(&codex_path);
    };
    write_rollout(std::slice::from_ref(&meta));

    // Before the rollout holds the plain turn: UserPromptSubmit writes nothing.
    let before_codex = support::audit_lines(&fixture.root());
    let early = hook(
        &fixture,
        &["--provider", "codex", "hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_C,
            "transcript_path": codex_path,
            "hook_event_name": "UserPromptSubmit",
            "turn_id": "turn-1",
            "prompt": "Keep codexdeferredorchid."
        }),
        &[],
    );
    assert!(early.stdout.is_empty(), "{}", text(&early.stdout));
    assert_eq!(support::audit_lines(&fixture.root()), before_codex);

    // Once Stop sees the persisted turn in the rollout, Stop audits it once.
    let turn_1 = json!({"timestamp":"2090-11-20T01:00:00Z","type":"response_item","payload":{
        "type":"message","role":"user","id":"codex-m1",
        "content":[{"type":"input_text","text":"Keep codexdeferredorchid."}],
        "internal_chat_message_metadata_passthrough":{
            "turn_id":"turn-1","content_item_kinds":["user.text"],
            "content_item_metadata":[{"provenance":{"type":"user"}}]
        }
    }});
    write_rollout(&[meta.clone(), turn_1.clone()]);
    hook(
        &fixture,
        &["--provider", "codex", "hook", "stop"],
        json!({
            "session_id": SESSION_C,
            "transcript_path": codex_path,
            "hook_event_name": "Stop",
            "turn_id": "turn-1"
        }),
        &[],
    );
    let after_codex_stop = support::audit_lines(&fixture.root());
    assert_eq!(
        after_codex_stop.len(),
        before_codex.len() + 1,
        "{after_codex_stop:?}"
    );
    let line = after_codex_stop.last().unwrap();
    assert_eq!(line["command"], "hook stop");
    assert_eq!(line["status"], "success");
    assert_eq!(line["target"], format!("messages:{SESSION_C}"));
    assert!(line["error_code"].is_null());
    assert!(!support::audit_text(&fixture.root()).contains("codexdeferredorchid"));

    // Next turn already present in rollout when UserPromptSubmit runs:
    // UserPromptSubmit persists and audits it; replay and Stop add no second line.
    let turn_2 = json!({"timestamp":"2090-11-20T01:05:00Z","type":"response_item","payload":{
        "type":"message","role":"user","id":"codex-m2",
        "content":[{"type":"input_text","text":"Keep codexpromptorchid."}],
        "internal_chat_message_metadata_passthrough":{
            "turn_id":"turn-2","content_item_kinds":["user.text"],
            "content_item_metadata":[{"provenance":{"type":"user"}}]
        }
    }});
    write_rollout(&[meta, turn_1, turn_2]);
    let submit_2 = hook(
        &fixture,
        &["--provider", "codex", "hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_C,
            "transcript_path": codex_path,
            "hook_event_name": "UserPromptSubmit",
            "turn_id": "turn-2",
            "prompt": "Keep codexpromptorchid."
        }),
        &[],
    );
    assert!(submit_2.stdout.is_empty(), "{}", text(&submit_2.stdout));
    let after_codex_prompt = support::audit_lines(&fixture.root());
    assert_eq!(
        after_codex_prompt.len(),
        after_codex_stop.len() + 1,
        "{after_codex_prompt:?}"
    );
    let line = after_codex_prompt.last().unwrap();
    assert_eq!(line["command"], "hook user-prompt-submit");
    assert_eq!(line["status"], "success");
    assert_eq!(line["target"], format!("messages:{SESSION_C}"));
    assert!(line["error_code"].is_null());
    assert!(!support::audit_text(&fixture.root()).contains("codexpromptorchid"));

    // Replaying UserPromptSubmit and running Stop on unchanged rollout add no line.
    hook(
        &fixture,
        &["--provider", "codex", "hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_C,
            "transcript_path": codex_path,
            "hook_event_name": "UserPromptSubmit",
            "turn_id": "turn-2",
            "prompt": "Keep codexpromptorchid."
        }),
        &[],
    );
    hook(
        &fixture,
        &["--provider", "codex", "hook", "stop"],
        json!({
            "session_id": SESSION_C,
            "transcript_path": codex_path,
            "hook_event_name": "Stop",
            "turn_id": "turn-2"
        }),
        &[],
    );
    assert_eq!(support::audit_lines(&fixture.root()), after_codex_prompt);
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &[
                "search",
                "codexpromptorchid",
                "--kind",
                "message",
                "--group",
                "g-1"
            ],
            0
        )["total"],
        1
    );
}

#[test]
fn claude_member_capture_preserves_provenance_and_record_boundaries_across_appends() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_B, "g-1", &[], 0);

    let mut first_claim = row(SESSION_B, "claim", "user", "untrusted claim");
    first_claim["entrypoint"] = json!("sdk-cli");
    first_claim.as_object_mut().unwrap().remove("timestamp");
    let mut first_message = row(SESSION_B, "replay", "user", "agent turn");
    first_message["source"] = json!("agent");
    let path = transcript(
        &fixture,
        SESSION_B,
        &[
            first_claim,
            first_message,
            row(SESSION_B, "original", "user", "originalorchid"),
        ],
    );
    let prompt = || {
        hook(
            &fixture,
            &["hook", "user-prompt-submit"],
            json!({
                "session_id": SESSION_B,
                "transcript_path": path,
                "cwd": fixture.home(),
                "prompt": "Continue.",
            }),
            &[],
        );
    };
    prompt();
    let before = support::audit_lines(&fixture.root());
    let mut append = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    for line in [
        row(SESSION_C, "copied", "user", "copiedorchid"),
        row(SESSION_B, "replay", "user", "replayorchid"),
        row(SESSION_B, "claim", "user", "claimedorchid"),
    ] {
        writeln!(append, "{line}").unwrap();
    }
    let next = row(SESSION_B, "next", "user", "appendedorchid").to_string();
    let split = next.len() / 2;
    append.write_all(&next.as_bytes()[..split]).unwrap();
    prompt();
    assert_eq!(support::audit_lines(&fixture.root()), before);

    append.write_all(&next.as_bytes()[split..]).unwrap();
    // Stop can capture a complete final record before its newline arrives.
    stop(&fixture, SESSION_B, &path, &[]);
    let after = support::audit_lines(&fixture.root());
    assert_eq!(after.len(), before.len() + 1);
    writeln!(append, "\n{}", row(SESSION_B, "last", "user", "lastorchid")).unwrap();
    prompt();
    let after_prompt = support::audit_lines(&fixture.root());
    assert_eq!(after_prompt.len(), after.len() + 1);
    prompt();
    stop(&fixture, SESSION_B, &path, &[]);
    assert_eq!(support::audit_lines(&fixture.root()), after_prompt);

    let total = |term| {
        invoke(
            &fixture,
            SESSION_B,
            &["search", term, "--kind", "message", "--group", "g-1"],
            0,
        )["total"]
            .as_u64()
            .unwrap()
    };
    for term in ["copiedorchid", "replayorchid", "claimedorchid"] {
        assert_eq!(total(term), 0, "{term}");
    }
    for term in ["originalorchid", "appendedorchid", "lastorchid"] {
        assert_eq!(total(term), 1, "{term}");
    }

    #[cfg(unix)]
    {
        let outside = fixture.elsewhere("outside.jsonl");
        writeln!(
            append,
            "{}",
            row(SESSION_B, "outside", "user", "outsideorchid")
        )
        .unwrap();
        drop(append);
        std::fs::rename(&path, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        prompt();
        assert_eq!(support::audit_lines(&fixture.root()), after_prompt);
        assert_eq!(total("outsideorchid"), 0);
    }
}

#[test]
fn a_text_refused_typed_form_keeps_its_first_copy_verdict_across_captures() {
    // The slash command's args are an agent wrapper, so its text refuses it while
    // its line's claims read as the user's. An edited copy with the same uuid,
    // captured later, must not become their turn: a full replay of both copies
    // stores nothing, and the incremental captures must match it.
    let refused = || {
        json!({"sessionId": SESSION_B, "uuid": "typed", "type": "user",
        "entrypoint": "claude-desktop", "origin": {"kind": "human"},
        "turnOrigin": "human", "timestamp": "2090-11-20T01:00:00Z",
        "message": {
            "role": "user",
            "content":
                "<command-message>formation</command-message>\n<command-name>/formation</command-name>\n<command-args><scheduled-prompt>refusedorchid</scheduled-prompt></command-args>",
        }})
    };
    let edited = row(SESSION_B, "typed", "user", "editedorchid");

    let incremental = Fixture::new();
    transcript(
        &incremental,
        SESSION_A,
        &[row(SESSION_A, "u", "user", QUOTE)],
    );
    open(&incremental);
    join(&incremental, SESSION_B, "g-1", &[], 0);
    let path = transcript(&incremental, SESSION_B, &[refused()]);
    let prompt = || {
        hook(
            &incremental,
            &["hook", "user-prompt-submit"],
            json!({
                "session_id": SESSION_B,
                "transcript_path": path,
                "cwd": incremental.home(),
                "prompt": "Continue.",
            }),
            &[],
        );
    };
    prompt();
    let mut append = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(append, "{edited}").unwrap();
    drop(append);
    prompt();

    let replay = Fixture::new();
    transcript(&replay, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&replay);
    join(&replay, SESSION_B, "g-1", &[], 0);
    let path = transcript(&replay, SESSION_B, &[refused(), edited]);
    hook(
        &replay,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_B,
            "transcript_path": path,
            "cwd": replay.home(),
            "prompt": "Continue.",
        }),
        &[],
    );

    let replayed = stored_turns(&replay, SESSION_B);
    assert!(replayed.is_empty(), "{replayed:?}");
    assert_eq!(stored_turns(&incremental, SESSION_B), replayed);
}

#[test]
fn claude_member_capture_replays_after_rotation_and_waits_for_a_missing_cursor() {
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_B, "g-1", &[], 0);
    let cursor = row(SESSION_B, "cursor", "user", "cursororchid");
    let path = transcript(&fixture, SESSION_B, std::slice::from_ref(&cursor));
    stop(&fixture, SESSION_B, &path, &[]);
    let before = support::audit_lines(&fixture.root());

    std::fs::rename(&path, path.with_extension("old")).unwrap();
    transcript(
        &fixture,
        SESSION_B,
        &[row(
            SESSION_B,
            "before-cursor",
            "user",
            "missingcursororchid",
        )],
    );
    stop(&fixture, SESSION_B, &path, &[]);
    assert_eq!(support::audit_lines(&fixture.root()), before);

    let mut append = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(append, "{cursor}").unwrap();
    writeln!(
        append,
        "{}",
        row(SESSION_B, "after-cursor", "user", "rotatedorchid")
    )
    .unwrap();
    drop(append);
    stop(&fixture, SESSION_B, &path, &[]);
    let after = support::audit_lines(&fixture.root());
    assert_eq!(after.len(), before.len() + 1);
    stop(&fixture, SESSION_B, &path, &[]);
    assert_eq!(support::audit_lines(&fixture.root()), after);

    let total = |term| {
        invoke(
            &fixture,
            SESSION_B,
            &["search", term, "--kind", "message", "--group", "g-1"],
            0,
        )["total"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(total("missingcursororchid"), 0);
    assert_eq!(total("cursororchid"), 1);
    assert_eq!(total("rotatedorchid"), 1);

    support::sql(
        &fixture.root(),
        "ALTER TABLE group_members DROP COLUMN ended;
         ALTER TABLE group_members DROP COLUMN restarted;
         ALTER TABLE entries DROP COLUMN decision; ALTER TABLE entries DROP COLUMN item;
         DROP TABLE group_claude_seen; DROP TABLE group_claude_progress; PRAGMA user_version = 14;",
    );
    let mut append = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(
        append,
        "{}",
        row(SESSION_B, "migration", "user", "migrationorchid")
    )
    .unwrap();
    stop(&fixture, SESSION_B, &path, &[]);
    assert_eq!(total("migrationorchid"), 1);
    assert_eq!(support::audit_lines(&fixture.root()).len(), after.len() + 1);
}

#[test]
fn typed_project_group_refuses_configured_secret_without_persisting_or_echoing_it() {
    const SECRET: &str = "orchid-secret-token";
    let fixture = Fixture::new();
    fixture.config("[redact]\nenv = [\"GROUP_SECRET\"]\n");
    let path = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "u", "user", "ordinary turn")],
    );
    for slug in [SECRET, "prefix-orchid-secret-token-suffix"] {
        let out = hook(
            &fixture,
            &["hook", "user-prompt-submit"],
            json!({"session_id": SESSION_A, "transcript_path": path, "cwd": fixture.home(),
                   "prompt": format!("/scribe group {slug}")}),
            &[("GROUP_SECRET", SECRET)],
        );
        let reply = text(&out.stdout);
        assert!(
            reply.contains("group slug contains sensitive text"),
            "{reply}"
        );
        assert!(!reply.contains(SECRET));
        assert!(!text(&out.stderr).contains(SECRET));
    }
    let list = invoke(&fixture, SESSION_A, &["group", "list"], 0);
    assert_eq!(list["items"].as_array().unwrap().len(), 0);
    let audit = support::audit_text(&fixture.root());
    assert!(!audit.contains(SECRET), "{audit}");
    assert!(
        support::audit_lines(&fixture.root())
            .iter()
            .any(|line| line["error_code"] == "invalid_text")
    );
}

#[test]
fn automatic_project_group_seat_avoids_taken_names_and_survives_a_retry() {
    let fixture = Fixture::new();
    let prompt = "/scribe group seat-collision";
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
            "prompt": prompt,
        }),
        &[],
    );
    // E shares A's eight-character prefix; an older build's seat already uses E's full id.
    const SESSION_E: &str = "11111111-eeee-4eee-8eee-eeeeeeeeeeee";
    join(&fixture, SESSION_B, "seat-collision", &[], 0);
    older_seat(&fixture, SESSION_E, "member", &[SESSION_B]);
    let squatter = show_group(&fixture, SESSION_B, "seat-collision");
    assert!(
        squatter["seats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|session| session["name"] == SESSION_E)
    );

    let args = ["group", "join", "seat-collision", "--author", "aide"];
    let joined = invoke(&fixture, SESSION_E, &args, 0);
    let seats: Vec<(&str, Vec<&str>)> = joined["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| {
            (
                seat["name"].as_str().unwrap(),
                seat["transcripts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|tool| tool.as_str().unwrap())
                    .collect(),
            )
        })
        .collect();
    let automatic = format!("{SESSION_E}-2");
    assert!(seats.contains(&("11111111", vec![SESSION_A])), "{seats:?}");
    assert!(seats.contains(&(SESSION_E, vec![SESSION_B])), "{seats:?}");
    assert!(
        seats.contains(&(automatic.as_str(), vec![SESSION_E])),
        "{seats:?}"
    );

    // The short name frees up; a retry keeps the existing automatic seat.
    invoke(&fixture, SESSION_A, &["group", "leave"], 0);
    let retry = invoke(&fixture, SESSION_E, &args, 0);
    let held: Vec<&str> = retry["seats"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|session| {
            session["transcripts"]
                .as_array()
                .unwrap()
                .contains(&json!(SESSION_E))
        })
        .map(|session| session["name"].as_str().unwrap())
        .collect();
    assert_eq!(held, [automatic.as_str()]);
    assert!(retry["seats"].as_array().unwrap().len() == 2);
}

#[test]
fn claude_code_leading_newline_slash_and_codex_skill_stay_ordinary_across_hooks_capture_and_counts()
{
    let fixture = Fixture::new();
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_B, "g-1", &[], 0);

    let leading_slash = "\n/scribe status\nI always want short status updates #scribe preferences";
    let codex_skill = "$scribe on";
    let claude_path = transcript(
        &fixture,
        SESSION_B,
        &[
            row(SESSION_B, "c-skill", "user", codex_skill),
            row(SESSION_B, "a-1", "assistant", "Noted."),
            row(SESSION_B, "c-lead", "user", leading_slash),
            row(SESSION_B, "a-2", "assistant", "Noted."),
        ],
    );

    for prompt in [leading_slash, codex_skill] {
        let out = hook(
            &fixture,
            &["hook", "user-prompt-submit"],
            json!({
                "session_id": SESSION_B,
                "transcript_path": claude_path,
                "cwd": fixture.home(),
                "prompt": prompt
            }),
            &[],
        );
        let reply = text(&out.stdout);
        assert!(
            !reply.contains("\"decision\":\"block\""),
            "Claude Code must not block ordinary prompt {prompt:?}: {reply}"
        );
    }
    assert!(
        support::control(&fixture.root())["sessions"][SESSION_B].is_null(),
        "ordinary prompts must not switch Claude Code session on"
    );

    let stop_out = hook(
        &fixture,
        &["hook", "stop"],
        json!({
            "session_id": SESSION_B,
            "transcript_path": claude_path,
            "cwd": fixture.home()
        }),
        &[],
    );
    let stop_text = text(&stop_out.stdout);
    let shown: Value = fixture.check(
        &mut fixture.cmd(&["transcript", "show", SESSION_B, "--json"]),
        support::command::Json,
    );
    assert!(
        stop_text.contains("scribe: #scribe in your message is the agent's to record"),
        "Claude Code Stop must hand off marker from leading-newline prompt: stdout={stop_text:?} shown={shown}",
    );
    assert_eq!(shown["user_turns"], 2, "{shown}");

    let conn = rusqlite::Connection::open(fixture.root().join("scribe.db")).unwrap();
    let mut stmt = conn
        .prepare("SELECT message FROM messages WHERE session = ?1 ORDER BY rowid")
        .unwrap();
    let ids: Vec<String> = stmt
        .query_map([SESSION_B], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(ids, ["c-skill", "c-lead"]);
}
