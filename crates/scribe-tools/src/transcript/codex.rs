//! Fail-closed adapter for Codex desktop rollout messages. This is an
//! intentionally version-sensitive interface, not a stable Codex contract.
//! Host content metadata, rather than a role or hook payload claim, identifies
//! typed user text. Same-user file forgery remains outside this accident guard.

use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::io::{BufRead, Read};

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

/// What a streamed rollout read holds at once: one record, and the records it
/// keeps. Neither depends on the file's length.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    /// The longest record read, its newline excluded.
    pub(super) record: u64,
    /// The most bytes the kept records, newlines included, may take.
    pub(super) kept: u64,
}

/// The `type` of a record and of its `payload`, read without building the
/// record: every other field is skipped and only syntax-checked.
#[derive(Deserialize)]
struct Head<'a> {
    #[serde(rename = "type", default, borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    payload: Option<PayloadHead<'a>>,
}

#[derive(Deserialize)]
struct PayloadHead<'a> {
    #[serde(rename = "type", default, borrow)]
    kind: Option<Cow<'a, str>>,
}

/// Whether a well-formed rollout explicitly identifies an excluded thread that
/// `expected` names: a `codex exec` run whose identity agrees, or a subagent
/// with that `id`, whose `session_id` may name its parent instead.
/// Unknown or missing metadata remains a provenance refusal.
#[must_use]
pub fn excluded_thread(bytes: &[u8], expected: &SessionId) -> bool {
    let Some(meta) = sole_meta(bytes) else {
        return false;
    };
    if is_subagent(&meta) {
        return id_field(&meta, "id").as_ref() == Some(expected)
            && (meta.get("session_id").is_none() || id_field(&meta, "session_id").is_some());
    }
    matches!(meta["source"].as_str(), Some("exec" | "codex_exec"))
        && session_identity(&meta).as_ref() == Ok(expected)
}

/// Whether a well-formed rollout is the subagent `own` whose `session_id`
/// names `parent`, the session a hook may report for it.
#[must_use]
pub fn is_subagent_of(bytes: &[u8], own: &SessionId, parent: &SessionId) -> bool {
    sole_meta(bytes).is_some_and(|meta| {
        is_subagent(&meta)
            && id_field(&meta, "id").as_ref() == Some(own)
            && id_field(&meta, "session_id").as_ref() == Some(parent)
    })
}

/// The payload of a well-formed rollout's one `session_meta`.
fn sole_meta(bytes: &[u8]) -> Option<Value> {
    let rows: Vec<Value> = rows(bytes).collect::<Result<_, _>>().ok()?;
    let mut metas = rows
        .into_iter()
        .filter(|row| row["type"] == "session_meta")
        .map(|mut row| row["payload"].take());
    let meta = metas.next()?;
    metas.next().is_none().then_some(meta)
}

fn is_subagent(meta: &Value) -> bool {
    meta["source"]
        .as_object()
        .is_some_and(|source| source.contains_key("subagent"))
}

fn id_field(meta: &Value, field: &str) -> Option<SessionId> {
    meta[field].as_str()?.parse().ok()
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

/// Whether [`parse`], [`excluded_thread`] and [`is_subagent_of`] read a record
/// of these types: the session metadata and the conversation messages. Tool
/// calls, their output, reasoning and event mirrors are read by none of them.
fn is_read(kind: Option<&str>, payload: Option<&str>) -> bool {
    match kind {
        Some("session_meta") => true,
        Some("response_item") => payload == Some("message"),
        _ => false,
    }
}

/// Stream a rollout record by record and keep the records [`parse`] reads
/// (session metadata and messages), unchanged and in file order, so the kept
/// bytes parse to the same [`Rollout`] as the whole file; each kept record
/// ends in a newline. Memory holds one record and the kept records, each
/// within `bounds`, whatever the file's length.
///
/// Every complete record must be JSON, as [`parse`] requires. A final record
/// with no newline that is not JSON is one the host is still writing: the
/// read stops before it, so a later read takes it whole. A record longer
/// than `bounds.record`, or kept records past `bounds.kept`, refuse the read
/// rather than drop what they hold.
///
/// # Errors
///
/// [`std::io::ErrorKind::InvalidInput`] with the reason for a malformed or
/// oversized record or too much conversation; otherwise the reader's error.
pub(super) fn conversation_records<R: BufRead>(
    mut reader: R,
    bounds: Bounds,
) -> std::io::Result<Vec<u8>> {
    let refuse = |why: String| std::io::Error::new(std::io::ErrorKind::InvalidInput, why);
    let mut kept = Vec::new();
    let mut line = Vec::new();
    let mut through = 0u64;
    loop {
        line.clear();
        let read = reader
            .by_ref()
            .take(bounds.record.saturating_add(1))
            .read_until(b'\n', &mut line)?;
        if read == 0 {
            break;
        }
        let terminated = line.last() == Some(&b'\n');
        let record = if terminated {
            &line[..line.len() - 1]
        } else {
            &line[..]
        };
        if u64::try_from(record.len()).unwrap_or(u64::MAX) > bounds.record {
            return Err(refuse(format!(
                "Codex transcript record at byte {through} exceeds {}; nothing after it is read",
                size(bounds.record)
            )));
        }
        if !record.is_empty() {
            let keep = match serde_json::from_slice::<Head<'_>>(record) {
                Ok(head) => {
                    let keep = is_read(
                        head.kind.as_deref(),
                        head.payload
                            .as_ref()
                            .and_then(|payload| payload.kind.as_deref()),
                    );
                    // `Head` skips every other field without decoding it,
                    // so a record it classifies can still be one `parse`
                    // refuses (invalid UTF-8 or an unpaired surrogate in a
                    // skipped field). Judge each record as `parse` judges it.
                    if serde_json::from_slice::<Value>(record).is_err() {
                        None
                    } else {
                        Some(keep)
                    }
                }
                // A shape the head does not take (a duplicate key, a
                // non-string type) is judged as `parse` judges it.
                Err(_) => serde_json::from_slice::<Value>(record)
                    .ok()
                    .map(|row| is_read(row["type"].as_str(), row["payload"]["type"].as_str())),
            };
            match keep {
                Some(true) => {
                    let len = u64::try_from(kept.len() + record.len() + 1).unwrap_or(u64::MAX);
                    if len > bounds.kept {
                        return Err(refuse(format!(
                            "Codex transcript conversation exceeds {}",
                            size(bounds.kept)
                        )));
                    }
                    kept.extend_from_slice(record);
                    kept.push(b'\n');
                }
                Some(false) => {}
                None if terminated => return Err(refuse(malformed())),
                None => break,
            }
        }
        through = through.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
    }
    Ok(kept)
}

fn size(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} bytes")
    }
}

fn malformed() -> String {
    String::from(
        "unsupported Codex transcript: malformed JSONL; \
         retry after the host finishes writing",
    )
}

fn rows(bytes: &[u8]) -> impl Iterator<Item = Result<Value, String>> {
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).map_err(|_| malformed()))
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

/// The id of the message a `response_item` row holds: the provider's, or one
/// derived from the whole row.
pub(super) fn message_id(row: &Value) -> String {
    row["payload"]["id"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "codex-{}",
                scribe_store::digest::prompt_sha256(&row.to_string())
            )
        })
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
            .and_then(super::timestamp::timestamp)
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
        let uuid = message_id(row);
        if !ids.insert(uuid.clone()) {
            return Err(String::from("duplicate Codex message identity"));
        }
        let message = Message {
            uuid,
            role,
            at,
            blocks,
            provider: scribe_store::Provider::Codex,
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
