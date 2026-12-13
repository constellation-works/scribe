#[test]
fn typed_group_add_audits_ids_only_and_a_later_capture_resumes_after_the_stored_turns() {
    let fixture = Fixture::new();
    let typing = transcript(
        &fixture,
        SESSION_A,
        &[row(
            SESSION_A,
            "t",
            "user",
            "/scribe group add planning B C",
        )],
    );
    let past = transcript(
        &fixture,
        SESSION_B,
        &[row(
            SESSION_B,
            "b1",
            "user",
            "pastorchid typed before the add",
        )],
    );
    let line = format!("/scribe group add planning {SESSION_B} {SESSION_C}");
    let out = hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_A,
            "transcript_path": typing,
            "cwd": fixture.home(),
            "prompt": line,
        }),
        &[],
    );
    let reply = text(&out.stdout);
    assert!(reply.contains("group planning (g-1) opened"), "{reply}");
    assert!(reply.contains("1 typed turn stored"), "{reply}");
    assert!(
        reply.contains("membership only, no transcript on disk"),
        "{reply}"
    );

    let group = show_group(&fixture, SESSION_A, "planning");
    let members: Vec<&str> = group["seats"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|session| session["transcripts"].as_array().unwrap())
        .map(|tool| tool.as_str().unwrap())
        .collect();
    assert_eq!(members.len(), 2, "{members:?}");
    assert!(
        members.contains(&SESSION_B) && members.contains(&SESSION_C),
        "{members:?}"
    );
    assert!(!members.contains(&SESSION_A), "{members:?}");

    let audit = support::audit_lines(&fixture.root());
    let targets: Vec<&str> = audit
        .iter()
        .filter(|line| line["command"] == "hook user-prompt-submit")
        .map(|line| line["target"].as_str().unwrap())
        .collect();
    assert_eq!(
        targets,
        [
            format!("session:{SESSION_B}"),
            format!("session:{SESSION_C}")
        ]
    );
    let log = support::audit_text(&fixture.root());
    assert!(
        !log.contains("pastorchid") && !log.contains("planning"),
        "{log}"
    );

    // The session later resumes: its stored turn is not stored twice, and its
    // new typed turn is.
    let mut more = row(SESSION_B, "b2", "user", "lateorchid typed after the add");
    more["timestamp"] = json!("2090-11-21T01:00:00Z");
    let mut append = std::fs::OpenOptions::new()
        .append(true)
        .open(&past)
        .unwrap();
    writeln!(append, "{more}").unwrap();
    hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_B,
            "transcript_path": past,
            "cwd": fixture.home(),
            "prompt": "lateorchid typed after the add",
        }),
        &[],
    );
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
    assert_eq!(total("pastorchid"), 1);
    assert_eq!(total("lateorchid"), 1);
}

#[test]
fn typed_group_add_includes_the_typing_session_when_its_id_is_named() {
    let fixture = Fixture::new();
    let typing = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "t", "user", "/scribe group add planning A")],
    );
    let line = format!("/scribe group add planning {SESSION_A}");
    let out = hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_A,
            "transcript_path": typing,
            "cwd": fixture.home(),
            "prompt": line,
        }),
        &[],
    );
    let reply = text(&out.stdout);
    assert!(
        reply.contains(&format!(
            "{SESSION_A}: added; transcript on disk, 0 typed turns stored"
        )),
        "{reply}"
    );

    let group = show_group(&fixture, SESSION_A, "planning");
    let members: Vec<&str> = group["seats"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|session| session["transcripts"].as_array().unwrap())
        .map(|tool| tool.as_str().unwrap())
        .collect();
    assert_eq!(members, [SESSION_A]);
}

#[cfg(unix)]
#[test]
fn typed_group_add_refuses_a_linked_transcript_but_keeps_an_absent_one_membership_only() {
    let fixture = Fixture::new();
    let typing = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "t", "user", "/scribe group add planning")],
    );
    // B's transcript was replaced by a link to a file elsewhere.
    let outside = fixture.elsewhere("outside.jsonl");
    std::fs::write(
        &outside,
        format!("{}\n", row(SESSION_B, "b1", "user", "linkedorchid typed")),
    )
    .unwrap();
    support::make_private(&outside);
    std::os::unix::fs::symlink(&outside, transcript_path(&fixture, SESSION_B)).unwrap();
    let submit = |named: &str| {
        text(
            &hook(
                &fixture,
                &["hook", "user-prompt-submit"],
                json!({"session_id": SESSION_A, "transcript_path": typing, "cwd": fixture.home(),
                    "prompt": format!("/scribe group add planning {named}")}),
                &[],
            )
            .stdout,
        )
    };
    let store = scribe_core::Store::open(fixture.root());

    // The linked entry refuses the whole line, even beside an absent session.
    let reply = submit(&format!("{SESSION_B} {SESSION_C}"));
    assert!(reply.contains("group add refused"), "{reply}");
    assert!(reply.contains("nothing changed"), "{reply}");
    assert!(!reply.contains("membership only"), "{reply}");
    assert!(store.groups().unwrap().is_empty());
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &["search", "linkedorchid", "--kind", "message"],
            0
        )["total"],
        0
    );
    let log = support::audit_text(&fixture.root());
    assert!(!log.contains("linkedorchid"), "{log}");

    // A genuinely absent transcript is still membership only.
    let reply = submit(SESSION_C);
    assert!(reply.contains("group planning (g-1) opened"), "{reply}");
    assert!(
        reply.contains("membership only, no transcript on disk"),
        "{reply}"
    );
}

#[cfg(unix)]
#[test]
fn typed_group_add_refuses_a_session_with_a_regular_and_a_refused_transcript() {
    let fixture = Fixture::new();
    let typing = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "t", "user", "/scribe group add planning")],
    );
    let rollout = |text: &str| -> String {
        [
            json!({
                "type":"session_meta",
                "payload":{
                    "id": SESSION_B,
                    "source": "vscode",
                    "thread_source": "user",
                    "cwd": fixture.home(),
                },
            }),
            json!({"timestamp":"2090-11-20T01:00:00Z","type":"response_item","payload":{
                "type":"message","role":"user","id":"mixed",
                "content":[{"type":"input_text","text":text}],
                "internal_chat_message_metadata_passthrough":{
                    "turn_id":"mixed-turn",
                    "content_item_kinds":["user.text"],
                    "content_item_metadata":[{"provenance":{"type":"user"}}],
                }
            }}),
        ]
        .iter()
        .map(|record| format!("{record}\n"))
        .collect()
    };
    // B has a valid Codex rollout in the active root and, in the archived
    // root, a link named for it: discovery reports both entries.
    let active = fixture.home().join(".codex/sessions/2090/11/20");
    fixture.create_private_dir_all(&active);
    let regular = active.join(format!("rollout-2090-11-20T01-00-00-{SESSION_B}.jsonl"));
    std::fs::write(&regular, rollout("mixedorchid typed")).unwrap();
    support::make_private(&regular);
    let outside = fixture.elsewhere("outside.jsonl");
    std::fs::write(&outside, rollout("linkedmixedorchid typed")).unwrap();
    support::make_private(&outside);
    let archived = fixture.home().join(".codex/archived_sessions");
    fixture.create_private_dir_all(&archived);
    std::os::unix::fs::symlink(
        &outside,
        archived.join(format!("rollout-2090-11-19T01-00-00-{SESSION_B}.jsonl")),
    )
    .unwrap();
    let store = scribe_core::Store::open(fixture.root());
    let submit = |named: &str| {
        text(
            &hook(
                &fixture,
                &["hook", "user-prompt-submit"],
                json!({"session_id": SESSION_A, "transcript_path": typing, "cwd": fixture.home(),
                    "prompt": format!("/scribe group add planning {named}")}),
                &[],
            )
            .stdout,
        )
    };

    // The refused entry refuses the whole line, even beside an absent session:
    // nothing is joined, stored or audited.
    let reply = submit(&format!("{SESSION_B} {SESSION_C}"));
    assert!(reply.contains("group add refused"), "{reply}");
    assert!(reply.contains("nothing changed"), "{reply}");
    assert!(!reply.contains("membership only"), "{reply}");
    assert!(store.groups().unwrap().is_empty());
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &["search", "mixedorchid", "--kind", "message"],
            0
        )["total"],
        0
    );
    let log = support::audit_text(&fixture.root());
    assert!(!log.contains("mixedorchid"), "{log}");

    // A lone valid transcript still backfills, and a genuinely absent session
    // is membership only.
    transcript(
        &fixture,
        SESSION_D,
        &[row(SESSION_D, "d1", "user", "lonevalidorchid typed")],
    );
    let reply = submit(SESSION_D);
    assert!(reply.contains("group planning (g-1) opened"), "{reply}");
    assert!(reply.contains("1 typed turn stored"), "{reply}");
    let reply = submit(SESSION_C);
    assert!(
        reply.contains("membership only, no transcript on disk"),
        "{reply}"
    );

    // B still refuses its own line once the group exists, and is not a member.
    let reply = submit(SESSION_B);
    assert!(reply.contains("group add refused"), "{reply}");
    let groups = store.groups().unwrap();
    assert_eq!(groups.len(), 1);
    let members: Vec<String> = groups[0]
        .members()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(members, [SESSION_C, SESSION_D]);
}

#[test]
fn typed_group_add_resolves_prefixes_and_exact_ids_across_disk_and_store() {
    let fixture = Fixture::new();
    let typing = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "t", "user", "/scribe group add planning")],
    );
    let submit = |prompt: String| {
        hook(
            &fixture,
            &["hook", "user-prompt-submit"],
            json!({
                "session_id": SESSION_A,
                "transcript_path": typing,
                "cwd": fixture.home(),
                "prompt": prompt,
            }),
            &[],
        )
    };
    let store = scribe_core::Store::open(fixture.root());

    // Shared prefix across a disk transcript (`abcd-one`), a catalog-only
    // switched session (`abcd-two`), and a valid earlier session (`B`) refuses
    // the whole line before any group, membership, or turn writes.
    transcript(
        &fixture,
        "abcd-one",
        &[row("abcd-one", "d1", "user", "diskorchid")],
    );
    transcript(
        &fixture,
        SESSION_B,
        &[row(SESSION_B, "b1", "user", "validorchid")],
    );
    let stored_only: scribe_core::SessionId = "abcd-two".parse().unwrap();
    store
        .update_control(|state| {
            scribe_core::control::switch(
                state,
                &stored_only,
                &scribe_core::control::Switch::On,
                time::OffsetDateTime::now_utc(),
            )
        })
        .unwrap();

    let ambig = submit(format!("/scribe group add planning {SESSION_B} abcd"));
    let reply = text(&ambig.stdout);
    assert!(reply.contains("group add refused"), "{reply}");
    assert!(reply.contains("ambiguous"), "{reply}");
    assert!(
        reply.contains("abcd-one") && reply.contains("abcd-two"),
        "{reply}"
    );
    assert!(store.groups().unwrap().is_empty());
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &["search", "diskorchid", "--kind", "message"],
            0
        )["total"],
        0
    );
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &["search", "validorchid", "--kind", "message"],
            0
        )["total"],
        0
    );
    let last_audit = support::audit_lines(&fixture.root()).pop().unwrap();
    assert_eq!(last_audit["command"], "hook user-prompt-submit");
    assert_eq!(last_audit["status"], "failure");
    assert_eq!(last_audit["target"], format!("session:{SESSION_A}"));
    assert_eq!(last_audit["error_code"], "id_ambiguous");

    // Unique prefix for the disk session resolves and stores its typed turn;
    // unique prefix for the stored session adds membership only.
    let disambig = submit(String::from("/scribe group add planning abcd-o abcd-t"));
    let disambig_reply = text(&disambig.stdout);
    assert!(
        disambig_reply.contains("abcd-one: added; transcript on disk, 1 typed turn stored"),
        "{disambig_reply}"
    );
    assert!(
        disambig_reply.contains("abcd-two: added; membership only, no transcript on disk"),
        "{disambig_reply}"
    );

    // A membership-only session already in a group (`memb-two`) also collides
    // with a disk transcript (`memb-one`) on prefix `memb` before writes.
    let memb_first = submit(String::from("/scribe group add first memb-two"));
    assert!(
        text(&memb_first.stdout).contains("memb-two: added; membership only"),
        "{}",
        text(&memb_first.stdout)
    );
    transcript(
        &fixture,
        "memb-one",
        &[row("memb-one", "m1", "user", "memberorchid")],
    );
    let memb_ambig = submit(String::from("/scribe group add second memb"));
    let memb_reply = text(&memb_ambig.stdout);
    assert!(memb_reply.contains("group add refused"), "{memb_reply}");
    assert!(
        memb_reply.contains("memb-one") && memb_reply.contains("memb-two"),
        "{memb_reply}"
    );
    assert!(store.group("second").is_err());

    // Exact known IDs win across both sources, including IDs shorter than four
    // characters and when a longer ID in the other source shares the prefix.
    // 1. Exact stored ID (`abc`, <4 chars) wins over longer disk ID (`abc-one`).
    transcript(
        &fixture,
        "abc-one",
        &[row("abc-one", "x1", "user", "longdiskorchid")],
    );
    let exact_short_stored: scribe_core::SessionId = "abc".parse().unwrap();
    store
        .update_control(|state| {
            scribe_core::control::switch(
                state,
                &exact_short_stored,
                &scribe_core::control::Switch::On,
                time::OffsetDateTime::now_utc(),
            )
        })
        .unwrap();
    let short_stored = submit(String::from("/scribe group add exact-wins abc"));
    let short_stored_reply = text(&short_stored.stdout);
    assert!(
        short_stored_reply.contains("  abc: added; membership only, no transcript on disk"),
        "{short_stored_reply}"
    );
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &[
                "search",
                "longdiskorchid",
                "--kind",
                "message",
                "--group",
                "exact-wins"
            ],
            0
        )["total"],
        0
    );

    // 2. Exact disk ID (`def`, <4 chars) wins over longer stored ID (`def-two`).
    transcript(
        &fixture,
        "def",
        &[row("def", "d2", "user", "shortdiskorchid")],
    );
    let longer_stored: scribe_core::SessionId = "def-two".parse().unwrap();
    store
        .update_control(|state| {
            scribe_core::control::switch(
                state,
                &longer_stored,
                &scribe_core::control::Switch::On,
                time::OffsetDateTime::now_utc(),
            )
        })
        .unwrap();
    let short_disk = submit(String::from("/scribe group add exact-wins def"));
    let short_disk_reply = text(&short_disk.stdout);
    assert!(
        short_disk_reply.contains("  def: added; transcript on disk, 1 typed turn stored"),
        "{short_disk_reply}"
    );
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &[
                "search",
                "shortdiskorchid",
                "--kind",
                "message",
                "--group",
                "exact-wins"
            ],
            0
        )["total"],
        1
    );
}

#[test]
fn typed_group_add_backfills_other_provider_including_archived_codex() {
    let fixture = Fixture::new();
    let claude_prompt = format!("/scribe group add cross {SESSION_B}");
    let claude_path = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "a", "user", &claude_prompt)],
    );
    let archived = fixture.home().join(".codex/archived_sessions");
    fixture.create_private_dir_all(&archived);
    let codex_past = archived.join(format!("rollout-2090-11-20T01-00-00-{SESSION_B}.jsonl"));
    let codex_rows = [
        json!({
            "type":"session_meta",
            "payload":{
                "id": SESSION_B,
                "source": "vscode",
                "thread_source": "user",
                "cwd": fixture.home(),
            },
        }),
        json!({"timestamp":"2090-11-20T01:00:00Z","type":"response_item","payload":{
            "type":"message","role":"user","id":"past-codex",
            "content":[{
                "type":"input_text",
                "text":"archivedcodexorchid",
            },{"type":"input_text","text":"untrustedcodexorchid"}],
            "internal_chat_message_metadata_passthrough":{
                "turn_id":"past-turn",
                "content_item_kinds":["user.text","skill"],
                "content_item_metadata":[{
                    "provenance":{"type":"user"},
                },{"provenance":{"type":"skill"}}],
            }
        }}),
    ];
    std::fs::write(
        &codex_past,
        codex_rows
            .iter()
            .map(|record| format!("{record}\n"))
            .collect::<String>(),
    )
    .unwrap();
    support::make_private(&codex_past);
    let out = hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_A,
            "transcript_path": claude_path,
            "cwd": fixture.home(),
            "prompt": claude_prompt,
        }),
        &[],
    );
    assert!(
        text(&out.stdout).contains("1 typed turn stored"),
        "{}",
        text(&out.stdout)
    );

    let claude_past = transcript(
        &fixture,
        SESSION_D,
        &[
            row(SESSION_D, "past-claude", "user", "pastclaudeorchid"),
            row(SESSION_C, "copied", "user", "copiedclaudeorchid"),
        ],
    );
    assert!(claude_past.exists());
    let codex_prompt = format!("/scribe group add cross {SESSION_D}");
    let dir = fixture.home().join(".codex/sessions/2090/11/20");
    fixture.create_private_dir_all(&dir);
    let codex_caller = dir.join(format!("rollout-2090-11-20T01-00-00-{SESSION_C}.jsonl"));
    let caller_rows = [
        json!({
            "type":"session_meta",
            "payload":{
                "id": SESSION_C,
                "source": "vscode",
                "thread_source": "user",
                "cwd": fixture.home(),
            },
        }),
        json!({"timestamp":"2090-11-20T01:00:00Z","type":"response_item","payload":{
            "type":"message","role":"user","id":"caller",
            "content":[{"type":"input_text","text":codex_prompt}],
            "internal_chat_message_metadata_passthrough":{
                "turn_id":"caller-turn",
                "content_item_kinds":["user.text"],
                "content_item_metadata":[{"provenance":{"type":"user"}}],
            }
        }}),
    ];
    std::fs::write(
        &codex_caller,
        caller_rows
            .iter()
            .map(|record| format!("{record}\n"))
            .collect::<String>(),
    )
    .unwrap();
    support::make_private(&codex_caller);
    let out = hook(
        &fixture,
        &["--provider", "codex", "hook", "user-prompt-submit"],
        json!({
            "session_id":SESSION_C,
            "transcript_path":codex_caller,
            "cwd":fixture.home(),
            "hook_event_name":"UserPromptSubmit",
            "turn_id":"caller-turn",
            "prompt":codex_prompt,
        }),
        &[],
    );
    assert!(
        text(&out.stdout).contains("1 typed turn stored"),
        "{}",
        text(&out.stdout)
    );
    for (term, expected) in [
        ("archivedcodexorchid", 1),
        ("untrustedcodexorchid", 0),
        ("pastclaudeorchid", 1),
        ("copiedclaudeorchid", 0),
    ] {
        assert_eq!(
            invoke(
                &fixture,
                SESSION_A,
                &["search", term, "--kind", "message", "--group", "cross"],
                0
            )["total"],
            expected,
            "{term}"
        );
    }
}

#[test]
fn typed_group_add_scopes_cross_provider_collision_to_named_sessions() {
    const SESSION_E: &str = "55555555-5555-4555-8555-555555555555";
    let fixture = Fixture::new();
    let typing = transcript(
        &fixture,
        SESSION_A,
        &[row(SESSION_A, "a", "user", "/scribe group add planning")],
    );
    let write_codex = |id: &str, body: &str| {
        let dir = fixture.home().join(".codex/sessions/2090/11/20");
        fixture.create_private_dir_all(&dir);
        let path = dir.join(format!("rollout-2090-11-20T01-00-00-{id}.jsonl"));
        let rows = [
            json!({
                "type":"session_meta",
                "payload":{"id":id,"source":"vscode","thread_source":"user","cwd":fixture.home()},
            }),
            json!({"timestamp":"2090-11-20T01:00:00Z","type":"response_item","payload":{
                "type":"message","role":"user","id":"u1",
                "content":[{"type":"input_text","text":body}],
                "internal_chat_message_metadata_passthrough":{
                    "turn_id":"t1",
                    "content_item_kinds":["user.text"],
                    "content_item_metadata":[{"provenance":{"type":"user"}}],
                }
            }}),
        ];
        std::fs::write(
            &path,
            rows.iter()
                .map(|row| format!("{row}\n"))
                .collect::<String>(),
        )
        .unwrap();
        support::make_private(&path);
    };

    // B collides across Claude Code and Codex; C, D, and E do not.
    transcript(
        &fixture,
        SESSION_B,
        &[row(SESSION_B, "b1", "user", "collidingclaudeorchid")],
    );
    write_codex(SESSION_B, "collidingcodexorchid");
    transcript(
        &fixture,
        SESSION_C,
        &[row(SESSION_C, "c1", "user", "unrelatedclaudeorchid")],
    );
    write_codex(SESSION_D, "unrelatedcodexorchid");
    transcript(
        &fixture,
        SESSION_E,
        &[row(SESSION_E, "e1", "user", "partialenrollorchid")],
    );

    let submit = |group_cmd: &str, named: &str| {
        text(
            &hook(
                &fixture,
                &["hook", "user-prompt-submit"],
                json!({"session_id": SESSION_A, "transcript_path": typing, "cwd": fixture.home(),
                    "prompt": format!("/scribe group add {group_cmd} {named}")}),
                &[],
            )
            .stdout,
        )
    };
    let store = scribe_core::Store::open(fixture.root());

    // An unrelated exact named session (in Claude or Codex) succeeds despite B colliding.
    let reply = submit("planning", &format!("{SESSION_C} {SESSION_D}"));
    assert!(reply.contains("group planning (g-1) opened"), "{reply}");
    assert!(
        reply.contains(&format!(
            "{SESSION_C}: added; transcript on disk, 1 typed turn stored"
        )),
        "{reply}"
    );
    assert!(
        reply.contains(&format!(
            "{SESSION_D}: added; transcript on disk, 1 typed turn stored"
        )),
        "{reply}"
    );
    let members: Vec<String> = store
        .group("planning")
        .unwrap()
        .members()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(members, [SESSION_C, SESSION_D]);

    // Naming the colliding ID alongside an eligible session refuses the whole
    // line for both a new group and an existing group, without partial enrollment.
    for (group_cmd, named) in [
        ("other", format!("{SESSION_E} {SESSION_B}")),
        ("planning", format!("{SESSION_E} {SESSION_B}")),
        ("other", format!("{SESSION_E} {}", &SESSION_B[..8])),
    ] {
        let reply = submit(group_cmd, &named);
        assert!(reply.contains("group add refused"), "{reply}");
        assert!(
            reply.contains("exists in multiple transcript providers"),
            "{reply}"
        );
        assert!(reply.contains(SESSION_B), "{reply}");
        assert!(reply.contains("nothing changed"), "{reply}");
        let last_audit = support::audit_lines(&fixture.root()).pop().unwrap();
        assert_eq!(last_audit["command"], "hook user-prompt-submit");
        assert_eq!(last_audit["status"], "failure");
        assert_eq!(last_audit["target"], format!("session:{SESSION_A}"));
        assert_eq!(last_audit["error_code"], "usage_error");
    }

    assert!(store.group("other").is_err());
    let members: Vec<String> = store
        .group("planning")
        .unwrap()
        .members()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(members, [SESSION_C, SESSION_D]);
    for term in [
        "partialenrollorchid",
        "collidingclaudeorchid",
        "collidingcodexorchid",
    ] {
        assert_eq!(
            invoke(
                &fixture,
                SESSION_A,
                &["search", term, "--kind", "message"],
                0
            )["total"],
            0,
            "{term}"
        );
    }
}

#[test]
fn typed_multiline_group_controls_dispatch_through_hook_and_ignore_later_lines() {
    let add_line = format!("/scribe group add water-economy {SESSION_B}");
    let add_member_msg = format!("{SESSION_B}: added; membership only, no transcript on disk");
    let cases = [
        (
            "/scribe group water-economy",
            SESSION_A,
            vec!["joined group water-economy"],
        ),
        (
            add_line.as_str(),
            SESSION_B,
            vec!["group water-economy (g-1) opened", add_member_msg.as_str()],
        ),
    ];

    for (first_line, expected_member, expected_reason_parts) in cases {
        let fixture = Fixture::seeded();
        fixture.config("");
        let audit_before = support::audit_lines(&fixture.root());
        let marks_before = support::exported(&fixture.root(), "marks.json");
        let prompt = format!(
            "{first_line}\n#scribe retire preferences-1\n#scribe idea: multiline later line marker\n/scribe on"
        );
        let path = transcript(&fixture, SESSION_A, &[row(SESSION_A, "t", "user", &prompt)]);
        let out = hook(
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

        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(reply["decision"], "block", "{first_line}: {reply}");
        assert!(
            reply.get("systemMessage").is_none(),
            "{first_line}: {reply}"
        );
        assert!(
            reply.get("hookSpecificOutput").is_none(),
            "{first_line}: {reply}"
        );
        let reason = reply["reason"].as_str().unwrap();
        for part in expected_reason_parts {
            assert!(reason.contains(part), "{first_line}: {reason}");
        }
        assert!(!reason.contains("scribe: off"), "{first_line}: {reason}");

        let group = show_group(&fixture, SESSION_A, "water-economy");
        assert_eq!(group["kind"], "project", "{first_line}: {group}");
        assert_eq!(
            group["seats"],
            json!([{
                "name": &expected_member[..8],
                "role": "member",
                "transcripts": [expected_member],
                "newest_handoff": null
            }]),
            "{first_line}: {group}"
        );

        // Later prompt lines produce no independent settling, marking, or switch effect.
        assert_eq!(
            invoke(&fixture, SESSION_A, &["entry", "show", "preferences-1"], 0)["status"],
            "active",
            "{first_line}"
        );
        assert!(
            support::control(&fixture.root())["sessions"][SESSION_A].is_null(),
            "{first_line}"
        );
        assert_eq!(
            support::exported(&fixture.root(), "marks.json"),
            marks_before,
            "{first_line}"
        );
        let audit_after = support::audit_lines(&fixture.root());
        assert_eq!(
            audit_after.len(),
            audit_before.len() + 1,
            "{first_line}: {audit_after:?}"
        );
        let line = audit_after.last().unwrap();
        assert_eq!(line["command"], "hook user-prompt-submit");
        assert_eq!(line["status"], "success");
        assert_eq!(line["target"], format!("session:{expected_member}"));
        assert!(line["error_code"].is_null(), "{line}");
    }
}

// Backfill on open and join: a member's capture starts at its own transcript's
// first line, not at its join time.

#[test]
fn a_group_add_rolls_back_all_members_when_the_kit_refuses_admission() {
    let fixture = Fixture::new();
    let typing = transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    fixture.create_private_dir_all(&fixture.root().join("audit.jsonl"));
    let payload = json!({"session_id": SESSION_A, "transcript_path": typing, "cwd": fixture.home(),
        "prompt": format!("/scribe group add planning {SESSION_B} {SESSION_C}")});
    let command = ["hook", "user-prompt-submit", "--json"];
    let out = fixture.check(
        &mut fixture.cmd(&command),
        Code(1).stdin(payload.to_string().as_bytes()),
    );
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "audit_start_failed");
    assert_eq!(
        invoke(&fixture, SESSION_A, &["group", "list"], 0)["total"],
        0
    );
    std::fs::remove_dir(fixture.root().join("audit.jsonl")).unwrap();
    hook(&fixture, &command, payload, &[]);
    let rows = support::audit_lines(&fixture.root());
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|row| row["status"] == "success"));
}

#[test]
fn a_failed_hook_commit_settles_both_members_as_failures() {
    let fixture = Fixture::new();
    let typing = transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    invoke(
        &fixture,
        SESSION_A,
        &[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            "review release notes",
        ],
        0,
    );
    let conn = rusqlite::Connection::open(fixture.root().join(scribe_core::DB_FILE)).unwrap();
    conn.execute_batch(
        "CREATE TABLE required_member(id INTEGER PRIMARY KEY);
         CREATE TABLE checked_member(
             id INTEGER REFERENCES required_member(id) DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER check_join_commit AFTER INSERT ON group_members BEGIN
             INSERT INTO checked_member VALUES (1);
         END;",
    )
    .unwrap();
    drop(conn);
    let log = fixture.root().join("audit.jsonl");
    let before = std::fs::read_to_string(&log).unwrap();
    let payload = json!({"session_id": SESSION_A, "transcript_path": typing, "cwd": fixture.home(),
        "prompt": format!("/scribe group add planning {SESSION_B} {SESSION_C}")});
    let out = fixture.check(
        &mut fixture.cmd(&["hook", "user-prompt-submit", "--json"]),
        Code(1).stdin(payload.to_string().as_bytes()),
    );
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "store_database");
    assert_eq!(
        invoke(&fixture, SESSION_A, &["group", "list"], 0)["total"],
        0
    );
    let raw = std::fs::read_to_string(&log).unwrap();
    let rows: Vec<Value> = raw
        .strip_prefix(&before)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 4);
    for (index, session) in [SESSION_B, SESSION_C].into_iter().enumerate() {
        let start = &rows[index];
        let end = &rows[index + 2];
        assert_eq!(start["phase"], "started");
        assert_eq!(end["phase"], "outcome");
        assert_eq!(start["id"], end["id"]);
        assert_eq!(start["target"], format!("session:{session}"));
        assert_eq!(end["target"], start["target"]);
        assert_eq!(end["status"], "failure");
        assert_eq!(end["error_code"], "store_database");
    }
}
