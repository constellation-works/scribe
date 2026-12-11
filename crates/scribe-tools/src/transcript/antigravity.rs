//! Antigravity conversation logs. The checked path supplies conversation
//! identity, while the log's source, type and request envelope supply the
//! provenance of each human turn.

use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{DiscoverError, Discovered, Message, Scope, Unreadable, open_checked};
use crate::{SessionId, Speaker, fs};

const REQUEST: &str = "USER_REQUEST";

const WRAPPERS: [&str; 4] = [
    REQUEST,
    "ADDITIONAL_METADATA",
    "USER_SETTINGS_CHANGE",
    "SKILL",
];

/// The log names Antigravity writes under `.system_generated/logs`, most
/// preferred first. Both hold the same row schema.
const LOG_NAMES: [&str; 2] = ["transcript.jsonl", "transcript_full.jsonl"];

#[derive(Deserialize)]
struct Row {
    step_index: u64,
    source: String,
    #[serde(rename = "type")]
    kind: String,
    created_at: String,
    #[serde(default)]
    content: Value,
}

fn path_named(root: &Path, session: &SessionId, name: &str) -> PathBuf {
    root.join("brain")
        .join(session.as_str())
        .join(".system_generated/logs")
        .join(name)
}

/// The canonical log of a conversation: `transcript.jsonl` when present,
/// else `transcript_full.jsonl` when present, else the preferred name.
fn path_for(root: &Path, session: &SessionId) -> PathBuf {
    let preferred = path_named(root, session, LOG_NAMES[0]);
    let fallback = path_named(root, session, LOG_NAMES[1]);
    if fs::symlink_metadata(&preferred).is_err() && fs::symlink_metadata(&fallback).is_ok() {
        return fallback;
    }
    preferred
}

pub(super) fn session_for(root: &Path, path: &Path) -> Option<SessionId> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return None;
    }
    let mut parts = path.strip_prefix(root).ok()?.components();
    if parts.next()?.as_os_str() != "brain" {
        return None;
    }
    let session: SessionId = parts.next()?.as_os_str().to_str()?.parse().ok()?;
    LOG_NAMES
        .iter()
        .any(|name| path == path_named(root, &session, name))
        .then_some(session)
}

pub(super) fn discover(
    root: &Path,
    scope: &Scope<'_>,
    only: Option<&SessionId>,
) -> Result<Discovered, DiscoverError> {
    let mut found = Discovered::default();
    if let Some(id) = only {
        inspect(scope, root, &mut found, id.clone())?;
        return Ok(found);
    }
    let brain = Path::new("brain");
    let read_error = |source| DiscoverError::Read {
        what: root.join(brain).display().to_string(),
        source,
    };
    let names = match fs::read_dir_beneath(root, brain) {
        Ok(names) => names,
        Err(source) if source.kind() == ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(read_error(error)),
    };
    for (index, name) in names.enumerate() {
        if index >= 100_000 {
            return Err(DiscoverError::Refused(String::from(
                "Antigravity transcript discovery exceeds 100000 brain entries",
            )));
        }
        let name = name.map_err(read_error)?;
        if let Some(session) = name.to_str().and_then(|name| name.parse().ok()) {
            inspect(scope, root, &mut found, session)?;
        }
    }
    Ok(found)
}

fn inspect(
    scope: &Scope<'_>,
    root: &Path,
    found: &mut Discovered,
    id: SessionId,
) -> Result<(), DiscoverError> {
    let path = path_for(root, &id);
    match open_checked(scope, &path, &id) {
        Ok(Some(_)) => found.files.push((id, path)),
        Err(Unreadable::Refused(_)) => found.refused.push((id, path)),
        Ok(None) => {}
        Err(Unreadable::Io(source)) => {
            return Err(DiscoverError::Read {
                what: path.display().to_string(),
                source,
            });
        }
    }
    Ok(())
}

/// Parse a log in file order. Only host-attributed typed inputs and planner
/// responses are conversation. All rows must be valid JSON objects.
///
/// # Errors
///
/// A malformed row or duplicate message identity makes the log unreadable.
pub fn parse(bytes: &[u8]) -> Result<Vec<Message>, String> {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut messages = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, line) in bytes.split(|&byte| byte == b'\n').enumerate() {
        let bad = |why| format!("Antigravity transcript line {}: {why}", index + 1);
        if line.trim_ascii_start().first() != Some(&b'{') {
            return Err(bad("malformed JSONL (expected an object)"));
        }
        let row: Row = serde_json::from_slice(line)
            .map_err(|_| bad("malformed JSONL or missing step metadata"))?;
        let (role, text) = match (row.source.as_str(), row.kind.as_str()) {
            ("USER_EXPLICIT", "USER_INPUT") => (
                Speaker::User,
                row.content
                    .as_str()
                    .ok_or_else(|| bad("user input has no text content"))
                    .map(user_request)?,
            ),
            ("MODEL", "PLANNER_RESPONSE") if row.content.is_null() => continue,
            ("MODEL", "PLANNER_RESPONSE") => (
                Speaker::Assistant,
                Some(
                    row.content
                        .as_str()
                        .ok_or_else(|| bad("planner response content is not text"))?
                        .to_owned(),
                ),
            ),
            _ => continue,
        };
        let Some(text) = text.filter(|text| !text.trim().is_empty()) else {
            continue;
        };
        let at = OffsetDateTime::parse(&row.created_at, &Rfc3339)
            .map_err(|_| bad("message has no valid timestamp"))?;
        if !seen.insert(row.step_index) {
            return Err(bad("duplicate message step index"));
        }
        messages.push(Message {
            uuid: format!("antigravity-{}", row.step_index),
            role,
            at,
            blocks: vec![text],
        });
    }
    Ok(messages)
}

/// Collect text from one top-level request. Track recognized wrappers even
/// outside it so a request nested inside injected metadata never gains
/// provenance. Unbalanced or repeated top-level requests confer no authority.
fn user_request(content: &str) -> Option<String> {
    let mut wrappers = Vec::new();
    let mut request: Option<String> = None;
    let mut text_start = 0;
    for (at, _) in content.match_indices('<') {
        let tag = &content[at + 1..];
        let closing = tag.starts_with('/');
        let tag = tag.strip_prefix('/').unwrap_or(tag);
        let Some((name, suffix)) = WRAPPERS.iter().find_map(|&name| {
            let suffix = tag.strip_prefix(name)?;
            suffix
                .starts_with(|ch: char| ch == '>' || ch == '/' || ch.is_ascii_whitespace())
                .then_some((name, suffix))
        }) else {
            continue;
        };
        // Only the known literal tags can authorize any part of a request.
        // A variant or incomplete delimiter leaves the row unproven.
        if !suffix.starts_with('>') {
            return None;
        }
        if wrappers.as_slice() == [REQUEST] {
            request.as_mut()?.push_str(&content[text_start..at]);
        }
        if closing {
            if wrappers.pop() != Some(name) {
                return None;
            }
        } else {
            if name == REQUEST && wrappers.is_empty() && request.replace(String::new()).is_some() {
                return None;
            }
            wrappers.push(name);
        }
        text_start = at + name.len() + if closing { 3 } else { 2 };
    }
    wrappers.is_empty().then_some(request).flatten()
}
