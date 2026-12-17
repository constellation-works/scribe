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

/// A reader of `records` filler records of `len` bytes each after one
/// session_meta, made as it is read: the rollout is never in memory.
struct Generated {
    head: std::io::Cursor<Vec<u8>>,
    record: Vec<u8>,
    left: usize,
    at: usize,
}

impl std::io::Read for Generated {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.head.read(buf)?;
        if read > 0 || self.left == 0 {
            return Ok(read);
        }
        let take = buf.len().min(self.record.len() - self.at);
        buf[..take].copy_from_slice(&self.record[self.at..self.at + take]);
        self.at += take;
        if self.at == self.record.len() {
            self.at = 0;
            self.left -= 1;
        }
        Ok(take)
    }
}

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

/// A record no reader of the rollout keeps: a tool output of `len` bytes.
fn tool_output(call: usize, len: usize) -> Value {
    json!({
        "timestamp": "2026-12-11T04:00:01Z",
        "type": "response_item",
        "payload": {
            "type": "function_call_output",
            "call_id": format!("call-{call}"),
            "output": "x".repeat(len),
        },
    })
}

fn bounds(record: u64, kept: u64) -> codex::Bounds {
    codex::Bounds { record, kept }
}

fn streamed(bytes: &[u8], bounds: codex::Bounds) -> std::io::Result<Vec<u8>> {
    codex::conversation_records(std::io::BufReader::new(bytes), bounds)
}

#[test]
fn a_streamed_rollout_keeps_what_parse_reads_and_never_skips_a_complete_record() {
    let id: SessionId = "9a1b2c3d-0000-4000-8000-000000000014".parse().unwrap();
    let meta = json!({
        "type": "session_meta",
        "payload": {"id": id, "cwd": "/work", "source": "vscode", "thread_source": "user"},
    });
    let reasoning = json!({
        "type": "response_item",
        "payload": {"type": "reasoning", "encrypted_content": "e".repeat(600)},
    });
    let event =
        json!({"type": "event_msg", "payload": {"type": "user_message", "message": "Ship it"}});
    let whole = to_jsonl(&[
        meta.clone(),
        tool_output(1, 700),
        user_message("u-1", "t-1", &["Ship it"], Some("composer")),
        event,
        reasoning,
        tool_output(2, 900),
        assistant_message("a-1", "Shipped."),
        user_message("u-2", "t-2", &["And the docs"], None),
    ]);
    let roomy = bounds(2048, 2048);
    let kept = streamed(&whole, roomy).unwrap();
    assert!(
        kept.len() < whole.len() / 2,
        "tool output and reasoning are not kept"
    );
    let (full, part) = (codex::parse(&whole).unwrap(), codex::parse(&kept).unwrap());
    let ids = |rollout: &codex::Rollout| -> Vec<String> {
        rollout
            .messages
            .iter()
            .map(|message| message.uuid.clone())
            .collect()
    };
    assert_eq!(
        ids(&part),
        ids(&full),
        "the kept records parse as the whole file does"
    );
    assert_eq!(ids(&part), ["u-1", "a-1", "u-2"]);
    assert_eq!(part.typed.len(), 2);
    assert_eq!((part.session, part.cwd.as_str()), (id, "/work"));

    let next = user_message("u-3", "t-3", &["Later turn"], None).to_string();
    let half = &next[..next.len() / 2];
    // (tail appended to the rollout, outcome): Ok(last kept message id) or
    // Err(the refusal's text).
    let cases: [(String, codex::Bounds, Result<&str, &str>); 7] = [
        // A final record the host is still writing waits for the next read.
        (half.to_owned(), roomy, Ok("u-2")),
        // A final record with no newline that is whole is read.
        (next.clone(), roomy, Ok("u-3")),
        (format!("{next}\n"), roomy, Ok("u-3")),
        // A complete record that is not JSON is never stepped over.
        (format!("{half}\n{next}\n"), roomy, Err("malformed JSONL")),
        // Nor is a record past the record bound, kept or not.
        (
            format!("{}\n", tool_output(3, 4096)),
            roomy,
            Err("record at byte"),
        ),
        (
            format!("{next}\n"),
            bounds(2048, u64::try_from(kept.len()).unwrap()),
            Err("conversation exceeds"),
        ),
        (
            String::new(),
            bounds(2048, u64::try_from(kept.len()).unwrap()),
            Ok("u-2"),
        ),
    ];
    for (tail, bounds, expected) in cases {
        let mut bytes = whole.clone();
        bytes.extend_from_slice(tail.as_bytes());
        match (streamed(&bytes, bounds), expected) {
            (Ok(kept), Ok(last)) => {
                let rollout = codex::parse(&kept).unwrap();
                assert_eq!(rollout.messages.last().unwrap().uuid, last, "tail {tail:?}");
            }
            (Err(error), Err(why)) => {
                assert_eq!(
                    error.kind(),
                    std::io::ErrorKind::InvalidInput,
                    "tail {tail:?}"
                );
                assert!(error.to_string().contains(why), "tail {tail:?}: {error}");
            }
            (got, want) => panic!("tail {tail:?}: got {got:?}, want {want:?}"),
        }
    }
}

#[test]
fn a_streamed_rollout_takes_memory_bounded_by_its_bounds_not_its_length() {
    use std::io::Read as _;
    let id: SessionId = "9a1b2c3d-0000-4000-8000-000000000015".parse().unwrap();
    let head = to_jsonl(&[
        json!({
            "type": "session_meta",
            "payload": {"id": id, "cwd": "/work", "source": "cli", "thread_source": "user"},
        }),
        user_message("u-1", "t-1", &["First"], None),
    ]);
    let record = format!("{}\n", tool_output(0, 64 * 1024 - 200)).into_bytes();
    // 96 MiB of rollout, past the 64 MiB whole-read bound, through a reader
    // that holds one 64 KiB record; the read may hold one record and 4 KiB.
    let records = 96 * 16;
    let mut reader = Generated {
        head: std::io::Cursor::new(head),
        record,
        left: records,
        at: 0,
    };
    let kept = streamed_from(&mut reader, bounds(64 * 1024, 4 * 1024)).unwrap();
    assert_eq!(reader.left, 0, "the whole rollout was read");
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
    let rollout = codex::parse(&kept).unwrap();
    assert_eq!(rollout.typed.len(), 1);
    assert!(kept.len() <= 4 * 1024);
}

fn streamed_from(reader: &mut Generated, bounds: codex::Bounds) -> std::io::Result<Vec<u8>> {
    codex::conversation_records(std::io::BufReader::new(reader), bounds)
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage checked Codex rollouts for unit tests"
)]
fn checked_codex_reads_reuse_the_verified_session_identity() {
    use crate::transcript::{TranscriptState, check, read_checked, read_checked_bytes, read_for};

    let id: SessionId = "9a1b2c3d-0000-4000-8000-000000000020".parse().unwrap();
    let other: SessionId = "9a1b2c3d-0000-4000-8000-000000000021".parse().unwrap();
    let meta = json!({
        "type": "session_meta",
        "payload": {"id": id, "cwd": "/work", "source": "vscode", "thread_source": "user"},
    });
    let body = to_jsonl(&[meta, assistant_message("a-1", "Hi.")]);

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(format!("rollout-2026-12-11-{id}.jsonl"));
    std::fs::write(&path, &body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let scope = Scope::new(vec![root.path()], scribe_store::Provider::Codex);

    assert_eq!(check(&scope, &path, &id), Ok(TranscriptState::Present));
    assert_eq!(read_checked(&scope, &path, &id).unwrap().unwrap(), body);
    assert_eq!(
        read_checked_bytes(&scope, &path, &id).unwrap().unwrap(),
        body
    );
    assert_eq!(read_for(&scope, &path).unwrap(), body);

    let missing = root
        .path()
        .join(format!("rollout-2026-12-11-{other}.jsonl"));
    assert_eq!(
        check(&scope, &missing, &other),
        Ok(TranscriptState::Missing)
    );
    assert!(read_checked(&scope, &missing, &other).unwrap().is_none());
    assert!(
        read_checked_bytes(&scope, &missing, &other)
            .unwrap()
            .is_none()
    );

    let bad_meta = json!({
        "type": "session_meta",
        "payload": {"id": other, "cwd": "/work", "source": "vscode", "thread_source": "user"},
    });
    let bad_body = to_jsonl(&[bad_meta, assistant_message("a-1", "Hi.")]);
    std::fs::write(&path, &bad_body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let refused = "Codex transcript name and host session identity disagree";
    let check_err = check(&scope, &path, &id).unwrap_err();
    assert!(check_err.contains(refused), "{check_err}");
    match read_checked(&scope, &path, &id) {
        Err(Unreadable::Refused(why)) => assert!(why.contains(refused), "{why}"),
        other => panic!("expected a name/host refusal, got {other:?}"),
    }
    assert!(
        read_for(&scope, &path).is_err(),
        "read_for still verifies the file name and host identity"
    );
    assert_eq!(
        read_checked_bytes(&scope, &path, &id).unwrap().unwrap(),
        bad_body,
        "the unparsed path stays available for later classification"
    );

    std::fs::write(&path, &body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let shape = "the transcript is not named for the payload's session_id";
    assert_eq!(check(&scope, &path, &other).unwrap_err(), shape);
    match read_checked(&scope, &path, &other) {
        Err(Unreadable::Refused(why)) => assert_eq!(why, shape),
        other => panic!("expected a requested-session refusal, got {other:?}"),
    }
}
