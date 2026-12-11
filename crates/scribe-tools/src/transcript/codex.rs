//! Fail-closed adapter for Codex desktop rollout messages. This is an
//! intentionally version-sensitive interface, not a stable Codex contract.
//! Host content metadata, rather than a role or hook payload claim, identifies
//! typed user text. Same-user file forgery remains outside this accident guard.

use serde_json::Value;
use std::collections::BTreeSet;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::Message;
use crate::{SessionId, Speaker};

/// Synthetic wake line Formation injects into a Codex seat's input queue.
/// Codex Desktop serializes it as `user.text` with `provenance.type == "user"`
/// and no `turn_trigger`; excluding it at the shared conversation boundary keeps
/// downstream turn capture, group backfill, verification and passes from
/// attributing it to the operator. An explicit `turn_trigger: "composer"` is
/// the one override: the operator typed or pasted that block into the composer.
const FORMATION_QUEUE_WAKE: &str = concat!(
    "Formation: mail is waiting for this seat. ",
    "Formation queued this line. The operator did not type it.",
);

/// One host-attributed human input, separate from injected skill instructions.
#[derive(Clone, Debug)]
pub struct TypedTurn {
    /// Stable host turn id (several input messages may share it).
    pub turn_id: String,
    /// The message id, timestamp and user-owned text blocks.
    pub message: Message,
}

/// Verified main-thread transcript metadata and supported conversation items.
#[derive(Debug)]
pub struct Rollout {
    /// Session id in the host's session metadata.
    pub session: SessionId,
    /// Working directory recorded by the host.
    pub cwd: String,
    /// User-owned input messages, in file order.
    pub typed: Vec<TypedTurn>,
    /// Typed inputs and assistant text; never tools, system or skills.
    pub messages: Vec<Message>,
}

/// Whether a well-formed rollout explicitly identifies an excluded thread.
/// Unknown or missing metadata remains a provenance refusal.
#[must_use]
pub fn excluded_thread(bytes: &[u8], expected: &SessionId) -> bool {
    let rows: Result<Vec<Value>, _> = bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(serde_json::from_slice)
        .collect();
    let Ok(rows) = rows else { return false };
    let mut metas = rows.iter().filter(|row| row["type"] == "session_meta");
    let Some(meta) = metas.next() else {
        return false;
    };
    if metas.next().is_some() {
        return false;
    }
    if session_identity(&meta["payload"]).as_ref() != Ok(expected) {
        return false;
    }
    let source = &meta["payload"]["source"];
    matches!(source.as_str(), Some("exec" | "codex_exec"))
        || source
            .as_object()
            .is_some_and(|obj| obj.contains_key("subagent"))
}

fn session_identity(meta: &Value) -> Result<SessionId, String> {
    let session: SessionId = meta["id"]
        .as_str()
        .ok_or("Codex session_meta has no id")?
        .parse()
        .map_err(|_| "invalid Codex session id")?;
    if meta
        .get("session_id")
        .is_some_and(|id| id.as_str() != Some(session.as_str()))
    {
        return Err(String::from("contradictory Codex session identity"));
    }
    Ok(session)
}

/// Parse a supported main user thread. Unsupported or contradictory identity
/// metadata is refused, never guessed from message roles.
pub fn parse(bytes: &[u8]) -> Result<Rollout, String> {
    let rows: Vec<_> = rows(bytes).collect::<Result<_, _>>()?;
    let metas: Vec<_> = rows
        .iter()
        .filter(|row| row["type"] == "session_meta")
        .collect();
    if metas.len() != 1 {
        return Err(String::from(
            "unsupported Codex transcript: expected one session_meta",
        ));
    }
    let (session, cwd) = main_thread(&metas[0]["payload"])?;
    let (messages, typed) = conversation(&rows)?;
    Ok(Rollout {
        session,
        cwd: cwd.to_owned(),
        typed,
        messages,
    })
}

/// The tail has no session metadata of its own. Verify the opening record
/// separately and reuse the full parser's conversation and origin rules.
pub(super) fn tail_messages(
    header: &[u8],
    tail: &[u8],
    expected: &SessionId,
) -> Result<Vec<Message>, String> {
    let meta = rows(header)
        .next()
        .transpose()?
        .filter(|row| row["type"] == "session_meta")
        .ok_or("unsupported Codex transcript: expected opening session_meta")?;
    let (session, _) = main_thread(&meta["payload"])?;
    if &session != expected {
        return Err(String::from("Codex session_meta does not match session_id"));
    }
    let rows: Vec<_> = rows(tail).collect::<Result<_, _>>()?;
    conversation(&rows).map(|(messages, _)| messages)
}

fn rows(bytes: &[u8]) -> impl Iterator<Item = Result<Value, String>> {
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            serde_json::from_slice(line).map_err(|_| {
                String::from(
                    "unsupported Codex transcript: malformed JSONL; \
                 retry after the host finishes writing",
                )
            })
        })
}

fn main_thread(meta: &Value) -> Result<(SessionId, &str), String> {
    // Codex Desktop tabs another thread opened through `create_thread` carry
    // `agent_created_thread`; they are interactive, and the per-content host
    // user provenance in `conversation` still decides what counts as typed.
    if !matches!(
        (meta["source"].as_str(), meta["thread_source"].as_str()),
        (Some("vscode"), Some("user" | "agent_created_thread")) | (Some("cli"), Some("user"))
    ) {
        return Err(String::from(
            "Codex transcript is not a supported main user thread (subagent, automation or missing thread_source)",
        ));
    }
    let session = session_identity(meta)?;
    let cwd = meta["cwd"]
        .as_str()
        .ok_or("Codex session_meta has no cwd")?;
    Ok((session, cwd))
}

fn is_formation_queue_wake(text: &str) -> bool {
    text.trim() == FORMATION_QUEUE_WAKE
}

fn conversation(rows: &[Value]) -> Result<(Vec<Message>, Vec<TypedTurn>), String> {
    let mut messages = Vec::new();
    let mut typed = Vec::new();
    let mut ids = BTreeSet::new();
    for row in rows {
        if row["type"] != "response_item" {
            continue;
        }
        let item = &row["payload"];
        if item["type"] != "message" {
            continue;
        }
        let Some(content) = item["content"].as_array() else {
            continue;
        };
        let at = row["timestamp"]
            .as_str()
            .and_then(|text| OffsetDateTime::parse(text, &Rfc3339).ok())
            .ok_or("Codex message has no valid timestamp")?;
        let role = match item["role"].as_str() {
            Some("user") => Speaker::User,
            Some("assistant") => Speaker::Assistant,
            _ => continue,
        };
        let mut turn = None;
        let blocks: Vec<String> = if role == Speaker::User {
            let metadata = &item["internal_chat_message_metadata_passthrough"];
            let (Some(kinds), Some(origins), Some(turn_id)) = (
                metadata["content_item_kinds"].as_array(),
                metadata["content_item_metadata"].as_array(),
                metadata["turn_id"].as_str().filter(|text| !text.is_empty()),
            ) else {
                continue;
            };
            if kinds.len() != content.len() || origins.len() != content.len() {
                continue;
            }
            turn = Some(turn_id.to_owned());
            let composer = metadata["turn_trigger"] == "composer";
            content
                .iter()
                .zip(kinds)
                .zip(origins)
                .filter_map(|((block, kind), origin)| {
                    (kind == "user.text"
                        && origin["provenance"]["type"] == "user"
                        && block["type"] == "input_text")
                        .then(|| {
                            block["text"]
                                .as_str()
                                .filter(|text| composer || !is_formation_queue_wake(text))
                                .map(str::to_owned)
                        })
                        .flatten()
                })
                .collect()
        } else {
            content
                .iter()
                .filter(|body| body["type"] == "output_text")
                .filter_map(|body| body["text"].as_str().map(str::to_owned))
                .collect()
        };
        if blocks.is_empty() {
            continue;
        }
        let uuid = item["id"]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "codex-{}",
                    scribe_store::digest::prompt_sha256(&row.to_string())
                )
            });
        if !ids.insert(uuid.clone()) {
            return Err(String::from("duplicate Codex message identity"));
        }
        let message = Message {
            uuid,
            role,
            at,
            blocks,
        };
        if let Some(turn_id) = turn {
            typed.push(TypedTurn {
                turn_id,
                message: message.clone(),
            });
        }
        messages.push(message);
    }
    Ok((messages, typed))
}
