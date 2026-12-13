//! Synthetic Codex rollout classification and queue-wake exclusion tests.

use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

use crate::SessionId;
use crate::transcript::codex::{self, excluded_thread};
use crate::transcript::{PASS_TAIL_BYTES, Scope, Unreadable, read_tail};

const FORMATION_WAKE: &str = concat!(
    "Formation: mail is waiting for this seat. ",
    "Formation queued this line. The operator did not type it.",
);

fn user_message(id: &str, turn_id: &str, blocks: &[&str], turn_trigger: Option<&str>) -> Value {
    let content: Vec<Value> = blocks
        .iter()
        .map(|text| json!({"type": "input_text", "text": text}))
        .collect();
    let kinds = vec![json!("user.text"); blocks.len()];
    let metadata = vec![json!({"provenance": {"type": "user"}}); blocks.len()];
    let mut passthrough = json!({
        "turn_id": turn_id,
        "content_item_kinds": kinds,
        "content_item_metadata": metadata,
    });
    if let Some(trigger) = turn_trigger {
        passthrough["turn_trigger"] = json!(trigger);
    }
    json!({
        "timestamp": "2026-12-11T04:00:00Z",
        "type": "response_item",
        "payload": {
            "type": "message",
            "role": "user",
            "id": id,
            "content": content,
            "internal_chat_message_metadata_passthrough": passthrough,
        },
    })
}

fn assistant_message(id: &str, text: &str) -> Value {
    json!({
        "timestamp": "2026-12-11T04:00:05Z",
        "type": "response_item",
        "payload": {
            "type": "message",
            "role": "assistant",
            "id": id,
            "content": [{"type": "output_text", "text": text}],
        },
    })
}

fn to_jsonl(rows: &[Value]) -> Vec<u8> {
    rows.iter()
        .map(|row| format!("{row}\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage checked Codex rollouts for unit tests"
)]
fn formation_queue_wake_is_excluded_while_genuine_typed_text_is_kept() {
    let id: SessionId = "9a1b2c3d-0000-4000-8000-000000000010".parse().unwrap();
    let meta = json!({
        "type": "session_meta",
        "payload": {
            "id": id,
            "cwd": "/work",
            "source": "vscode",
            "thread_source": "agent_created_thread",
        },
    });
    let quoted_wake = format!("Why did Codex queue: {FORMATION_WAKE}");
    let rows = vec![
        meta.clone(),
        user_message("wake-exact", "t-1", &[FORMATION_WAKE], None),
        user_message(
            "wake-padded",
            "t-2",
            &[&format!("  {FORMATION_WAKE}\n")],
            None,
        ),
        user_message(
            "genuine-composer",
            "t-3",
            &["Ship the backfill"],
            Some("composer"),
        ),
        user_message(
            "mixed-blocks",
            "t-4",
            &[FORMATION_WAKE, "Keep this adjacent user block"],
            None,
        ),
        user_message("quoted-in-prose", "t-5", &[&quoted_wake], Some("composer")),
        assistant_message("reply-1", "Acknowledged."),
    ];
    let bytes = to_jsonl(&rows);

    let rollout = codex::parse(&bytes).unwrap();
    let typed_texts: Vec<String> = rollout
        .typed
        .iter()
        .map(|turn| turn.message.text())
        .collect();
    assert_eq!(
        typed_texts,
        [
            "Ship the backfill",
            "Keep this adjacent user block",
            quoted_wake.as_str(),
        ]
    );
    let message_ids: Vec<&str> = rollout
        .messages
        .iter()
        .map(|message| message.uuid.as_str())
        .collect();
    assert_eq!(
        message_ids,
        [
            "genuine-composer",
            "mixed-blocks",
            "quoted-in-prose",
            "reply-1"
        ]
    );

    // Bounded tail reads share `conversation` and exclude the wake lines too.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(format!("rollout-2026-12-11-{id}.jsonl"));
    let middle = "x".repeat(usize::try_from(PASS_TAIL_BYTES).unwrap());
    let tail_rows = format!(
        "{meta}\n{middle}\n{}\n{}\n{}\n",
        user_message("wake-tail", "t-6", &[FORMATION_WAKE], None),
        user_message(
            "genuine-tail",
            "t-7",
            &["Final typed line"],
            Some("composer")
        ),
        assistant_message("reply-tail", "Done."),
    );
    std::fs::write(&path, tail_rows).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let scope = Scope::new(vec![root.path()], scribe_store::Provider::Codex);
    let tail = read_tail(&scope, &path, &id).unwrap().unwrap();
    let tail_ids: Vec<&str> = tail.iter().map(|message| message.uuid.as_str()).collect();
    assert_eq!(tail_ids, ["genuine-tail", "reply-tail"]);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage checked Codex rollouts for unit tests"
)]
fn composer_typed_formation_wake_is_kept_while_the_synthetic_wake_stays_excluded() {
    let seat: SessionId = "9a1b2c3d-0000-4000-8000-000000000012".parse().unwrap();
    let cli: SessionId = "9a1b2c3d-0000-4000-8000-000000000013".parse().unwrap();
    let seat_meta = json!({
        "type": "session_meta",
        "payload": {
            "id": seat,
            "cwd": "/work",
            "source": "vscode",
            "thread_source": "agent_created_thread",
        },
    });

    // An agent-created Desktop seat: the synthetic wake (no trigger) is dropped,
    // while the same exact text the operator typed in the composer is kept.
    let seat_bytes = to_jsonl(&[
        seat_meta.clone(),
        user_message("wake-synthetic", "t-1", &[FORMATION_WAKE], None),
        user_message("wake-composer", "t-2", &[FORMATION_WAKE], Some("composer")),
        assistant_message("reply-1", "Acknowledged."),
    ]);
    let rollout = codex::parse(&seat_bytes).unwrap();
    let typed: Vec<String> = rollout
        .typed
        .iter()
        .map(|turn| turn.message.text())
        .collect();
    assert_eq!(typed, [FORMATION_WAKE]);
    let ids: Vec<&str> = rollout
        .messages
        .iter()
        .map(|message| message.uuid.as_str())
        .collect();
    assert_eq!(ids, ["wake-composer", "reply-1"]);

    // An ordinary CLI rollout follows the same boundary.
    let cli_meta = json!({
        "type": "session_meta",
        "payload": {"id": cli, "cwd": "/work", "source": "cli", "thread_source": "user"},
    });
    let cli_bytes = to_jsonl(&[
        cli_meta,
        user_message("cli-synthetic", "t-3", &[FORMATION_WAKE], None),
        user_message("cli-composer", "t-4", &[FORMATION_WAKE], Some("composer")),
    ]);
    let rollout = codex::parse(&cli_bytes).unwrap();
    let typed: Vec<String> = rollout
        .typed
        .iter()
        .map(|turn| turn.message.text())
        .collect();
    assert_eq!(typed, [FORMATION_WAKE]);
    let ids: Vec<&str> = rollout
        .messages
        .iter()
        .map(|message| message.uuid.as_str())
        .collect();
    assert_eq!(ids, ["cli-composer"]);

    // Bounded tail reads share `conversation`, so they keep the same split.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(format!("rollout-2026-12-11-{seat}.jsonl"));
    let middle = "x".repeat(usize::try_from(PASS_TAIL_BYTES).unwrap());
    let tail_rows = format!(
        "{seat_meta}\n{middle}\n{}\n{}\n",
        user_message("wake-tail-synthetic", "t-5", &[FORMATION_WAKE], None),
        user_message(
            "wake-tail-composer",
            "t-6",
            &[FORMATION_WAKE],
            Some("composer")
        ),
    );
    std::fs::write(&path, tail_rows).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let scope = Scope::new(vec![root.path()], scribe_store::Provider::Codex);
    let tail = read_tail(&scope, &path, &seat).unwrap().unwrap();
    let tail_ids: Vec<&str> = tail.iter().map(|message| message.uuid.as_str()).collect();
    assert_eq!(tail_ids, ["wake-tail-composer"]);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage checked Codex rollouts for unit tests"
)]
fn subagent_and_non_interactive_boundaries_remain_intact() {
    let id: SessionId = "9a1b2c3d-0000-4000-8000-000000000011".parse().unwrap();
    let subagent = to_jsonl(&[
        json!({
            "type": "session_meta",
            "payload": {"id": id, "cwd": "/work", "source": {"subagent": {"spawn": {}}}},
        }),
        user_message(
            "u-1",
            "t-1",
            &["Genuine text in subagent"],
            Some("composer"),
        ),
    ]);
    assert!(codex::parse(&subagent).is_err());
    assert!(excluded_thread(&subagent, &id));

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(format!("rollout-2026-12-11-{id}.jsonl"));
    let security = to_jsonl(&[
        json!({
            "type": "session_meta",
            "payload": {
                "id": id,
                "cwd": "/work",
                "source": "vscode",
                "thread_source": "security_scan",
            },
        }),
        user_message("u-1", "t-1", &["Automated prompt"], None),
    ]);
    std::fs::write(&path, security).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let scope = Scope::new(vec![root.path()], scribe_store::Provider::Codex);
    assert!(matches!(
        read_tail(&scope, &path, &id),
        Err(Unreadable::Refused(_))
    ));
}
