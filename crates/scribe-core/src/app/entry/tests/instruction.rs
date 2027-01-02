use scribe_store::fixture::T0;
use serde_json::json;

use crate::entry::Speaker;
use crate::error::Error;
use crate::instruction::{
    Act, ClaudeGroupTurns, ClaudeSeen, Request, Spoken, Target, check, claude_conversation,
    codex_conversation, names_act, names_target,
};
use crate::session::SessionId;
use crate::transcript::Message;

fn session() -> SessionId {
    "s-1".parse().unwrap()
}

/// A typed user turn (`user`) or an assistant message, `ago`
/// minutes before [`T0`], interactive.
fn said(uuid: &str, role: Speaker, text: &str, ago: i64) -> Spoken {
    Spoken {
        message: Message {
            uuid: uuid.to_owned(),
            role,
            at: T0 - time::Duration::minutes(ago),
            blocks: vec![text.to_owned()],
            provider: crate::Provider::ClaudeCode,
        },
        typed: (role == Speaker::User).then(|| text.to_owned()),
        entrypoint: Some(String::from("cli")),
        interactive: true,
    }
}

fn user(uuid: &str, text: &str, ago: i64) -> Spoken {
    said(uuid, Speaker::User, text, ago)
}

fn assistant(uuid: &str, text: &str, ago: i64) -> Spoken {
    said(uuid, Speaker::Assistant, text, ago)
}

fn code(result: Result<crate::instruction::Instructed, Error>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(err) => err.code(),
    }
}

fn run(spoken: &[Spoken], quote: &str, act: Act, id: &str) -> &'static str {
    let session = session();
    let target = Target::new(id, id);
    code(check(
        spoken,
        &Request {
            session: &session,
            quote,
            act,
            target: &target,
            now: T0,
        },
    ))
}

#[test]
fn approve_words_pass_in_his_own_turn() {
    let p4 = Target::new("p-4", "p-4");
    for words in ["approve p-4", "Accept it", "keep p-4", "APPROVE"] {
        assert!(names_act(words, None, Act::Approve, &p4), "{words}");
    }
    // Lowercasing İ produces a combining dot inside the original token.
    for words in ["approval later", "keeper", "İAPPROVE"] {
        assert!(!names_act(words, None, Act::Approve, &p4), "{words}");
    }
}

#[test]
fn a_bare_affirmative_approves_only_after_a_reply_saying_approve_or_accept_next_to_the_id() {
    let p4 = Target::new("p-4", "p-4");
    for yes in ["yes", "ok", "Okay.", "go ahead", "do it!"] {
        assert!(
            names_act(yes, Some("Approve p-4 and p-9?"), Act::Approve, &p4),
            "{yes}"
        );
        assert!(
            names_act(yes, Some("Shall I accept p-4?"), Act::Approve, &p4),
            "{yes}"
        );
        assert!(!names_act(yes, None, Act::Approve, &p4), "{yes}: no reply");
        assert!(
            !names_act(yes, Some("Shall I look at p-4 again?"), Act::Approve, &p4),
            "{yes}: the reply does not ask to approve"
        );
        assert!(
            !names_act(yes, Some("Approve p-5?"), Act::Approve, &p4),
            "{yes}: the reply asks about another id"
        );
        assert!(
            !names_act(
                yes,
                Some("Approve the first?\nAnd p-4 is open."),
                Act::Approve,
                &p4
            ),
            "{yes}: approve is not on the id's line"
        );
    }
    for words in ["go", "go right ahead", "go aheadish"] {
        assert!(
            !names_act(words, Some("Approve p-4?"), Act::Approve, &p4),
            "{words}"
        );
    }
}

#[test]
fn reject_retire_and_forget_need_their_word_in_his_turn() {
    let target = Target::new("preferences-3", "preferences-3");
    let reply = Some("Reject, retire or forget preferences-3?");
    for act in [Act::Reject, Act::Retire, Act::Forget] {
        assert!(
            !names_act("yes", reply, act, &target),
            "{act}: an affirmative alone"
        );
    }
    for words in [
        "reject it",
        "decline",
        "drop that",
        "discard",
        "delete",
        "remove",
    ] {
        assert!(names_act(words, None, Act::Reject, &target), "{words}");
    }
    for words in ["retire it", "delete", "remove", "hide it", "drop"] {
        assert!(names_act(words, None, Act::Retire, &target), "{words}");
    }
    assert!(!names_act("decline", None, Act::Retire, &target));
    for words in [
        "forget it",
        "erase",
        "purge",
        "permanently",
        "gone for good",
    ] {
        assert!(names_act(words, None, Act::Forget, &target), "{words}");
    }
    assert!(
        !names_act("delete it", None, Act::Forget, &target),
        "delete retires; it does not forget"
    );
    assert!(!names_act("good for you", None, Act::Forget, &target));
}

#[test]
fn a_target_is_named_only_as_a_whole_id() {
    let p4 = Target::new("p-4", "p-4");
    assert!(names_target("approve p-4.", &p4));
    assert!(names_target("(p-4)", &p4));
    assert!(!names_target("approve p-45", &p4));
    assert!(!names_target("approve xp-4", &p4));
    let prefix = Target::new("preferences-12", "pref");
    assert!(
        names_target("retire pref please", &prefix),
        "the prefix given"
    );
    assert!(names_target("retire preferences-12", &prefix));
    assert!(!names_target("retire preferences-1", &prefix));
}

#[test]
fn the_check_refuses_each_failure_with_its_code() {
    let spoken = [
        user("u-1", "please approve p-4 for me", 40),
        assistant("a-1", "Approve p-7?", 9),
        user("u-2", "yes", 8),
        user("u-3", "and some other thought", 3),
        assistant("a-3", "Noted.", 2),
        user("u-4", "approve p-9 now please", 1),
    ];
    assert_eq!(run(&spoken, "approve p-9 now", Act::Approve, "p-9"), "ok");
    assert_eq!(
        run(&spoken, "yes", Act::Approve, "p-7"),
        "ok",
        "a whole short turn is its own quote"
    );
    assert_eq!(
        run(&spoken, "Approve p-7?", Act::Approve, "p-7"),
        "instruction_not_found",
        "the assistant's words are not his"
    );
    assert_eq!(
        run(&spoken, "approve p-10 later", Act::Approve, "p-10"),
        "instruction_not_found"
    );
    assert_eq!(
        run(&spoken, "please approve p-4", Act::Approve, "p-4"),
        "instruction_stale",
        "not among his last three typed turns"
    );
    assert_eq!(
        run(&spoken, "approve p-9 now", Act::Approve, "p-4"),
        "instruction_mismatch",
        "another target"
    );
    assert_eq!(
        run(&spoken, "approve p-9 now", Act::Reject, "p-9"),
        "instruction_mismatch",
        "another act"
    );
    assert_eq!(
        run(&spoken, "yes", Act::Reject, "p-7"),
        "instruction_mismatch"
    );
}

#[test]
fn an_instruction_older_than_thirty_minutes_is_stale() {
    let fresh = [user("u-1", "approve p-4 please", 30)];
    assert_eq!(run(&fresh, "approve p-4", Act::Approve, "p-4"), "ok");
    let old = [user("u-1", "approve p-4 please", 31)];
    assert_eq!(
        run(&old, "approve p-4", Act::Approve, "p-4"),
        "instruction_stale"
    );
}

#[test]
fn a_turn_without_an_interactive_entry_point_is_refused() {
    let mut turn = user("u-1", "approve p-4 please", 1);
    turn.interactive = false;
    turn.entrypoint = Some(String::from("sdk-cli"));
    assert_eq!(
        run(&[turn], "approve p-4", Act::Approve, "p-4"),
        "not_interactive"
    );
}

fn claude_line(uuid: &str, role: &str, text: &str, extra: serde_json::Value) -> String {
    let mut line = json!({"type": role, "uuid": uuid, "timestamp": "2026-11-01T09:59:00Z",
        "message": {"role": role, "content": text}});
    if let (Some(line), Some(extra)) = (line.as_object_mut(), extra.as_object()) {
        line.extend(extra.clone());
    }
    format!("{line}\n")
}

/// The desktop app's origin fields on a turn the user typed.
fn desktop_human() -> serde_json::Value {
    json!({"entrypoint": "claude-desktop", "origin": {"kind": "human"},
        "promptSource": "sdk", "turnOrigin": "human"})
}

/// A slash command the user typed, as the desktop app stores it: its name and
/// args in tags, the args being their words.
fn slash(uuid: &str, args: &str, extra: serde_json::Value) -> String {
    let text = format!(
        "<command-message>formation</command-message>\n<command-name>/formation</command-name>\n<command-args>{args}</command-args>"
    );
    claude_line(uuid, "user", &text, extra)
}

/// A `queued_command` attachment line: a message typed while the agent was busy.
fn queued_line(uuid: &str, attachment: serde_json::Value, extra: serde_json::Value) -> String {
    let mut line = json!({"type": "attachment", "uuid": uuid,
        "timestamp": "2026-11-01T09:59:00Z", "attachment": attachment});
    if let (Some(line), Some(extra)) = (line.as_object_mut(), extra.as_object()) {
        line.extend(extra.clone());
    }
    format!("{line}\n")
}

fn queued(prompt: &str, origin: serde_json::Value) -> serde_json::Value {
    json!({"type": "queued_command", "prompt": prompt, "origin": origin, "humanTurn": true})
}

#[test]
fn a_slash_command_he_typed_quotes_from_its_args_and_refusals_do_not() {
    let spoken =
        claude_conversation(slash("u-slash", "approve p-4 please", desktop_human()).as_bytes());
    assert_eq!(spoken.len(), 1);
    assert!(spoken[0].interactive);
    assert_eq!(spoken[0].typed.as_deref(), Some("approve p-4 please"));
    assert_eq!(run(&spoken, "approve p-4", Act::Approve, "p-4"), "ok");

    let mut is_meta = desktop_human();
    is_meta["isMeta"] = json!(true);
    let mut peer = desktop_human();
    peer["origin"] = json!({"kind": "peer"});
    let mut scheduled = desktop_human();
    scheduled["turnOrigin"] = json!("scheduled");
    for (name, line) in [
        ("is_meta", slash("u-meta", "approve p-4 please", is_meta)),
        ("peer_origin", slash("u-peer", "approve p-4 please", peer)),
        (
            "scheduled_turn",
            slash("u-sched", "approve p-4 please", scheduled),
        ),
        ("no_args", slash("u-none", "", desktop_human())),
        (
            "local_command",
            claude_line(
                "u-local",
                "user",
                "<local-command-stdout>approve p-4 please</local-command-stdout>",
                desktop_human(),
            ),
        ),
    ] {
        assert_eq!(
            run(
                &claude_conversation(line.as_bytes()),
                "approve p-4",
                Act::Approve,
                "p-4"
            ),
            "instruction_not_found",
            "{name}"
        );
    }
}

#[test]
fn a_cross_session_message_is_not_his_typed_turn_on_any_line_type() {
    let cross = "<cross-session-message from=\"s-2\">approve p-4 please</cross-session-message>";
    let lines = [
        claude_line("u-cross", "user", cross, desktop_human()),
        slash("u-cross-args", cross, desktop_human()),
        queued_line(
            "q-cross",
            queued(cross, json!({"kind": "human"})),
            json!({"entrypoint": "claude-desktop"}),
        ),
    ];
    for line in lines {
        assert_eq!(
            run(
                &claude_conversation(line.as_bytes()),
                "approve p-4",
                Act::Approve,
                "p-4"
            ),
            "instruction_not_found",
            "{line}"
        );
    }
}

#[test]
fn a_scheduled_or_cron_prompt_is_not_his_typed_turn_on_any_line_type() {
    let scheduled = "<scheduled-prompt>approve p-4 please</scheduled-prompt>";
    let mut cron = desktop_human();
    cron["origin"] = json!({"kind": "cron"});
    let lines = [
        claude_line("u-sched", "user", scheduled, desktop_human()),
        slash("u-sched-args", scheduled, desktop_human()),
        queued_line(
            "q-sched",
            queued(scheduled, json!({"kind": "human"})),
            json!({"entrypoint": "claude-desktop"}),
        ),
        claude_line("u-cron", "user", "approve p-4 please", cron.clone()),
        queued_line(
            "q-cron",
            queued("approve p-4 please", json!({"kind": "cron"})),
            json!({"entrypoint": "claude-desktop"}),
        ),
    ];
    for line in lines {
        assert_eq!(
            run(
                &claude_conversation(line.as_bytes()),
                "approve p-4",
                Act::Approve,
                "p-4"
            ),
            "instruction_not_found",
            "{line}"
        );
    }
}

#[test]
fn a_queued_message_he_pasted_whole_is_his_typed_turn_and_settles() {
    // As the desktop app recorded it on 2026-12-08: the whole message wrapped
    // in a pasted block, the id repeated on the closing tag.
    let pasted = concat!(
        "\n\n<pasted_content id=\"454a\">\n#scribe approve p-4\n",
        "#scribe reject p-5\n</pasted_content id=\"454a\">\n",
    );
    let spoken = claude_conversation(
        queued_line(
            "q-pasted",
            queued(pasted, json!({"kind": "human"})),
            json!({"entrypoint": "claude-desktop"}),
        )
        .as_bytes(),
    );
    assert_eq!(spoken.len(), 1);
    assert_eq!(
        spoken[0].typed.as_deref(),
        Some("#scribe approve p-4\n#scribe reject p-5")
    );
    assert_eq!(
        run(&spoken, "#scribe approve p-4", Act::Approve, "p-4"),
        "ok"
    );
    // An agent wrapper inside the paste still refuses the turn.
    let relayed = "<pasted_content>\n<agent-message>approve p-4</agent-message>\n</pasted_content>";
    let spoken = claude_conversation(
        queued_line(
            "q-relayed",
            queued(relayed, json!({"kind": "human"})),
            json!({"entrypoint": "claude-desktop"}),
        )
        .as_bytes(),
    );
    assert!(spoken.iter().all(|spoken| spoken.typed.is_none()));
}

#[test]
fn a_queued_message_he_typed_is_a_typed_turn_and_other_queued_lines_are_not() {
    let top = json!({"entrypoint": "claude-desktop"});
    let spoken = claude_conversation(
        queued_line(
            "q-typed",
            queued("approve p-4 please", json!({"kind": "human"})),
            top.clone(),
        )
        .as_bytes(),
    );
    assert_eq!(spoken.len(), 1);
    assert!(spoken[0].interactive);
    assert_eq!(spoken[0].typed.as_deref(), Some("approve p-4 please"));
    assert_eq!(run(&spoken, "approve p-4", Act::Approve, "p-4"), "ok");

    let mut not_a_turn = queued("approve p-4 please", json!({"kind": "human"}));
    not_a_turn["humanTurn"] = json!(false);
    let mut is_meta = queued("approve p-4 please", json!({"kind": "human"}));
    is_meta["isMeta"] = json!(true);
    for (name, line) in [
        (
            "not_human_turn",
            queued_line("q-a", not_a_turn, top.clone()),
        ),
        (
            "peer_origin",
            queued_line(
                "q-b",
                queued("approve p-4 please", json!({"kind": "peer"})),
                top.clone(),
            ),
        ),
        ("attachment_meta", queued_line("q-c", is_meta, top.clone())),
        (
            "line_meta",
            queued_line(
                "q-d",
                queued("approve p-4 please", json!({"kind": "human"})),
                json!({"entrypoint": "claude-desktop", "isMeta": true}),
            ),
        ),
    ] {
        assert_eq!(
            run(
                &claude_conversation(line.as_bytes()),
                "approve p-4",
                Act::Approve,
                "p-4"
            ),
            "instruction_not_found",
            "{name}"
        );
    }
}

#[test]
fn a_queued_message_with_a_contradicting_line_claim_is_not_his_typed_turn() {
    // The attachment says he typed it; a claim on the line itself says otherwise.
    let typed = || queued("approve p-4 please", json!({"kind": "human"}));
    let contradicting = [
        ("turn_origin_cron", json!({"turnOrigin": "cron"})),
        ("top_origin_cron", json!({"origin": {"kind": "cron"}})),
        ("top_origin_peer", json!({"origin": {"kind": "peer"}})),
        ("source_peer", json!({"source": "peer"})),
        (
            "prompt_origin_task",
            json!({"promptOrigin": "task-notification"}),
        ),
        ("prompt_source_cron", json!({"promptSource": "cron"})),
    ];
    for (name, claim) in contradicting {
        let mut top = json!({"entrypoint": "claude-desktop"});
        top.as_object_mut()
            .unwrap()
            .extend(claim.as_object().unwrap().clone());
        let line = queued_line("q-claim", typed(), top);
        assert_eq!(
            run(
                &claude_conversation(line.as_bytes()),
                "approve p-4",
                Act::Approve,
                "p-4"
            ),
            "instruction_not_found",
            "{name}"
        );
        assert!(
            crate::instruction::claude_group_turns(line.as_bytes(), &session()).is_empty(),
            "{name}"
        );
    }
    let plain = queued_line(
        "q-plain",
        typed(),
        json!({"entrypoint": "claude-desktop", "turnOrigin": "human"}),
    );
    assert_eq!(
        run(
            &claude_conversation(plain.as_bytes()),
            "approve p-4",
            Act::Approve,
            "p-4"
        ),
        "ok"
    );
}

#[test]
fn group_turns_store_his_slash_command_args_and_queued_words_only() {
    let bytes = [
        slash("u-slash", "duo scribe, open our release review", desktop_human()),
        queued_line(
            "q-typed",
            queued("can you create the scribe group", json!({"kind": "human"})),
            json!({"entrypoint": "claude-desktop"}),
        ),
        claude_line(
            "u-clear",
            "user",
            "<command-name>/clear</command-name>\n<command-message>clear</command-message>\n<command-args></command-args>",
            desktop_human(),
        ),
    ]
    .concat();
    let turns = crate::instruction::claude_group_turns(bytes.as_bytes(), &session());
    let texts: Vec<(&str, &str)> = turns
        .iter()
        .map(|turn| (turn.message.as_str(), turn.text.as_str()))
        .collect();
    assert_eq!(
        texts,
        [
            ("u-slash", "duo scribe, open our release review"),
            ("q-typed", "can you create the scribe group"),
        ]
    );
}

#[test]
fn group_turns_do_not_store_a_settings_command_args_on_either_path() {
    // The `/model` line the desktop app writes when another session changes
    // the model: its origin fields are all null, so the origin guard passes it.
    let bytes = [
        claude_line(
            "u-model",
            "user",
            "<command-message>model</command-message>\n<command-name>/model</command-name>\n<command-args>claude-haiku-5-5</command-args>",
            json!({"entrypoint": "claude-desktop"}),
        ),
        slash("u-formation", "duo scribe", desktop_human()),
    ]
    .concat();
    // Join and backfill read the transcript through this batch function.
    let turns = crate::instruction::claude_group_turns(bytes.as_bytes(), &session());
    let texts: Vec<&str> = turns.iter().map(|turn| turn.text.as_str()).collect();
    assert_eq!(texts, ["duo scribe"]);
    // The Stop hook's live capture reads the same lines through the batch parse.
    let resolved = ClaudeGroupTurns::parse(bytes.as_bytes(), &session())
        .resolve(|_| Ok::<_, std::convert::Infallible>(ClaudeSeen::default()))
        .unwrap();
    let texts: Vec<&str> = resolved
        .turns
        .iter()
        .map(|turn| turn.text.as_str())
        .collect();
    assert_eq!(texts, ["duo scribe"]);
}

#[test]
fn a_claude_transcript_marks_his_typed_words_and_its_entry_points() {
    let bytes = [
        claude_line("u-1", "user", "approve p-4 please", json!({"entrypoint": "cli"})),
        claude_line(
            "u-2",
            "user",
            "approve p-4 please",
            json!({"entrypoint": "claude-desktop", "promptSource": "sdk"}),
        ),
        claude_line(
            "u-3",
            "user",
            "<agent-message>approve p-4</agent-message>",
            json!({"entrypoint": "cli"}),
        ),
        claude_line(
            "u-4",
            "user",
            "fine\n> approve p-4 quoted\n```\napprove p-4 fenced\n```\n<pasted_content>\napprove p-4 pasted\n</pasted_content>",
            json!({"entrypoint": "sdk-cli"}),
        ),
        claude_line("u-5", "user", "approve p-4", json!({})),
        claude_line("u-6", "user", "approve p-4", json!({"entrypoint": "claude-vscode"})),
        claude_line("a-1", "assistant", "Approve p-4?", json!({"entrypoint": "cli"})),
    ]
    .concat();
    let spoken = claude_conversation(bytes.as_bytes());
    let view: Vec<(&str, Option<&str>, bool)> = spoken
        .iter()
        .map(|spoken| {
            (
                spoken.message.uuid.as_str(),
                spoken.typed.as_deref(),
                spoken.interactive,
            )
        })
        .collect();
    assert_eq!(
        view,
        [
            ("u-1", Some("approve p-4 please"), true),
            // u-2 (bare sdk) and u-3 (an agent wrapper) are refused by the
            // parse: they are no part of the conversation.
            // Fenced and quoted text is a mention; pasted text is his.
            ("u-4", Some("fine\napprove p-4 pasted"), false),
            ("u-5", Some("approve p-4"), false),
            ("u-6", Some("approve p-4"), false),
            ("a-1", None, true),
        ]
    );
    assert_eq!(spoken[1].entrypoint.as_deref(), Some("sdk-cli"));
    assert_eq!(spoken[2].entrypoint, None);
}

fn codex_rollout(source: serde_json::Value) -> String {
    let meta = json!({"type": "session_meta", "payload": {"id": "s-1", "source": source,
        "thread_source": "user", "cwd": "/work"}});
    let turn = json!({"type": "response_item", "timestamp": "2026-11-01T09:59:00Z",
        "payload": {"type": "message", "id": "m-1", "role": "user",
            "content": [{"type": "input_text", "text": "approve p-4 please"}],
            "internal_chat_message_metadata_passthrough": {"turn_id": "t-1",
                "content_item_kinds": ["user.text"],
                "content_item_metadata": [{"provenance": {"type": "user"}}]}}});
    format!("{meta}\n{turn}\n")
}

#[test]
fn a_codex_rollout_is_interactive_only_from_its_cli_or_vscode_source() {
    for source in ["cli", "vscode"] {
        let spoken =
            codex_conversation(codex_rollout(json!(source)).as_bytes(), &session()).unwrap();
        assert_eq!(spoken.len(), 1, "{source}");
        assert!(spoken[0].interactive, "{source}");
        assert_eq!(spoken[0].typed.as_deref(), Some("approve p-4 please"));
        assert_eq!(run(&spoken, "approve p-4", Act::Approve, "p-4"), "ok");
    }
    for source in [
        json!("exec"),
        json!({"subagent": {"other": "guardian"}}),
        json!(null),
    ] {
        let refused = codex_conversation(codex_rollout(source.clone()).as_bytes(), &session());
        assert_eq!(
            refused.map(|_| ()).map_err(|error| error.code()),
            Err("not_interactive"),
            "{source}"
        );
    }
    let other: SessionId = "s-2".parse().unwrap();
    assert_eq!(
        codex_conversation(codex_rollout(json!("cli")).as_bytes(), &other)
            .map(|_| ())
            .map_err(|error| error.code()),
        Err("instruction_not_found")
    );
}

#[test]
fn conservative_instruction_regressions() {
    for (text, act, id) in [
        ("don't retire preferences-2", Act::Retire, "preferences-2"),
        ("do not approve p-4", Act::Approve, "p-4"),
        ("never forget preferences-2", Act::Forget, "preferences-2"),
        (
            "Retire preferences-3, not preferences-2",
            Act::Retire,
            "preferences-2",
        ),
        (
            "Do not, under any circumstances, retire preferences-2",
            Act::Retire,
            "preferences-2",
        ),
        (
            "Please don't\nretire preferences-2",
            Act::Retire,
            "preferences-2",
        ),
        (
            "Don't retire preferences-2, preferences-3, or preferences-4.",
            Act::Retire,
            "preferences-3",
        ),
        (
            "retire preferences-2 but keep another",
            Act::Retire,
            "preferences-2",
        ),
        (
            "retire preferences-2 except that one",
            Act::Retire,
            "preferences-2",
        ),
        ("Don't forget to approve p-4", Act::Approve, "p-4"),
    ] {
        assert_eq!(
            run(&[user("u", text, 0)], text, act, id),
            "instruction_mismatch",
            "{text}"
        );
    }
    for (reply, answer) in [
        ("Approve p-4?", "Yes, but not p-4"),
        ("Don't approve p-4, but approve p-9?", "yes"),
    ] {
        assert_eq!(
            run(
                &[assistant("a", reply, 0), user("u", answer, 0)],
                answer,
                Act::Approve,
                "p-4"
            ),
            "instruction_mismatch"
        );
    }
    for answer in ["yes, approve it", "approve p-4"] {
        assert_eq!(
            run(
                &[assistant("a", "Approve p-4?", 0), user("u", answer, 0)],
                answer,
                Act::Approve,
                "p-4"
            ),
            "ok"
        );
    }
    assert_eq!(
        run(
            &[user("u", "retire preferences-2", 0)],
            "retire preferences-2",
            Act::Retire,
            "preferences-2"
        ),
        "ok"
    );
    for reply in ["approved p-4?", "accepted p-4?"] {
        assert_eq!(
            run(
                &[assistant("a", reply, 0), user("u", "yes", 0)],
                "yes",
                Act::Approve,
                "p-4"
            ),
            "instruction_mismatch"
        );
    }
    assert!(!names_target("approve anything", &Target::new("", "")));
}

#[test]
fn precise_freshness_boundaries() {
    let mut future = user("u", "approve p-4", 0);
    future.message.at = T0 + time::Duration::nanoseconds(1);
    assert_eq!(
        run(&[future], "approve p-4", Act::Approve, "p-4"),
        "instruction_stale"
    );
    assert_eq!(
        run(
            &[user("u", "approve p-4", 30)],
            "approve p-4",
            Act::Approve,
            "p-4"
        ),
        "ok"
    );
}

#[test]
fn a_queued_message_is_corroborated_by_its_attachment_origin() {
    // A queued message's attachment carries the human origin that makes it a
    // turn, and that claim corroborates an sdk prompt source on the line.
    let queued_sdk = queued_line(
        "q-sdk",
        queued("approve p-4 please", json!({"kind": "human"})),
        json!({"entrypoint": "claude-desktop", "promptSource": "sdk"}),
    );
    assert_eq!(
        run(
            &claude_conversation(queued_sdk.as_bytes()),
            "approve p-4",
            Act::Approve,
            "p-4"
        ),
        "ok"
    );
}

#[test]
fn an_ordinary_sdk_row_is_corroborated_by_its_own_fields_not_by_an_attachment() {
    // An attachment on an ordinary row is no claim on it: the human origin it
    // carries cannot vouch for the row's sdk prompt source.
    let incidental = json!({"entrypoint": "claude-desktop", "promptSource": "sdk",
        "attachment": {"origin": {"kind": "human"}}});
    let line = claude_line("u-att", "user", "approve p-4", incidental);
    assert_eq!(
        run(
            &claude_conversation(line.as_bytes()),
            "approve p-4",
            Act::Approve,
            "p-4"
        ),
        "instruction_not_found"
    );
    assert!(crate::instruction::claude_group_turns(line.as_bytes(), &session()).is_empty());

    // The row's own turn origin still corroborates it.
    let own = json!({"entrypoint": "claude-desktop", "promptSource": "sdk",
        "turnOrigin": "human", "attachment": {"origin": {"kind": "human"}}});
    let line = claude_line("u-own", "user", "approve p-4", own);
    assert_eq!(
        run(
            &claude_conversation(line.as_bytes()),
            "approve p-4",
            Act::Approve,
            "p-4"
        ),
        "ok"
    );
}

#[test]
fn origin_claims_fail_closed_and_ignore_nonconversation_lines() {
    for field in [
        "source",
        "promptSource",
        "prompt_source",
        "origin",
        "promptOrigin",
        "prompt_origin",
        "turnOrigin",
        "turn_origin",
    ] {
        for value in [json!(null), json!(42), json!({}), json!([]), json!(true)] {
            let mut extra = json!({"entrypoint":"cli"});
            extra[field] = value;
            let line = claude_line("u", "user", "approve p-4", extra);
            assert_eq!(
                run(
                    &claude_conversation(line.as_bytes()),
                    "approve p-4",
                    Act::Approve,
                    "p-4"
                ),
                "instruction_not_found",
                "{field}"
            );
        }
    }
    for origin in [
        json!({"kind": null}),
        json!({"kind": 42}),
        json!({"kind": ""}),
        json!({"kind": "  "}),
        json!({"kind": {}}),
    ] {
        let line = claude_line(
            "u",
            "user",
            "approve p-4",
            json!({
                "entrypoint": "claude-desktop",
                "origin": origin,
                "promptSource": "sdk",
                "turnOrigin": "human",
            }),
        );
        assert_eq!(
            run(
                &claude_conversation(line.as_bytes()),
                "approve p-4",
                Act::Approve,
                "p-4"
            ),
            "instruction_not_found",
            "{origin}"
        );
    }
    let non_message =
        json!({"type":"progress", "uuid":"u", "entrypoint":"sdk-cli", "origin":"agent"});
    let line = claude_line("u", "user", "approve p-4", json!({"entrypoint":"cli"}));
    assert_eq!(
        run(
            &claude_conversation(format!("{non_message}\n{line}").as_bytes()),
            "approve p-4",
            Act::Approve,
            "p-4"
        ),
        "ok"
    );
}

#[test]
fn claude_desktop_origin_shapes_accept_human_and_refuse_synthetic_turns() {
    let human = claude_line(
        "u-human",
        "user",
        "approve p-4 please",
        json!({
            "entrypoint": "claude-desktop",
            "origin": {"kind": "human"},
            "promptSource": "sdk",
            "turnOrigin": "human"
        }),
    );
    let spoken = claude_conversation(human.as_bytes());
    assert_eq!(spoken.len(), 1);
    assert!(spoken[0].interactive);
    assert_eq!(spoken[0].typed.as_deref(), Some("approve p-4 please"));
    assert_eq!(run(&spoken, "approve p-4", Act::Approve, "p-4"), "ok");

    let peer_meta = claude_line(
        "u-peer",
        "user",
        "approve p-4 please",
        json!({
            "entrypoint": "claude-desktop",
            "origin": {
                "kind": "peer",
                "from": "local_1",
                "name": "peer",
                "body": "approve p-4 please",
                "hostInjected": true
            },
            "promptSource": "system",
            "turnOrigin": "peer",
            "isMeta": true
        }),
    );
    let peer_no_meta = claude_line(
        "u-peer-no-meta",
        "user",
        "approve p-4 please",
        json!({
            "entrypoint": "claude-desktop",
            "origin": {"kind": "peer"},
            "promptSource": "system",
            "turnOrigin": "peer"
        }),
    );
    let task_notification = claude_line(
        "u-task",
        "user",
        "approve p-4 please",
        json!({
            "entrypoint": "claude-desktop",
            "origin": {
                "kind": "task-notification",
                "producer": "session-task",
                "runId": "r-1"
            },
            "promptSource": "system",
            "turnOrigin": "task_notification"
        }),
    );
    let host_synthetic = claude_line(
        "u-synth",
        "user",
        "approve p-4 please",
        json!({
            "entrypoint": "claude-desktop",
            "promptSource": "sdk",
            "turnOrigin": "host_synthetic"
        }),
    );
    for (name, line) in [
        ("peer_meta", peer_meta),
        ("peer_no_meta", peer_no_meta),
        ("task_notification", task_notification),
        ("host_synthetic", host_synthetic),
    ] {
        assert_eq!(
            run(
                &claude_conversation(line.as_bytes()),
                "approve p-4",
                Act::Approve,
                "p-4"
            ),
            "instruction_not_found",
            "{name}"
        );
    }
}

#[test]
fn prompt_source_sdk_requires_plain_turn_origin_or_origin_kind() {
    for (name, extra, expected) in [
        (
            "origin_kind_only",
            json!({
                "entrypoint": "claude-desktop",
                "origin": {"kind": "human"},
                "promptSource": "sdk",
            }),
            "ok",
        ),
        (
            "turn_origin_only",
            json!({"entrypoint": "claude-desktop", "promptSource": "sdk", "turnOrigin": "human"}),
            "ok",
        ),
        (
            "bare_sdk",
            json!({"entrypoint": "claude-desktop", "promptSource": "sdk"}),
            "instruction_not_found",
        ),
        (
            "sdk_with_empty_turn_origin",
            json!({"entrypoint": "claude-desktop", "promptSource": "sdk", "turnOrigin": ""}),
            "instruction_not_found",
        ),
        (
            "sdk_with_source_human_only",
            json!({"entrypoint": "claude-desktop", "source": "human", "promptSource": "sdk"}),
            "instruction_not_found",
        ),
        (
            "source_sdk_with_turn_origin_human",
            json!({"entrypoint": "claude-desktop", "source": "sdk", "turnOrigin": "human"}),
            "instruction_not_found",
        ),
        (
            "conflicting_turn_origin",
            json!({
                "entrypoint": "claude-desktop",
                "origin": {"kind": "human"},
                "promptSource": "sdk",
                "turnOrigin": "host_synthetic",
            }),
            "instruction_not_found",
        ),
        (
            "system_with_human_origin",
            json!({
                "entrypoint": "claude-desktop",
                "origin": {"kind": "human"},
                "promptSource": "system",
                "turnOrigin": "human",
            }),
            "instruction_not_found",
        ),
    ] {
        let line = claude_line("u", "user", "approve p-4 please", extra);
        assert_eq!(
            run(
                &claude_conversation(line.as_bytes()),
                "approve p-4",
                Act::Approve,
                "p-4"
            ),
            expected,
            "{name}"
        );
    }
}

#[test]
fn codex_control_lines_do_not_age_out_the_instruction() {
    let mut rollout = codex_rollout(json!("cli"));
    for index in 0..3 {
        let row = json!({
            "type": "response_item",
            "timestamp": "2026-11-01T09:59:00Z",
            "payload": {
                "type": "message",
                "id": format!("control-{index}"),
                "role": "user",
                "content": [{"type": "input_text", "text": "/scribe status"}],
                "internal_chat_message_metadata_passthrough": {
                    "turn_id": format!("t-{index}"),
                    "content_item_kinds": ["user.text"],
                    "content_item_metadata": [{"provenance": {"type": "user"}}],
                },
            },
        });
        rollout.push_str(&format!("{row}\n"));
    }
    let spoken = codex_conversation(rollout.as_bytes(), &session()).unwrap();
    assert_eq!(run(&spoken, "approve p-4", Act::Approve, "p-4"), "ok");
}

#[test]
fn own_word_segments_split_across_removed_blockquotes_and_fences() {
    use crate::instruction::own_word_segments;

    assert_eq!(
        own_word_segments("Use narrow\n> only for the draft\ncolumn names."),
        ["Use narrow", "column names."]
    );
    assert_eq!(
        own_word_segments("Use narrow\n```\nonly for the draft\n```\ncolumn names."),
        ["Use narrow", "column names."]
    );
    assert_eq!(
        own_word_segments("Use narrow\n~~~\nonly for the draft\n~~~\ncolumn names."),
        ["Use narrow", "column names."]
    );
    assert_eq!(
        own_word_segments("Use narrow\n\ncolumn names."),
        ["Use narrow\n\ncolumn names."]
    );
}

#[test]
fn own_word_segments_stay_contiguous_across_paste_tags() {
    use crate::instruction::{own_word_segments, own_words};

    for text in [
        "Use narrow\n<pasted_content>\ncolumn names.\n</pasted_content>",
        "<pasted_content>\nUse narrow\n</pasted_content>\ncolumn names.",
        "Use narrow\n<pasted_content id=\"7\">\ncolumn names.\n</pasted_content id=\"7\">",
    ] {
        assert_eq!(
            own_word_segments(text),
            ["Use narrow\ncolumn names."],
            "{text:?}"
        );
        assert_eq!(own_word_segments(text), [own_words(text)], "{text:?}");
    }
    // Blockquotes and fences still split outside a paste block.
    assert_eq!(
        own_word_segments(
            "Use narrow\n<pasted_content>\ncolumn names.\n</pasted_content>\n> only for the draft\nmore."
        ),
        ["Use narrow\ncolumn names.", "more."]
    );
    assert_eq!(
        own_word_segments(
            "Use narrow\n<pasted_content>\ncolumn names.\n</pasted_content>\n```\nonly for the draft\n```\nmore."
        ),
        ["Use narrow\ncolumn names.", "more."]
    );
    // Blockquotes and fences still split inside a paste block.
    assert_eq!(
        own_word_segments(
            "Use narrow\n<pasted_content>\n> only for the draft\ncolumn names.\n</pasted_content>\nafter."
        ),
        ["Use narrow", "column names.\nafter."]
    );
    assert_eq!(
        own_word_segments(
            "Use narrow\n<pasted_content>\n```\nonly for the draft\n```\ncolumn names.\n</pasted_content>\nafter."
        ),
        ["Use narrow", "column names.\nafter."]
    );
}
