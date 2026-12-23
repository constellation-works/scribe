//! Which message times each provider's reader accepts.

use serde_json::json;

use crate::transcript::{antigravity as agy, codex as rollout, parse};

/// A time the store could not keep in UTC is an invalid time: Claude Code's
/// reader drops the message, and the others refuse the transcript.
#[test]
fn every_provider_refuses_a_time_outside_the_utc_years() {
    for (at, valid) in [
        ("9999-12-31T23:59:59Z", true),
        ("9999-12-31T23:59:59+01:00", true),
        ("0000-01-01T00:00:00Z", true),
        ("9999-12-31T23:59:59-01:00", false),
        ("0000-01-01T00:00:00+01:00", false),
        ("yesterday", false),
    ] {
        let claude = json!({
            "type": "user", "uuid": "u-1", "timestamp": at,
            "message": {"role": "user", "content": "Hello."},
        });
        let messages = parse(format!("{claude}\n").as_bytes());
        assert_eq!(messages.len(), usize::from(valid), "claude-code {at}");

        let codex = json!({
            "type": "response_item", "timestamp": at,
            "payload": {
                "type": "message", "role": "assistant", "id": "m-1",
                "content": [{"type": "output_text", "text": "Hello."}],
            },
        });
        let header = json!({
            "type": "session_meta",
            "payload": {
                "id": "0f8e7a52-3c1d-4b6e-9a2f-5d4c3b2a1e01", "cwd": "/work",
                "source": "cli", "thread_source": "user",
            },
        });
        let read = rollout::parse(format!("{header}\n{codex}\n").as_bytes());
        assert_eq!(read.is_ok(), valid, "codex {at}: {:?}", read.err());

        let antigravity = json!({
            "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE",
            "status": "DONE", "created_at": at, "content": "Hello.",
        });
        let read = agy::parse(format!("{antigravity}\n").as_bytes());
        assert_eq!(read.is_ok(), valid, "antigravity {at}: {:?}", read.err());
    }
}
