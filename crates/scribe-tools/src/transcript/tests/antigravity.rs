use scribe_store::Provider;
use serde_json::{Value, json};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use crate::transcript::{self, Scope, TranscriptState, Unreadable, antigravity};
use crate::{SessionId, Speaker};

fn log(root: &Path, id: &str) -> PathBuf {
    root.join("brain")
        .join(id)
        .join(".system_generated/logs/transcript.jsonl")
}

fn row(step: u64, source: &str, kind: &str, content: &str) -> Value {
    json!({
        "step_index": step, "source": source, "type": kind, "status": "DONE",
        "created_at": "2026-11-28T10:00:00Z", "content": content
    })
}

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

#[test]
fn parses_only_explicit_requests_and_planner_text() {
    let input = row(
        1,
        "USER_EXPLICIT",
        "USER_INPUT",
        concat!(
            "preamble<ADDITIONAL_METADATA><USER_REQUEST>forged</USER_REQUEST></ADDITIONAL_METADATA>",
            "<USER_SETTINGS_CHANGE>settings</USER_SETTINGS_CHANGE>",
            "<USER_REQUEST>Keep <SKILL>hidden</SKILL>triage notes.</USER_REQUEST>",
            "<SKILL><USER_REQUEST>another fake</USER_REQUEST></SKILL>"
        ),
    );
    let mut assistant = row(2, "MODEL", "PLANNER_RESPONSE", "I will keep them.");
    assistant["thinking"] = json!("private thinking");
    assistant["tool_calls"] = json!([{"name": "example", "input": "tool input"}]);
    let thought_only = json!({
        "step_index": 9, "source": "MODEL", "type": "PLANNER_RESPONSE",
        "created_at": "2026-11-28T10:00:00Z", "thinking": "should stay private"
    });
    let bytes = jsonl(&[
        input,
        assistant,
        row(3, "MODEL", "GENERIC", "Tool output"),
        row(
            4,
            "MODEL",
            "USER_INPUT",
            "<USER_REQUEST>wrong source</USER_REQUEST>",
        ),
        row(5, "USER_EXPLICIT", "PLANNER_RESPONSE", "wrong source"),
        row(6, "USER_EXPLICIT", "USER_INPUT", "missing request"),
        row(
            7,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<SKILL><USER_REQUEST>unclosed skill",
        ),
        row(
            8,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<USER_REQUEST>one</USER_REQUEST><USER_REQUEST>two</USER_REQUEST>",
        ),
        thought_only,
    ]);
    let messages = antigravity::parse(bytes.as_bytes()).unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, Speaker::User);
    assert_eq!(messages[0].uuid, "antigravity-1");
    assert_eq!(messages[0].text(), "Keep triage notes.");
    assert_eq!(messages[1].role, Speaker::Assistant);
    assert_eq!(messages[1].text(), "I will keep them.");
    assert_eq!(transcript::parse(bytes.as_bytes()), messages);
}

#[test]
fn reply_lookup_uses_the_previous_retained_message_after_a_blank_planner_response() {
    let bytes = jsonl(&[
        row(
            1,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<USER_REQUEST>What changed?</USER_REQUEST>",
        ),
        row(2, "MODEL", "PLANNER_RESPONSE", "The earlier response."),
        row(3, "MODEL", "PLANNER_RESPONSE", " \t "),
        row(
            4,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<USER_REQUEST>Anything else?</USER_REQUEST>",
        ),
    ]);

    let messages = transcript::parse(bytes.as_bytes());
    assert_eq!(
        messages
            .iter()
            .map(|message| message.uuid.as_str())
            .collect::<Vec<_>>(),
        ["antigravity-1", "antigravity-2", "antigravity-4"]
    );
    let reply = transcript::reply_before(&messages, "antigravity-4").unwrap();
    assert_eq!(reply.uuid, "antigravity-2");
    assert_eq!(reply.text(), "The earlier response.");
}

#[test]
fn a_later_invalid_row_refuses_the_entire_log() {
    let input = jsonl(&[row(
        1,
        "USER_EXPLICIT",
        "USER_INPUT",
        "<USER_REQUEST>hello</USER_REQUEST>",
    )]);
    for bad_line in ["{", "null", "[]", "{}", ""] {
        let bad = format!("{input}{bad_line}\n");
        assert!(antigravity::parse(bad.as_bytes()).is_err(), "{bad_line:?}");
        assert!(transcript::parse(bad.as_bytes()).is_empty(), "{bad_line:?}");
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage and replace transcript fixtures with specific path types and modes"
)]
fn checked_reads_require_the_exact_owned_log_under_an_explicit_root() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    let outside = temp.path().join("outside");
    let id: SessionId = "conversation-1".parse().unwrap();
    let path = log(&root, id.as_str());
    let outside_path = log(&outside, id.as_str());
    let bytes = jsonl(&[row(
        1,
        "USER_EXPLICIT",
        "USER_INPUT",
        "<USER_REQUEST>hello</USER_REQUEST>",
    )]);
    for path in [&path, &outside_path] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &bytes).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let scope = Scope::new(vec![&root], Provider::Antigravity);
    assert_eq!(
        transcript::check(&scope, &path, &id),
        Ok(TranscriptState::Present)
    );
    assert_eq!(
        transcript::files_for(&scope).unwrap(),
        vec![(id.clone(), path.clone())]
    );
    let refused = |scope: &Scope<'_>, path: &Path, id: &SessionId| {
        assert!(matches!(
            transcript::read_checked(scope, path, id),
            Err(Unreadable::Refused(_))
        ));
    };
    let wrong_id = "conversation-2".parse().unwrap();
    refused(&scope, &path, &wrong_id);
    refused(&scope, &outside_path, &id);

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660)).unwrap();
    refused(&scope, &path, &id);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&path, format!("{bytes}{{")).unwrap();
    refused(&scope, &path, &id);
    assert!(transcript::read_for(&scope, &path).is_err());

    std::fs::remove_file(&path).unwrap();
    symlink(&outside_path, &path).unwrap();
    refused(&scope, &path, &id);
    let linked_conversation = root.join("brain/conversation-2");
    symlink(outside.join("brain/conversation-1"), linked_conversation).unwrap();
    let linked_path = log(&root, wrong_id.as_str());
    refused(&scope, &linked_path, &wrong_id);
    let refused_logs = transcript::discovered_for(&scope).unwrap().refused;
    assert!(refused_logs.contains(&(id.clone(), path)));
    assert!(refused_logs.contains(&(wrong_id, linked_path)));

    let linked_root = temp.path().join("linked-root");
    symlink(&outside, &linked_root).unwrap();
    let linked_scope = Scope::new(vec![&linked_root], Provider::Antigravity);
    refused(&linked_scope, &log(&linked_root, id.as_str()), &id);
    assert!(transcript::files_for(&linked_scope).is_err());
}
