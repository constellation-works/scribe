//! Bounded provider tail reads used by the session pass.

use scribe_store::Provider;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

use crate::SessionId;
use crate::transcript::{PASS_TAIL_BYTES, Scope, Unreadable, read_checked, read_tail};

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage a checked Codex rollout and replace its metadata"
)]
fn a_codex_tail_checks_the_header_but_skips_the_middle() {
    let root = tempfile::tempdir().unwrap();
    let id: SessionId = "9a1b2c3d-0000-4000-8000-000000000001".parse().unwrap();
    let path = root.path().join(format!("rollout-2026-12-06-{id}.jsonl"));
    let header = json!({"type": "session_meta", "payload": {
        "id": id, "cwd": "/work", "source": "vscode", "thread_source": "user",
    }});
    let latest = json!({"timestamp": "2026-12-06T03:00:00Z", "type": "response_item", "payload": {
        "type": "message", "role": "assistant", "id": "new",
        "content": [{"type": "output_text", "text": "A new reply."}],
    }});
    // The invalid middle line must never be parsed by a tail probe.
    let middle = "x".repeat(usize::try_from(PASS_TAIL_BYTES).unwrap());
    let transcript = format!("{header}\n{middle}\n{latest}\n{{");
    std::fs::write(&path, transcript).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let scope = Scope::new(vec![root.path()], Provider::Codex);
    let messages = read_tail(&scope, &path, &id).unwrap().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].uuid, "new");
    assert!(matches!(
        read_checked(&scope, &path, &id),
        Err(Unreadable::Refused(_))
    ));

    let mut wrong = header;
    wrong["payload"]["id"] = json!("9a1b2c3d-0000-4000-8000-000000000002");
    std::fs::write(&path, format!("{wrong}\n{latest}\n")).unwrap();
    assert!(matches!(
        read_tail(&scope, &path, &id),
        Err(Unreadable::Refused(_))
    ));
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage checked Codex rollouts with differing thread origins"
)]
fn a_codex_tail_admits_only_interactive_thread_origins() {
    let root = tempfile::tempdir().unwrap();
    let id: SessionId = "9a1b2c3d-0000-4000-8000-000000000003".parse().unwrap();
    let path = root.path().join(format!("rollout-2026-12-06-{id}.jsonl"));
    let latest = json!({"timestamp": "2026-12-06T03:00:00Z", "type": "response_item", "payload": {
        "type": "message", "role": "assistant", "id": "new",
        "content": [{"type": "output_text", "text": "A new reply."}],
    }});
    let scope = Scope::new(vec![root.path()], Provider::Codex);
    let cases = [
        ("vscode", Some("user"), true),
        ("vscode", Some("agent_created_thread"), true),
        ("cli", Some("user"), true),
        ("vscode", Some("security_scan"), false),
        ("vscode", None, false),
        ("cli", Some("agent_created_thread"), false),
    ];
    for (source, thread_source, admitted) in cases {
        let mut payload = json!({"id": id, "cwd": "/work", "source": source});
        if let Some(origin) = thread_source {
            payload["thread_source"] = json!(origin);
        }
        let header = json!({"type": "session_meta", "payload": payload});
        std::fs::write(&path, format!("{header}\n{latest}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let read = read_tail(&scope, &path, &id);
        if admitted {
            assert_eq!(
                read.unwrap().unwrap().len(),
                1,
                "{source} {thread_source:?}"
            );
        } else {
            assert!(
                matches!(read, Err(Unreadable::Refused(_))),
                "{source} {thread_source:?}"
            );
        }
    }
}
