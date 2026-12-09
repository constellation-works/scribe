//! The reply a typed turn answers, read from a transcript's own order
//! (docs/design/portrait/2_design.md §1): the message just before the turn,
//! and no earlier one when that message is missing. The portrait's reply
//! comes from here because the store holds no order and only cited assistant
//! messages.

use serde_json::{Value, json};

use crate::transcript::{self, Message};

fn line(uuid: &str, role: &str, content: Value, extra: Value) -> String {
    let mut value = json!({"type": role, "uuid": uuid, "timestamp": "2026-11-01T09:59:00Z",
        "message": {"role": role, "content": content}});
    if let (Some(object), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
        object.extend(extra.clone());
    }
    format!("{value}\n")
}

fn said(uuid: &str, role: &str, text: &str) -> String {
    line(uuid, role, json!(text), json!({}))
}

/// An assistant line that only calls a tool: no text, so the reader keeps no
/// message for it.
fn tool_call(uuid: &str) -> String {
    line(
        uuid,
        "assistant",
        json!([{"type": "tool_use", "id": "t-1", "name": "Bash", "input": {}}]),
        json!({}),
    )
}

/// The tool's result: a user line with no text, which the reader keeps no
/// message for either.
fn tool_result(uuid: &str) -> String {
    line(
        uuid,
        "user",
        json!([{"type": "tool_result", "tool_use_id": "t-1", "content": "ok"}]),
        json!({}),
    )
}

fn read(lines: &[String]) -> Vec<Message> {
    transcript::parse(lines.concat().as_bytes())
}

fn uuids(messages: &[Message]) -> Vec<&str> {
    messages.iter().map(|m| m.uuid.as_str()).collect()
}

#[test]
fn a_turn_answers_the_text_reply_before_it_past_tool_lines_and_sidechain_replies() {
    let messages = read(&[
        said("u-1", "user", "Keep the merge queue."),
        said(
            "a-1",
            "assistant",
            "Which queue: the release one or the merge one?",
        ),
        tool_call("a-2"),
        tool_result("u-2"),
        line(
            "a-3",
            "assistant",
            json!("A subagent's aside."),
            json!({"isSidechain": true}),
        ),
        said("u-3", "user", "The release one."),
    ]);
    assert_eq!(uuids(&messages), ["u-1", "a-1", "u-3"]);
    let reply = transcript::reply_before(&messages, "u-3").map(Message::text);
    assert_eq!(
        reply.as_deref(),
        Some("Which queue: the release one or the merge one?")
    );
}

#[test]
fn a_turn_after_another_of_his_messages_takes_no_earlier_reply() {
    let messages = read(&[
        said("u-1", "user", "Run the tests."),
        said("a-1", "assistant", "Tests pass."),
        said("u-2", "user", "Now the lint."),
        said("u-3", "user", "And the docs."),
        tool_call("a-2"),
        tool_result("u-4"),
        said("u-5", "user", "Why did you stop?"),
    ]);
    assert!(
        transcript::reply_before(&messages, "u-1").is_none(),
        "the first message has no reply"
    );
    assert_eq!(
        transcript::reply_before(&messages, "u-2").map(|m| m.uuid.as_str()),
        Some("a-1"),
    );
    assert!(
        transcript::reply_before(&messages, "u-3").is_none(),
        "a turn after his own turn answers nothing, not the reply before it"
    );
    assert!(
        transcript::reply_before(&messages, "u-5").is_none(),
        "a tool call is not a reply, so a-1 does not answer u-5"
    );
}

#[test]
fn a_turn_missing_from_the_transcript_has_no_reply() {
    let messages = read(&[
        said("u-1", "user", "Keep it."),
        said("a-1", "assistant", "Kept."),
    ]);
    assert!(transcript::reply_before(&messages, "u-missing").is_none());
    assert!(transcript::reply_before(&[], "u-1").is_none());
}
