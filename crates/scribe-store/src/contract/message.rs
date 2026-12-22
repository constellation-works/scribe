//! The messages the store keeps in `scribe.db` (docs/design/0-scribe/2_design.md
//! §15.7) and hands back from a search: a message to keep, before redaction,
//! and a search's matches. The entry and session apps decide which turns are
//! kept.

use time::OffsetDateTime;

use crate::entry::Speaker;
use crate::session::SessionId;

/// One message to keep, before redaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMessage {
    /// The session it belongs to.
    pub session: SessionId,
    /// The provider's message id (the transcript line's `uuid`).
    pub message: String,
    /// Whose words they are.
    pub role: Speaker,
    /// When the provider wrote it.
    pub at: OffsetDateTime,
    /// Verified zero-based position in the parsed source conversation, if available.
    pub source_order: Option<i64>,
    /// Its text: a user turn's own typed words, or a cited assistant turn.
    pub text: String,
}

/// One message a full-text search matched, as the store holds it (redacted).
#[derive(Clone, Debug, PartialEq)]
pub struct MessageMatch {
    /// The session it belongs to.
    pub session: SessionId,
    /// The provider's message id.
    pub message: String,
    /// Whose words they are.
    pub role: Speaker,
    /// When the provider wrote it.
    pub at: OffsetDateTime,
    /// Its stored text.
    pub text: String,
    /// FTS5's `bm25()` score, negated so that higher is better.
    pub score: f64,
    /// Project of the group that authorized a turn without a session pass.
    pub group_project: Option<crate::Project>,
}

/// What a message search read: the matches, best first, and whether they
/// came from a read-only copy of the database opened `immutable=1`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessageSearch {
    /// Every match, best first.
    pub matches: Vec<MessageMatch>,
    /// The database was opened as a read-only copy (§15.7): a read-only
    /// root without its `-wal` and `-shm` files.
    pub read_only_copy: bool,
}

/// A range in one revision of retained message text, in UTF-8 bytes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PassageSpan {
    /// Session that owns the message.
    pub session: SessionId,
    /// Provider message id.
    pub message: String,
    /// Revision of the retained bytes.
    pub revision: i64,
    /// Included byte offset.
    pub start: usize,
    /// Excluded byte offset.
    pub end: usize,
}

/// How the retained bytes relate to the text supplied for storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageFidelity {
    /// Stored as supplied to the store.
    Stored,
    /// The redactor changed the supplied text.
    Masked,
    /// The relationship to the supplied text is unknown.
    Unknown,
}

/// Whether the listed order is backed by positions in the provider source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderCertainty {
    /// The session's retained turns have verified positions.
    Verified,
    /// The session is ordered by timestamp and message id.
    Uncertain,
}

/// One visible message and the information needed to cite its bytes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct MessageRecord {
    /// Session that owns the message.
    pub session: SessionId,
    /// Provider message id.
    pub message: String,
    /// Whose words they are.
    #[serde(rename = "speaker")]
    pub role: Speaker,
    /// When they were written.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Retained text after redaction.
    pub text: String,
    /// Zero-based position in the parsed provider conversation, when known.
    pub source_order: Option<i64>,
    /// Increments when the retained bytes change.
    pub revision: i64,
    /// Whether the store masked the supplied text.
    pub fidelity: MessageFidelity,
    /// How runs of messages from this session are ordered.
    pub order: OrderCertainty,
}

/// Observed coverage of the last processed window for one session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageCoverage {
    /// Session that was processed.
    pub session: SessionId,
    /// First processed position, inclusive.
    pub start: i64,
    /// Last processed position, exclusive.
    pub end: i64,
    /// SHA-256 of the provider snapshot that supplied the window.
    pub source_revision: String,
    /// Exact source order could not be established.
    pub order_unavailable: bool,
    /// The whole processed range cannot be read as exact provider text.
    pub text_unavailable: bool,
    /// Every message of that snapshot as it was parsed, by id. Stored
    /// positions move to these: a later parser may keep other lines. Not
    /// stored with the coverage, so a read returns none.
    pub turns: std::collections::BTreeMap<String, SnapshotTurn>,
}

/// One message's place and identity in a parsed transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotTurn {
    /// Its index in the parsed transcript.
    pub position: i64,
    /// Whose words it holds.
    pub role: Speaker,
    /// When the provider recorded it.
    pub at: OffsetDateTime,
}

/// Filters applied together when listing eligible messages.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MessageListFilter {
    /// Select a session within the already authorized scope.
    pub session: Option<SessionId>,
    /// Select a speaker within the already authorized scope.
    pub speaker: Option<Speaker>,
}

/// The catalog scope authorized by the caller.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MessageReadScope {
    /// All catalog-eligible sessions.
    Catalog,
    /// The given catalog-eligible session only.
    Session(SessionId),
}

/// Opaque continuation for a particular listing and catalog generation.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MessagePageCursor {
    pub(crate) filter: MessageListFilter,
    pub(crate) scope: MessageReadScope,
    pub(crate) store_id: String,
    pub(crate) schema: u32,
    pub(crate) generation: i64,
    pub(crate) offset: i64,
}

/// One page of eligible stored turns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessagePage {
    /// Turns in a stable order.
    pub messages: Vec<MessageRecord>,
    /// Continuation when another page exists.
    pub next: Option<MessagePageCursor>,
}

/// One requested turn and the visible retained turns around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageAround {
    /// Context preceding the requested message, in order.
    pub before: Vec<MessageRecord>,
    /// The requested message.
    pub message: MessageRecord,
    /// Context following the requested message, in order.
    pub after: Vec<MessageRecord>,
}
