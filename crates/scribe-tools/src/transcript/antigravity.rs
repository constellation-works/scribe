//! Antigravity conversation logs. The checked path supplies conversation
//! identity, while the log's source, type and request envelope supply the
//! provenance of each human turn.

use scribe_store::Provider;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

use super::{
    ANTIGRAVITY_TOO_LARGE, DiscoverError, Discovered, MAX_CHECKED_BYTES, Message, Scope,
    Unreadable, open_checked,
};
use crate::{SessionId, Speaker, fs};

const REQUEST: &str = "USER_REQUEST";

const WRAPPERS: [&str; 4] = [
    REQUEST,
    "ADDITIONAL_METADATA",
    "USER_SETTINGS_CHANGE",
    "SKILL",
];

/// The log names Antigravity writes under `.system_generated/logs`, most
/// preferred first. Both hold the same rows; only the plain log shortens the
/// long ones ([`SHORTENED`]).
const LOG_NAMES: [&str; 2] = ["transcript_full.jsonl", "transcript.jsonl"];

/// What a name in a row's `truncated_fields` holds when its content was cut.
const SHORTENED: &str = "content";

/// A lifecycle hook's checked log and the file it came from.
pub struct HookLog {
    /// The checked path, including any substitution for an oversized full log.
    pub path: PathBuf,
    /// The turns read from the same file handle that passed the checks.
    pub log: Log,
}

/// What a log holds, in file order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log {
    /// The messages that count.
    pub messages: Vec<Message>,
    /// The typed inputs kept without standing.
    pub unproven: Vec<Unproven>,
}

impl Log {
    /// Whether `kept` is the last text of its step kept without standing.
    #[must_use]
    pub fn closes_step(&self, kept: &Unproven) -> bool {
        self.unproven
            .iter()
            .rfind(|other| other.step == kept.step)
            .is_some_and(|last| last.id == kept.id)
    }

    /// Every typed input in file order, with and without standing.
    #[must_use]
    pub fn inputs(&self) -> Vec<Input<'_>> {
        let mut kept = self.unproven.iter().peekable();
        let mut inputs = Vec::new();
        for (index, message) in self.messages.iter().enumerate() {
            while let Some(unproven) = kept.next_if(|unproven| unproven.before <= index) {
                inputs.push(Input::Unproven(unproven));
            }
            if message.role == Speaker::User {
                inputs.push(Input::Typed(message));
            }
        }
        inputs.extend(kept.map(Input::Unproven));
        inputs
    }
}

/// A typed input that is kept and is no proof of what the user typed, so it
/// is no [`Message`]: it is repeated, shortened or both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unproven {
    /// Whether its step number stands on more than one row.
    pub repeated: bool,
    /// Whether the log holds its text cut, so that what was left out is not
    /// known.
    pub shortened: bool,
    /// Its step number.
    pub step: u64,
    /// Its id: the step's own for the step's first text.
    pub id: String,
    /// When the row was written.
    pub at: OffsetDateTime,
    /// The text of its request.
    pub text: String,
    /// How many messages of the log stand before it.
    pub before: usize,
}

/// One typed input of a log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input<'a> {
    /// One that counts as typed by the user.
    Typed(&'a Message),
    /// One kept without standing.
    Unproven(&'a Unproven),
}

impl Input<'_> {
    /// Its id.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Typed(message) => &message.uuid,
            Self::Unproven(kept) => &kept.id,
        }
    }

    /// The text of its request.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::Typed(message) => message.text(),
            Self::Unproven(kept) => kept.text.clone(),
        }
    }
}

#[derive(Deserialize)]
struct Row {
    step_index: u64,
    source: String,
    #[serde(rename = "type")]
    kind: String,
    created_at: String,
    #[serde(default)]
    content: Value,
    #[serde(default)]
    truncated_fields: Value,
}

/// Whether a row's `truncated_fields` may say its content was cut. Antigravity
/// writes a list of field names. An absent field deserializes to `null`, so
/// omitted and explicit `null` alike leave the row whole. A list does too
/// when every item is a field name that nowhere says `content` (in any
/// case), the empty list included: such a list does not remove a typed
/// input's standing. Any item that names `content`, any item that is not a
/// name, or any other shape is taken for a cut, and a typed input so cut
/// has no standing.
fn is_shortened(fields: &Value) -> bool {
    match fields {
        Value::Null => false,
        Value::Array(names) => names.iter().any(|name| {
            name.as_str()
                .is_none_or(|name| name.to_ascii_lowercase().contains(SHORTENED))
        }),
        Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Object(_) => true,
    }
}

/// The bytes of `file`, or `None` when they pass the bound. The bound is
/// applied to the read, so it holds even when the log grows after the initial
/// metadata read.
pub(super) fn bounded_bytes(file: fs::File) -> std::io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    file.take(MAX_CHECKED_BYTES + 1).read_to_end(&mut bytes)?;
    let within = u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= MAX_CHECKED_BYTES;
    Ok(within.then_some(bytes))
}

/// Select the same checked file for startup, prompt and stop. Only the
/// size of a verified full log, at its metadata check or during its read, can
/// select the plain log beside it.
///
/// # Errors
///
/// Refuses a failed provenance check, malformed log or oversized file
/// without a usable sibling. A missing named log returns `Ok(None)`.
pub fn read_hook(
    roots: Vec<&Path>,
    path: &Path,
    session: &SessionId,
) -> Result<Option<HookLog>, Unreadable> {
    read_hook_after_check(roots, path, session, || {})
}

/// [`read_hook`], with `after_check` run between the named log's checks and
/// its read.
pub(super) fn read_hook_after_check(
    roots: Vec<&Path>,
    path: &Path,
    session: &SessionId,
    after_check: impl FnOnce(),
) -> Result<Option<HookLog>, Unreadable> {
    let scope = Scope::new(roots, Provider::Antigravity);
    let too_large = || Unreadable::Refused(String::from(ANTIGRAVITY_TOO_LARGE));
    let Some((file, meta)) = open_checked(&scope, path, session)? else {
        return Ok(None);
    };
    after_check();
    let named = if meta.len() > MAX_CHECKED_BYTES {
        None
    } else {
        bounded_bytes(file).map_err(Unreadable::Io)?
    };
    let (path, bytes) = if let Some(bytes) = named {
        (path.to_owned(), bytes)
    } else {
        if path.file_name().and_then(|name| name.to_str()) != Some("transcript_full.jsonl") {
            return Err(too_large());
        }
        let sibling = path.with_file_name("transcript.jsonl");
        let (plain, _) = open_checked(&scope, &sibling, session)?.ok_or_else(too_large)?;
        let bytes = bounded_bytes(plain)
            .map_err(Unreadable::Io)?
            .ok_or_else(too_large)?;
        (sibling, bytes)
    };
    Ok(Some(HookLog {
        path,
        log: read(&bytes).map_err(Unreadable::Refused)?,
    }))
}

fn path_named(root: &Path, session: &SessionId, name: &str) -> PathBuf {
    root.join("brain")
        .join(session.as_str())
        .join(".system_generated/logs")
        .join(name)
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
    // A log past the bound is refused by every read, so another one within
    // it is named instead. A log that fails a check is never passed over.
    let mut oversize = None;
    for name in LOG_NAMES {
        let path = path_named(root, &id, name);
        match open_checked(scope, &path, &id) {
            Ok(Some((_, meta))) if meta.len() > MAX_CHECKED_BYTES => {
                oversize.get_or_insert(path);
            }
            Ok(Some(_)) => {
                found.files.push((id, path));
                return Ok(());
            }
            Err(Unreadable::Refused(_)) => {
                found.refused.push((id, path));
                return Ok(());
            }
            Ok(None) => continue,
            Err(Unreadable::Io(source)) => {
                return Err(DiscoverError::Read {
                    what: path.display().to_string(),
                    source,
                });
            }
        }
    }
    found.files.extend(oversize.map(|path| (id, path)));
    Ok(())
}

/// Read a log in file order. Only host-attributed typed inputs and planner
/// responses are conversation. All rows must be valid JSON objects.
///
/// A step number identifies one row. A typed input whose step number stands
/// on more than one row, whatever the other row's source and type, is kept
/// without standing ([`Log::unproven`]) and is never among the messages.
/// The first text of a step keeps the step's id and a later one gets an id
/// of its own, so both stay the same as the log grows. A typed input whose
/// row says its content was cut is kept without standing too.
///
/// # Errors
///
/// A malformed row makes the log unreadable.
pub fn read(bytes: &[u8]) -> Result<Log, String> {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if bytes.is_empty() {
        return Ok(Log::default());
    }
    let mut rows: BTreeMap<u64, usize> = BTreeMap::new();
    let mut texts = Vec::new();
    for (index, line) in bytes.split(|&byte| byte == b'\n').enumerate() {
        let bad = |why| format!("Antigravity transcript line {}: {why}", index + 1);
        if line.trim_ascii_start().first() != Some(&b'{') {
            return Err(bad("malformed JSONL (expected an object)"));
        }
        let row: Row = serde_json::from_slice(line)
            .map_err(|_| bad("malformed JSONL or missing step metadata"))?;
        *rows.entry(row.step_index).or_default() += 1;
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
        let at = super::timestamp::timestamp(&row.created_at)
            .ok_or_else(|| bad("message has no valid timestamp"))?;
        let shortened = is_shortened(&row.truncated_fields);
        texts.push((row.step_index, role, at, text, shortened));
    }
    let mut log = Log::default();
    let mut held: BTreeMap<u64, usize> = BTreeMap::new();
    for (step, role, at, text, shortened) in texts {
        let nth = held.entry(step).or_default();
        *nth += 1;
        let id = text_id(step, *nth);
        let repeated = rows[&step] > 1;
        if role == Speaker::User && (repeated || shortened) {
            log.unproven.push(Unproven {
                repeated,
                shortened,
                step,
                id,
                at,
                text,
                before: log.messages.len(),
            });
        } else {
            log.messages.push(Message {
                uuid: id,
                role,
                at,
                blocks: vec![text],
                provider: Provider::Antigravity,
            });
        }
    }
    Ok(log)
}

/// The messages of a log that count, in file order ([`read`]).
///
/// # Errors
///
/// A malformed row makes the log unreadable.
pub fn parse(bytes: &[u8]) -> Result<Vec<Message>, String> {
    read(bytes).map(|log| log.messages)
}

/// How many messages stand before the text that `bytes` keeps without
/// standing under `id`, if it keeps one.
pub(super) fn before_unproven(bytes: &[u8], id: &str) -> Option<usize> {
    let log = read(bytes).ok()?;
    log.unproven
        .iter()
        .find(|kept| kept.id == id)
        .map(|kept| kept.before)
}

/// The id of the message a step holds.
pub(super) fn message_id(step_index: u64) -> String {
    format!("antigravity-{step_index}")
}

/// The id of the `nth` text of a step, counted from one in file order.
fn text_id(step_index: u64, nth: usize) -> String {
    match nth {
        1 => message_id(step_index),
        _ => format!("antigravity-{step_index}-{nth}"),
    }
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
