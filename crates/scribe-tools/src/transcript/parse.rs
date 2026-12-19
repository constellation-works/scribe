//! Claude Code transcripts: the session's JSONL file, read into typed
//! messages (docs/design/0-scribe/2_design.md §2).
//!
//! Each line of a transcript is one JSON object. The lines this module keeps
//! are `type: "user"` and `type: "assistant"` with a `uuid`, a `timestamp`
//! and a `message` whose `content` is a string or a list of blocks. Only text
//! is kept: tool calls, tool results, thinking and images are dropped, and a
//! line left with no text (a tool result) is not a message. Sidechain lines
//! (a subagent's) and meta lines (`isMeta`, the harness's own) are not the
//! conversation and are dropped too. Every user line, a slash command's args
//! and a queued message Daniel typed mid-turn included, is kept only when
//! the origin guard passes it (§4.1). A line that does not parse, or has a
//! shape this build does not know, is skipped: the file is Claude Code's,
//! and a new line type must not break capture. A uuid names one message:
//! Claude Code rewrites earlier lines into the file again (with their uuid,
//! timestamp and text) when a session is resumed, so a line whose uuid an
//! earlier line already used is a replay and only its first copy is kept.
//!
//! Bytes in, messages out: no I/O (STD-02 R5). A survey of the same bytes
//! counts Daniel's turns the way a pass does, for `transcript list`.

use serde::Deserialize;
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::borrow::Cow;
use std::fmt;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::control;
use crate::entry::Speaker;
use crate::marker::{PasteTag, next_paste_tag};
use crate::origin;

pub use crate::marker::slash_command_args;

/// How far `first_prompt` and each preview turn are cut, in characters.
pub const PROMPT_CHARS: usize = 300;

/// Turns `transcript show` returns.
pub const FIRST_TURNS: usize = 5;

/// A transcript whose last message is at least this old has ended.
pub const ENDED_AFTER: time::Duration = time::Duration::hours(24);

/// User turns Claude Code writes itself, not Daniel. A turn whose text
/// starts with one of these tags is dropped, the same rule a pass uses,
/// except a slash command's args ([`slash_command_args`]).
const SYNTHETIC: &[&str] = &[
    "<task-notification>",
    "<command-name>",
    "<command-message>",
    "<command-args>",
    "<local-command-stdout>",
    "<local-command-stderr>",
    "<local-command-caveat>",
    "<system-reminder>",
    "<bash-input>",
    "<bash-stdout>",
    "<bash-stderr>",
    "<user-prompt-submit-hook>",
];

/// Blocks the harness puts before Daniel's typed words in his own turn: the
/// page he is viewing, his editor selection or open file, and a reminder. On
/// a line claimed plainly as his, a leading run of them is cut from the turn
/// before the origin guard reads it, and none of their text is his.
const CONTEXT_BLOCKS: &[&str] = &[
    "artifact-view-context",
    "ide_selection",
    "ide_opened_file",
    "system-reminder",
];

/// One message of the conversation.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Message {
    /// The line's `uuid`.
    pub uuid: String,
    /// Whose words they are.
    pub role: Speaker,
    /// When the line was written.
    pub at: OffsetDateTime,
    /// Its text blocks, in order: one for a string `content`.
    pub blocks: Vec<String>,
}

impl Message {
    /// The whole text, blocks joined by a blank line.
    #[must_use]
    pub fn text(&self) -> String {
        self.blocks.join("\n\n")
    }
}

/// The distinct predecessors named in the opening desktop transcript metadata,
/// by edge kind.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Predecessors {
    /// `via: clear` ids: the same interactive session, continued after a clear.
    pub clear: Vec<crate::SessionId>,
    /// `via: launch` ids: the session that started this one.
    pub launch: Vec<crate::SessionId>,
}

struct Analysis {
    messages: Vec<Message>,
    /// Uuids of refused user lines, first copies only, in file order.
    refused: Vec<String>,
    line_indices: Option<Vec<usize>>,
    cwd: Option<String>,
}

/// An `attachment` line, read only for the kind this module keeps: a message
/// Daniel typed while the agent was busy (`queued_command`).
#[derive(Deserialize)]
struct RawQueued<'a> {
    #[serde(rename = "isSidechain", default)]
    is_sidechain: LooseBool,
    #[serde(rename = "isMeta", default)]
    is_meta: LooseBool,
    #[serde(default, borrow)]
    uuid: MaybeStr<'a>,
    #[serde(default, borrow)]
    timestamp: MaybeStr<'a>,
    #[serde(default, borrow)]
    attachment: Option<RawAttachment<'a>>,
}

#[derive(Deserialize)]
struct RawAttachment<'a> {
    #[serde(rename = "type", default, borrow)]
    kind: MaybeStr<'a>,
    #[serde(default, borrow)]
    prompt: MaybeStr<'a>,
    #[serde(rename = "humanTurn", default)]
    human_turn: LooseBool,
    #[serde(rename = "isMeta", default)]
    is_meta: LooseBool,
    #[serde(default)]
    origin: Option<serde_json::Value>,
}

/// One of Daniel's turns: the words he typed, and the blocks he pasted
/// into it, kept apart for the session record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserTurn {
    /// Words he typed, pasted blocks removed.
    pub own: String,
    /// Contiguous typed spans separated by removed pasted blocks,
    /// non-whitespace-only spans in order.
    pub own_segments: Vec<String>,
    /// Pasted blocks, in order, trimmed and without the tags.
    pub pasted: Vec<String>,
    /// The whole turn as he sent it, pasted blocks in place without their
    /// tags, outer blank lines removed with indentation kept. Text he
    /// pastes is his: an instruction check reads this.
    pub said: String,
}

impl UserTurn {
    /// His own words when he typed any, otherwise the pasted text, on one
    /// line and cut to [`PROMPT_CHARS`].
    #[must_use]
    pub fn prompt(&self) -> String {
        let source = if self.own.is_empty() {
            self.pasted.join(" ")
        } else {
            self.own.clone()
        };
        flatten_cut(&source, PROMPT_CHARS)
    }
}

/// A model-free reading of a transcript (docs/design/0-scribe/2_design.md §5.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Survey {
    /// The first kept message, if the file has one.
    pub started: Option<OffsetDateTime>,
    /// The last kept message.
    pub ended: Option<OffsetDateTime>,
    /// The file's length.
    pub bytes: u64,
    /// Daniel's turns ([`user_turn`]).
    pub user_turns: u32,
    /// His first turn, cut to [`PROMPT_CHARS`]. Empty when he has none.
    pub first_prompt: String,
    /// His first [`FIRST_TURNS`] turns, each cut the same way.
    pub first_turns: Vec<String>,
}

/// A string field that is `None` when the JSON value is not a string; the
/// rest of the value is consumed without allocation.
#[derive(Default)]
struct MaybeStr<'a>(Option<Cow<'a, str>>);

impl MaybeStr<'_> {
    fn as_deref(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

impl<'de, 'a> Deserialize<'de> for MaybeStr<'a>
where
    'de: 'a,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct MaybeStrVisitor<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de, 'a> Visitor<'de> for MaybeStrVisitor<'a>
        where
            'de: 'a,
        {
            type Value = MaybeStr<'a>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a string or any other JSON value")
            }
            fn visit_borrowed_str<E>(self, value: &'de str) -> Result<Self::Value, E> {
                Ok(MaybeStr(Some(Cow::Borrowed(value))))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(MaybeStr(Some(Cow::Owned(value.to_owned()))))
            }
            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(MaybeStr(Some(Cow::Owned(value))))
            }
            fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E> {
                Ok(MaybeStr(None))
            }
            fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E> {
                Ok(MaybeStr(None))
            }
            fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E> {
                Ok(MaybeStr(None))
            }
            fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E> {
                Ok(MaybeStr(None))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(MaybeStr(None))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(MaybeStr(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(MaybeStr(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(MaybeStr(None))
            }
        }
        deserializer.deserialize_any(MaybeStrVisitor(std::marker::PhantomData))
    }
}

/// A boolean flag that is `false` when the JSON value is not a boolean.
#[derive(Clone, Copy, Default)]
struct LooseBool(bool);

impl<'de> Deserialize<'de> for LooseBool {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct LooseBoolVisitor;
        impl<'de> Visitor<'de> for LooseBoolVisitor {
            type Value = LooseBool;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a boolean or any other JSON value")
            }
            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(LooseBool(value))
            }
            fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E> {
                Ok(LooseBool(false))
            }
            fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E> {
                Ok(LooseBool(false))
            }
            fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E> {
                Ok(LooseBool(false))
            }
            fn visit_borrowed_str<E>(self, _value: &str) -> Result<Self::Value, E> {
                Ok(LooseBool(false))
            }
            fn visit_str<E>(self, _value: &str) -> Result<Self::Value, E> {
                Ok(LooseBool(false))
            }
            fn visit_string<E>(self, _value: String) -> Result<Self::Value, E> {
                Ok(LooseBool(false))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(LooseBool(false))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(LooseBool(false))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(LooseBool(false))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(LooseBool(false))
            }
        }
        deserializer.deserialize_any(LooseBoolVisitor)
    }
}

#[derive(Deserialize)]
struct RawLine<'a> {
    #[serde(rename = "type", default, borrow)]
    kind: MaybeStr<'a>,
    #[serde(default)]
    step_index: Option<IgnoredAny>,
    #[serde(default, borrow)]
    uuid: MaybeStr<'a>,
    #[serde(default, borrow)]
    timestamp: MaybeStr<'a>,
    #[serde(rename = "isSidechain", default)]
    is_sidechain: LooseBool,
    #[serde(rename = "isMeta", default)]
    is_meta: LooseBool,
    #[serde(rename = "isCompactSummary", default)]
    is_compact_summary: LooseBool,
    #[serde(default, borrow)]
    cwd: MaybeStr<'a>,
    #[serde(default, borrow)]
    message: Option<RawMessage<'a>>,
}

struct RawMessage<'a> {
    content: Option<RawContent<'a>>,
}

impl<'de, 'a> Deserialize<'de> for RawMessage<'a>
where
    'de: 'a,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RawMessageVisitor<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de, 'a> Visitor<'de> for RawMessageVisitor<'a>
        where
            'de: 'a,
        {
            type Value = RawMessage<'a>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a message object or any other JSON value")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut content = None;
                while let Some(key) = map.next_key::<Cow<'_, str>>()? {
                    if key.as_ref() == "content" {
                        content = Some(map.next_value::<RawContent<'a>>()?);
                    } else {
                        let _ = map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(RawMessage { content })
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(RawMessage { content: None })
            }
            fn visit_borrowed_str<E>(self, _value: &str) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
            fn visit_str<E>(self, _value: &str) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
            fn visit_string<E>(self, _value: String) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
            fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
            fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
            fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
            fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(RawMessage { content: None })
            }
        }
        deserializer.deserialize_any(RawMessageVisitor(std::marker::PhantomData))
    }
}

enum RawContent<'a> {
    Text(Cow<'a, str>),
    Blocks(Vec<RawBlock<'a>>),
    Other,
}

impl<'de, 'a> Deserialize<'de> for RawContent<'a>
where
    'de: 'a,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RawContentVisitor<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de, 'a> Visitor<'de> for RawContentVisitor<'a>
        where
            'de: 'a,
        {
            type Value = RawContent<'a>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("message content")
            }
            fn visit_borrowed_str<E>(self, value: &'de str) -> Result<Self::Value, E> {
                Ok(RawContent::Text(Cow::Borrowed(value)))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(RawContent::Text(Cow::Owned(value.to_owned())))
            }
            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(RawContent::Text(Cow::Owned(value)))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut blocks = Vec::new();
                while let Some(block) = seq.next_element::<RawBlock<'a>>()? {
                    blocks.push(block);
                }
                Ok(RawContent::Blocks(blocks))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(RawContent::Other)
            }
            fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E> {
                Ok(RawContent::Other)
            }
            fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E> {
                Ok(RawContent::Other)
            }
            fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E> {
                Ok(RawContent::Other)
            }
            fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E> {
                Ok(RawContent::Other)
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(RawContent::Other)
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(RawContent::Other)
            }
        }
        deserializer.deserialize_any(RawContentVisitor(std::marker::PhantomData))
    }
}

enum RawBlock<'a> {
    Text(Cow<'a, str>),
    Other,
}

impl<'de, 'a> Deserialize<'de> for RawBlock<'a>
where
    'de: 'a,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RawBlockVisitor<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de, 'a> Visitor<'de> for RawBlockVisitor<'a>
        where
            'de: 'a,
        {
            type Value = RawBlock<'a>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a content block or any other JSON value")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut kind: Option<Cow<'_, str>> = None;
                let mut text: Option<Cow<'_, str>> = None;
                while let Some(key) = map.next_key::<Cow<'_, str>>()? {
                    match key.as_ref() {
                        "type" => kind = map.next_value::<MaybeStr<'a>>()?.0,
                        "text" => text = map.next_value::<MaybeStr<'a>>()?.0,
                        _ => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                match (kind.as_deref(), text) {
                    (Some("text"), Some(value)) => Ok(RawBlock::Text(value)),
                    (Some("text"), None) => Ok(RawBlock::Other),
                    (Some(_), _) => Ok(RawBlock::Other),
                    (None, _) => Ok(RawBlock::Other),
                }
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(RawBlock::Other)
            }
            fn visit_borrowed_str<E>(self, _value: &str) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
            fn visit_str<E>(self, _value: &str) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
            fn visit_string<E>(self, _value: String) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
            fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
            fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
            fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
            fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(RawBlock::Other)
            }
        }
        deserializer.deserialize_any(RawBlockVisitor(std::marker::PhantomData))
    }
}

/// Distinct cleared sessions in the opening desktop transcript metadata.
/// A launch ancestor or a reference inside a conversation turn is never a parent.
#[must_use]
pub fn cleared_sessions(header: &[u8]) -> Vec<crate::SessionId> {
    predecessors(header).clear
}

/// Distinct clear and launch predecessors in the opening desktop transcript
/// metadata. Launch predecessors retain their first appearance order. Reads the
/// same rows as [`cleared_sessions`]; a reference inside a
/// conversation turn is never a predecessor.
#[must_use]
pub fn predecessors(header: &[u8]) -> Predecessors {
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "type")]
        kind: String,
        #[serde(default)]
        sessions: Vec<Ancestor>,
    }
    #[derive(Deserialize)]
    struct Ancestor {
        via: String,
        id: crate::SessionId,
    }
    let mut clear = std::collections::BTreeSet::new();
    let mut launch = Vec::new();
    for (index, line) in header.split(|byte| *byte == b'\n').enumerate() {
        if line.is_empty() {
            break;
        }
        let Ok(row) = serde_json::from_slice::<Row>(line) else {
            return Predecessors::default();
        };
        match row.kind.as_str() {
            "derived-from" => {
                for ancestor in row.sessions {
                    match ancestor.via.as_str() {
                        "clear" => clear.insert(ancestor.id),
                        "launch" => {
                            if !launch.contains(&ancestor.id) {
                                launch.push(ancestor.id);
                            }
                            true
                        }
                        _ => false,
                    };
                }
            }
            "user" | "assistant" | "system" => break,
            _ if index == 0 => {}
            _ => break,
        }
    }
    Predecessors {
        clear: clear.into_iter().collect(),
        launch,
    }
}

/// The messages of a transcript, in file order, each uuid once: a replayed
/// line keeps the position of its first copy.
#[must_use]
pub fn parse(bytes: &[u8]) -> Vec<Message> {
    analyze(bytes, false, true).messages
}

/// A Claude suffix does not have a provider prelude. The caller has already
/// checked its provider, so the first record cannot reinterpret the batch.
/// Also returns the uuids of the refused user lines in the batch, first
/// copies only: they are not messages, but group capture still needs their
/// verdict to survive into the next batch.
#[must_use]
pub fn parse_claude(bytes: &[u8]) -> (Vec<Message>, Vec<String>) {
    let analysis = analyze(bytes, false, false);
    (analysis.messages, analysis.refused)
}

/// Parse the messages and, for Claude transcripts, the zero-based source line
/// of each retained message. Codex rollouts have no Claude source-line map.
#[must_use]
pub fn parse_with_line_indices(bytes: &[u8]) -> (Vec<Message>, Option<Vec<usize>>) {
    let analysis = analyze(bytes, true, true);
    (analysis.messages, analysis.line_indices)
}

/// The working directory the transcript's first message was written in
/// (each line carries Claude Code's `cwd`), if any line names one.
#[must_use]
pub fn cwd(bytes: &[u8]) -> Option<String> {
    analyze(bytes, false, true).cwd
}

/// Survey and cwd from a single pass over `bytes`.
#[must_use]
pub fn survey_with_cwd(bytes: &[u8]) -> (Survey, Option<String>) {
    let analysis = analyze(bytes, false, true);
    (survey_from(&analysis.messages, bytes.len()), analysis.cwd)
}

/// One pass over `bytes`: non-Claude formats are detected from the first parseable line,
/// and Claude lines are deserialized into a typed borrowed view, so no
/// `serde_json::Value` DOM is built per line.
fn analyze(bytes: &[u8], with_line_indices: bool, detect_provider: bool) -> Analysis {
    let mut seen = std::collections::HashSet::new();
    let mut messages = Vec::new();
    let mut refused = Vec::new();
    let mut line_indices = with_line_indices.then(Vec::new);
    let mut cwd: Option<String> = None;
    let mut decided = !detect_provider;
    for (line_index, line) in bytes.split(|&byte| byte == b'\n').enumerate() {
        let raw = match serde_json::from_slice::<RawLine<'_>>(line) {
            Ok(raw) => raw,
            Err(_) => {
                if !decided && serde_json::from_slice::<IgnoredAny>(line).is_ok() {
                    decided = true;
                }
                continue;
            }
        };
        if !decided {
            decided = true;
            if raw.step_index.is_some() {
                return Analysis {
                    messages: super::antigravity::parse(bytes).unwrap_or_default(),
                    refused: Vec::new(),
                    line_indices: None,
                    cwd: None,
                };
            }
            if matches!(
                raw.kind.as_deref(),
                Some("session_meta" | "response_item" | "turn_context")
            ) {
                return match crate::codex::parse(bytes) {
                    Ok(rollout) => Analysis {
                        messages: rollout.messages,
                        refused: Vec::new(),
                        line_indices: None,
                        cwd: Some(rollout.cwd),
                    },
                    Err(_) => Analysis {
                        messages: Vec::new(),
                        refused: Vec::new(),
                        line_indices: None,
                        cwd: None,
                    },
                };
            }
        }
        let message = message_from(&raw).or_else(|| {
            (raw.kind.as_deref() == Some("attachment"))
                .then(|| queued_message(line))
                .flatten()
        });
        if let Some(message) = message {
            if cwd.is_none() {
                cwd = raw
                    .cwd
                    .as_deref()
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned);
            }
            // A user line the origin guard refuses is not conversation. Its
            // uuid is still used up, so a replay of it stays refused, and it is
            // reported so group capture keeps the verdict across batches.
            let mut message = message;
            let is_refused = refused_user_line(line, &raw, &mut message);
            if seen.insert(message.uuid.clone()) {
                if is_refused {
                    refused.push(message.uuid);
                } else {
                    messages.push(message);
                    if let Some(indices) = &mut line_indices {
                        indices.push(line_index);
                    }
                }
            }
        }
    }
    Analysis {
        messages,
        refused,
        line_indices,
        cwd,
    }
}

fn message_from(line: &RawLine<'_>) -> Option<Message> {
    let role = match line.kind.as_deref()? {
        "user" => Speaker::User,
        "assistant" => Speaker::Assistant,
        _ => return None,
    };
    if line.is_sidechain.0 || line.is_meta.0 {
        return None;
    }
    let uuid = line.uuid.as_deref()?.to_owned();
    let at = OffsetDateTime::parse(line.timestamp.as_deref()?, &Rfc3339).ok()?;
    let blocks = match line.message.as_ref()?.content.as_ref()? {
        RawContent::Text(text) => vec![text.clone().into_owned()],
        RawContent::Blocks(items) => items
            .iter()
            .filter_map(|block| match block {
                RawBlock::Text(text) => Some(text.clone().into_owned()),
                RawBlock::Other => None,
            })
            .collect(),
        RawContent::Other => return None,
    };
    (!blocks.is_empty()).then_some(Message {
        uuid,
        role,
        at,
        blocks,
    })
}

/// The message Daniel typed while the agent was busy, when `line` is a
/// `queued_command` attachment Claude Code marks as his: `humanTurn` true,
/// `origin.kind` `human`, and neither meta nor sidechain. Its words are the
/// attachment's `prompt`. Claude Code keeps no `user` line for it. The origin
/// guard still reads the line's claims before a check accepts the message.
#[must_use]
pub fn queued_message(line: &[u8]) -> Option<Message> {
    let queued: RawQueued<'_> = serde_json::from_slice(line).ok()?;
    let attachment = queued.attachment.as_ref()?;
    let human = attachment
        .origin
        .as_ref()
        .and_then(|origin| origin.get("kind"))
        .and_then(serde_json::Value::as_str)
        == Some("human");
    if attachment.kind.as_deref()? != "queued_command"
        || !attachment.human_turn.0
        || attachment.is_meta.0
        || queued.is_meta.0
        || queued.is_sidechain.0
        || !human
    {
        return None;
    }
    let uuid = queued.uuid.as_deref()?.to_owned();
    let at = OffsetDateTime::parse(queued.timestamp.as_deref()?, &Rfc3339).ok()?;
    let prompt = attachment.prompt.as_deref()?;
    Some(Message {
        uuid,
        role: Speaker::User,
        at,
        blocks: vec![prompt.to_owned()],
    })
}

/// Whether the origin guard (§4.1) refuses a user line. A line is refused
/// when an origin claim on it refuses it or Claude Code wrote it as a
/// compaction summary. Otherwise its words are judged as the instruction
/// check judges a prompt, after [`after_context`] removes the host's context
/// blocks (the rest replaces the message's text, so no block's contents count
/// as his): a slash command's args, a queued message's prompt, or else the
/// rest. A leading run of blocks is cut only on a line whose claims say
/// plainly that he typed it ([`origin::OriginClaims::explicitly_plain`]); on
/// any other line the blocks stay as opening markup. A line opening with a
/// synthetic tag is not judged by its words: [`user_turn`] drops it. Every
/// consumer of this parse (quotes, session passes, memory drafts, proposal
/// candidates) reads the same verdict.
fn refused_user_line(line: &[u8], raw: &RawLine<'_>, message: &mut Message) -> bool {
    if message.role != Speaker::User {
        return false;
    }
    let Some(claims) = origin::line_claims(line) else {
        return true;
    };
    if raw.is_compact_summary.0 || claims.claims_agent_originated() {
        return true;
    }
    let text = message.text();
    let words = after_context(&text, claims.explicitly_plain());
    if words.len() != text.len() {
        message.blocks = vec![words.to_owned()];
    }
    if let Some(args) = slash_command_args(words) {
        return origin::agent_originated(&[], args);
    }
    if raw.kind.as_deref() == Some("attachment") {
        return origin::agent_originated(&[], words);
    }
    if SYNTHETIC.iter().any(|tag| words.starts_with(tag)) {
        return false;
    }
    origin::agent_originated(&[], words)
}

/// `text`, trimmed at the start, with no host context left in it. With
/// `cut_leading`, its leading run of [`CONTEXT_BLOCKS`] is cut first. A block
/// is cut through the last closing tag of its name, since its contents (a
/// selection, a page) may hold that tag themselves: words of his after such a
/// tag are dropped rather than a block's text admitted. Where the cut could
/// have ended inside another block, the line has no words of his (empty): the
/// cut text holds another context block's tag. A run that repeats a block's
/// name around a different block ends that way too.
///
/// Text that still opens with a context block (one never closed, or any block
/// when nothing is cut) is returned as it is, so the opening markup refuses
/// the line. Otherwise any context tag left in it, opening or closing, leaves
/// no words of his: a block after his words is the host's, closed or not.
fn after_context(text: &str, cut_leading: bool) -> &str {
    let mut rest = text.trim_start();
    if cut_leading {
        'blocks: loop {
            for name in CONTEXT_BLOCKS {
                let Some(open) = opening(rest, name) else {
                    continue;
                };
                let close = format!("</{name}>");
                let Some(at) = open.rfind(&close) else {
                    continue;
                };
                let inside = &open[..at];
                if CONTEXT_BLOCKS
                    .iter()
                    .filter(|other| *other != name)
                    .any(|other| {
                        inside.contains(&format!("<{other}"))
                            || inside.contains(&format!("</{other}"))
                    })
                {
                    return "";
                }
                rest = open[at + close.len()..].trim_start();
                continue 'blocks;
            }
            break;
        }
    }
    if CONTEXT_BLOCKS
        .iter()
        .any(|name| opening(rest, name).is_some())
    {
        return rest;
    }
    let leftover = CONTEXT_BLOCKS
        .iter()
        .any(|name| rest.contains(&format!("<{name}")) || rest.contains(&format!("</{name}>")));
    if leftover { "" } else { rest }
}

/// The text after `<name` when `text` opens with that context block's tag.
fn opening<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.strip_prefix('<')
        .and_then(|tail| tail.strip_prefix(name))
        .filter(|open| open.starts_with(|ch: char| ch == '>' || ch.is_whitespace()))
}

/// Daniel's turn, or `None` when `message` is not one: an assistant line,
/// a synthetic tag, a `/scribe` control line, or a turn with no words. A
/// slash command he typed is his turn in its args ([`slash_command_args`]).
#[must_use]
pub fn user_turn(message: &Message) -> Option<UserTurn> {
    if message.role != Speaker::User {
        return None;
    }
    let text = message.text();
    let words = match slash_command_args(&text) {
        Some(args) => args,
        None => {
            let start = text.trim_start();
            if SYNTHETIC.iter().any(|tag| start.starts_with(tag)) || control::parse(&text).is_some()
            {
                return None;
            }
            text.as_str()
        }
    };
    let (own, own_segments, pasted) = split_pasted(words);
    (!own.is_empty() || !pasted.is_empty()).then(|| UserTurn {
        own,
        own_segments,
        pasted,
        said: unwrap_pasted(words),
    })
}

/// Daniel's turns, in transcript order.
#[must_use]
pub fn user_turns(messages: &[Message]) -> Vec<UserTurn> {
    messages.iter().filter_map(user_turn).collect()
}

/// The reply a typed turn answers: the message just before `uuid` in
/// `messages`, when that message is the assistant's and has text
/// (docs/design/portrait/2_design.md §1). `messages` is in the order
/// [`parse`] returns, which keeps the lines that are neither sidechain nor
/// meta, so a tool call and a tool result are not in it. A line whose text
/// is empty or only whitespace (`parse` keeps it, since it has a text block)
/// is no reply either. `None` when `uuid` is not there, is the first message,
/// follows another message of the user's, or follows such a blank reply. It
/// never looks further back than that one message. A user line the origin
/// guard refuses is not in `messages`, so a turn after one is read as
/// answering the assistant message before it.
#[must_use]
pub fn reply_before<'a>(messages: &'a [Message], uuid: &str) -> Option<&'a Message> {
    let at = messages.iter().position(|message| message.uuid == uuid)?;
    let before = at.checked_sub(1).and_then(|index| messages.get(index))?;
    let has_text = !before.text().trim().is_empty();
    (before.role == Speaker::Assistant && has_text).then_some(before)
}

/// Survey `bytes`. Times come from kept messages; turn counts use the pass's
/// rule for whose turn is whose.
#[must_use]
pub fn survey(bytes: &[u8]) -> Survey {
    survey_from(&parse(bytes), bytes.len())
}

fn survey_from(messages: &[Message], len: usize) -> Survey {
    let turns = user_turns(messages);
    let first_turns: Vec<String> = turns
        .iter()
        .take(FIRST_TURNS)
        .map(UserTurn::prompt)
        .collect();
    Survey {
        started: messages.first().map(|message| message.at),
        ended: messages.last().map(|message| message.at),
        bytes: u64::try_from(len).unwrap_or(u64::MAX),
        user_turns: u32::try_from(turns.len()).unwrap_or(u32::MAX),
        first_prompt: first_turns.first().cloned().unwrap_or_default(),
        first_turns,
    }
}

/// Whether `last` is at least [`ENDED_AFTER`] before `now`. A message in
/// the future has not ended.
#[must_use]
pub fn is_day_old(last: OffsetDateTime, now: OffsetDateTime) -> bool {
    (now - last).max(time::Duration::ZERO) >= ENDED_AFTER
}

/// Whitespace collapsed to single spaces, then cut to `limit` characters.
fn flatten_cut(text: &str, limit: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

/// A user turn's own words, contiguous non-pasted spans, and the blocks
/// pasted into it. An unclosed block runs to the end of the turn. Outer blank
/// lines are removed, but the indentation of the first and last content lines
/// is kept, so an indented `#scribe` example stays code for the marker check.
fn split_pasted(text: &str) -> (String, Vec<String>, Vec<String>) {
    let (own, own_segments, pasted) = split_pasted_raw(text);
    (
        trim_outer_blank_lines(&own).to_owned(),
        own_segments,
        pasted,
    )
}

/// Outer blank lines removed, keeping the indentation of the first and
/// last content lines. A global `trim()` would promote a leading indented
/// `#scribe` example in a paste to column 0 and mark the whole turn, while
/// [`crate::marker::marks`] excludes indented code.
fn trim_outer_blank_lines(text: &str) -> &str {
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        if line.trim().is_empty() {
            start += line.len();
        } else {
            break;
        }
    }
    text[start..].trim_end()
}

/// `text` with each `<pasted_content …>` opening tag and the
/// `</pasted_content …>` tag that closes its block cut away and the pasted
/// text left in place, with outer blank lines removed (indentation kept).
/// Any other text, a closing-looking literal with no block open included,
/// stays as typed.
fn unwrap_pasted(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    let mut inside = false;
    while let Some((kind, range)) = next_paste_tag(rest, inside) {
        out.push_str(&rest[..range.start]);
        rest = &rest[range.end..];
        inside = kind == PasteTag::Open;
        // The harness puts each tag on its own line: drop the line break it
        // leaves, so the pasted lines read as typed.
        if out.ends_with('\n') {
            rest = rest
                .strip_prefix("\r\n")
                .or_else(|| rest.strip_prefix('\n'))
                .unwrap_or(rest);
        }
    }
    out.push_str(rest);
    trim_outer_blank_lines(&out).to_owned()
}

/// [`split_pasted`] with the own words left untrimmed.
fn split_pasted_raw(text: &str) -> (String, Vec<String>, Vec<String>) {
    let mut own = String::new();
    let mut own_segments = Vec::new();
    let mut pasted = Vec::new();
    let mut rest = text;
    let push_own = |slice: &str, own: &mut String, segments: &mut Vec<String>| {
        own.push_str(slice);
        if !slice.trim().is_empty() {
            segments.push(slice.to_owned());
        }
    };
    while let Some((_, open)) = next_paste_tag(rest, false) {
        push_own(&rest[..open.start], &mut own, &mut own_segments);
        let body = &rest[open.end..];
        // A second opening tag inside the block is pasted text; the block
        // runs to the first closing tag, or to the end of the turn.
        let mut at = 0;
        let mut close = None;
        while let Some((kind, range)) = next_paste_tag(&body[at..], true) {
            if kind == PasteTag::Close {
                close = Some(at + range.start..at + range.end);
                break;
            }
            at += range.end;
        }
        match close {
            Some(close) => {
                pasted.push(body[..close.start].trim().to_owned());
                rest = &body[close.end..];
            }
            None => {
                pasted.push(body.trim().to_owned());
                rest = "";
            }
        }
    }
    push_own(rest, &mut own, &mut own_segments);
    pasted.retain(|pasted| !pasted.is_empty());
    (own, own_segments, pasted)
}
