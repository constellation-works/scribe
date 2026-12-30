//! A session pass's window: the transcript's messages as a pass reads them
//! ([`conversation`]) and the next consecutive messages after the record's
//! `scribed_through` within the configured limits ([`window_with_limits`]),
//! masked by the store's redactor before any limit cuts them.
//! They take messages and text and decide nothing about a record
//! (docs/design/0-scribe/specs/architecture.md); the session app's pass builds
//! its request from them.

use scribe_store::Redactor;
use scribe_store::entry::Speaker;

use crate::transcript::{Message, messages_through_record, user_turn};

/// The most characters of one message a prompt carries. A longer message is
/// cut and the cut is marked (STD-03 R15); the span the model returns is
/// still checked against the whole message.
pub const PROMPT_MESSAGE_CHARS: usize = 8_000;

/// The marker that ends a message cut to [`PROMPT_MESSAGE_CHARS`].
pub const CUT_MARK: &str = "[… cut]";

/// The default characters of message content in one window (2_design.md §5.3).
pub const WINDOW_CHARS: usize = 15_000;

/// The default number of messages in one window.
pub const WINDOW_MESSAGES: usize = 40;

/// One message of a session, as the session model reads it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PassMessage {
    /// The transcript message's uuid.
    pub uuid: String,
    /// Whose words they are.
    pub role: Speaker,
    /// The speaker's own words: for a user turn, without pasted blocks.
    pub text: String,
    /// Blocks the user pasted into the turn: their words are not his.
    pub pasted: Vec<String>,
}

impl PassMessage {
    /// How many characters the message weighs in the pass window.
    #[must_use]
    pub fn chars(&self) -> usize {
        self.text.chars().count()
            + self
                .pasted
                .iter()
                .map(|part| part.chars().count())
                .sum::<usize>()
    }
}

/// Bounds on each consecutive model window, configured under `[catalog]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowLimits {
    /// The most messages in one call.
    pub messages: std::num::NonZeroUsize,
    /// The most Unicode characters of message content in one call.
    pub chars: std::num::NonZeroUsize,
}

impl Default for WindowLimits {
    fn default() -> Self {
        Self {
            messages: std::num::NonZeroUsize::new(WINDOW_MESSAGES)
                .unwrap_or(std::num::NonZeroUsize::MIN),
            chars: std::num::NonZeroUsize::new(WINDOW_CHARS).unwrap_or(std::num::NonZeroUsize::MIN),
        }
    }
}

/// The messages one pass sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The messages after the last pass, oldest first.
    pub messages: Vec<PassMessage>,
    /// Kept for request compatibility; consecutive windows never drop messages.
    pub dropped: usize,
}

/// Why a transcript no longer says where the messages after a mark start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LostMark {
    /// No record carries the mark.
    Missing,
    /// Copies of it stand on both sides of a message.
    Ambiguous,
}

/// The session's messages as a pass reads them, in transcript order.
/// The user's turns are [`user_turn`].
#[must_use]
pub fn conversation(messages: &[Message]) -> Vec<PassMessage> {
    messages
        .iter()
        .filter_map(|message| match message.role {
            Speaker::Assistant => {
                let text = message.text().trim().to_owned();
                (!text.is_empty()).then(|| PassMessage {
                    uuid: message.uuid.clone(),
                    role: Speaker::Assistant,
                    text,
                    pasted: Vec::new(),
                })
            }
            Speaker::User => {
                let turn = user_turn(message)?;
                Some(PassMessage {
                    uuid: message.uuid.clone(),
                    role: Speaker::User,
                    text: turn.own,
                    pasted: turn.pasted,
                })
            }
        })
        .collect()
}

/// How many of the user's turns the conversation holds after the message
/// `through` (all of them when `through` is `None` or not found).
#[must_use]
pub fn user_turns_after(conversation: &[PassMessage], through: Option<&str>) -> u32 {
    let new = &conversation[start_after(conversation, through)..];
    u32::try_from(
        new.iter()
            .filter(|message| message.role == Speaker::User)
            .count(),
    )
    .unwrap_or(u32::MAX)
}

/// Index after the persisted cursor, or the start when that cursor is absent.
#[must_use]
pub fn start_after(conversation: &[PassMessage], through: Option<&str>) -> usize {
    through
        .and_then(|uuid| conversation.iter().position(|message| message.uuid == uuid))
        .map_or(0, |index| index + 1)
}

/// [`start_after`] for the mark `through` of an earlier pass over `bytes`,
/// whose parse is `messages` and whose conversation is `conversation`. A mark
/// the conversation no longer holds resumes after the transcript record that
/// carries it, so a parser change never reads finished windows again.
///
/// # Errors
///
/// [`LostMark`]: where the finished windows end is unknown.
pub fn resume_after(
    bytes: &[u8],
    messages: &[Message],
    conversation: &[PassMessage],
    through: &str,
) -> Result<usize, LostMark> {
    if conversation.iter().any(|message| message.uuid == through) {
        return Ok(start_after(conversation, Some(through)));
    }
    // A message without words is still parsed, and places the mark exactly.
    let parsed = messages
        .iter()
        .position(|message| message.uuid == through)
        .map(|index| (index + 1, index + 1));
    let (first, last) = parsed
        .or_else(|| messages_through_record(bytes, through))
        .ok_or(LostMark::Missing)?;
    if first != last {
        return Err(LostMark::Ambiguous);
    }
    let read: std::collections::HashSet<&str> = messages[..first]
        .iter()
        .map(|message| message.uuid.as_str())
        .collect();
    Ok(conversation
        .iter()
        .take_while(|message| read.contains(message.uuid.as_str()))
        .count())
}

/// The next oldest window. No message is skipped. Each message's text and
/// pasted blocks pass `redactor` first, so the bounds weigh what is sent and
/// a cut never keeps part of a value the redactor would mask (STD-05 R13,
/// R14); an individually oversized message is then cut with a marker,
/// including that marker in the character bound.
#[must_use]
pub fn window_with_limits(
    conversation: &[PassMessage],
    through: Option<&str>,
    limits: WindowLimits,
    redactor: &Redactor,
) -> Window {
    next_window(
        conversation,
        through,
        limits.messages.get(),
        limits.chars.get(),
        redactor,
    )
}

fn next_window(
    conversation: &[PassMessage],
    through: Option<&str>,
    max_messages: usize,
    max_chars: usize,
    redactor: &Redactor,
) -> Window {
    let mut messages = Vec::new();
    let mut total = 0usize;
    for message in conversation[start_after(conversation, through)..]
        .iter()
        .take(max_messages)
    {
        let mut message = PassMessage {
            uuid: message.uuid.clone(),
            role: message.role,
            text: redactor.mask(&message.text),
            pasted: message
                .pasted
                .iter()
                .map(|part| redactor.mask(part))
                .collect(),
        };
        let chars = message.chars();
        if !messages.is_empty() && chars > max_chars.saturating_sub(total) {
            break;
        }
        if chars > max_chars {
            // Keep the speaker's own text and pasted blocks distinct, even at a cut.
            let marker: String = CUT_MARK.chars().take(max_chars).collect();
            let mut left = max_chars.saturating_sub(marker.chars().count());
            message.text = message.text.chars().take(left).collect();
            left = left.saturating_sub(message.text.chars().count());
            message.pasted = message
                .pasted
                .iter()
                .filter_map(|part| {
                    if left == 0 {
                        return None;
                    }
                    let text: String = part.chars().take(left).collect();
                    left = left.saturating_sub(text.chars().count());
                    Some(text)
                })
                .collect();
            match message.pasted.last_mut() {
                Some(pasted) => pasted.push_str(&marker),
                None => message.text.push_str(&marker),
            }
        }
        total = total.saturating_add(message.chars());
        messages.push(message);
    }
    Window {
        messages,
        dropped: 0,
    }
}
