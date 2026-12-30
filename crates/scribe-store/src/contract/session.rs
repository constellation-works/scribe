//! Session records and the on/off control state. The rule that marks a
//! session pass due is the session app's (`Cadence::pass_due`).
//!
//! A session record is one file, `sessions/<yyyy>/<mm>/<id>.md`: YAML
//! frontmatter, a **header** of three Markdown sections (`## Summary`,
//! `## Goals`, `## Next`) that passes rewrite, and an append-only **log**,
//! `## Log`, of numbered segments whose metadata is the frontmatter's `log`
//! list (docs/design/0-scribe/2_design.md §3, §5.5; store format 4). Only the
//! last segment may be open; sealed ones never change. The text is
//! model-written: `search` labels it a session summary and does not quote it as
//! the user's words. A record also says whether it is `active` (still
//! describes something current, §5.7), apart from its `status`. Pure values
//! (STD-02 R14) and no I/O (STD-02 R5).
//!
//! As for entries, every frontmatter key is required and an unknown one is
//! refused; never rename or retype a field without a store format bump.
//!
//! A record's `links` say how the session relates to other sessions
//! (`spawned_from`, `continues`), as the user asserted them with
//! `/scribe on --from` or `/scribe link`. A link is stored once, on the
//! child; a parent's children are derived at read time (the session app's
//! `children`) and the parent record is never rewritten for them. Its
//! `check_link` refuses an unknown target, a self-link and a cycle.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::num::{NonZeroU32, NonZeroUsize};
use std::str::FromStr;
use time::OffsetDateTime;

use crate::record::{Author, DateRange, Label, Listing, Project, Related, Topic, Topics, nullable};

/// The longest `active_change.reason`, in characters.
pub const REASON_CHARS: usize = 300;

/// The shortest id prefix any command accepts, in characters: the store's id
/// resolution and the typed `#scribe forget` parser share it.
pub const MIN_ID_PREFIX: usize = 4;

/// The shortest prefix a table prints for a session id, in characters. The
/// first group of a Claude Code UUID is this long.
pub const SHORT_ID_MIN: usize = 8;

/// The header's body sections, in file order. `## Log` follows them. A
/// stored record is read whatever their length; the pass enforces budgets.
pub const HEADER_SECTIONS: [&str; 3] = ["Summary", "Goals", "Next"];

/// The heading of the log section, after the header's.
pub const LOG_SECTION: &str = "Log";

/// The longest segment heading, in characters.
pub const SEGMENT_HEADING_CHARS: usize = 80;

/// How `active` or `keep_active` last changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActiveRoute {
    /// The session's last message is older than the configured limit.
    Age,
    /// A later entry the user wrote says the session's feature was removed or replaced.
    Removed,
    /// `session activate` or `session deactivate`, by an agent or the user.
    Manual,
}

impl ActiveRoute {
    /// The canonical lowercase token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Age => "age",
            Self::Removed => "removed",
            Self::Manual => "manual",
        }
    }
}

/// The last change of a session's `active` or `keep_active`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveChange {
    /// When it changed.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Who changed it.
    pub by: Author,
    /// Which route changed it.
    pub route: ActiveRoute,
    /// Why, at most [`REASON_CHARS`] characters; free text, redacted.
    pub reason: String,
    /// The record that justified it (`session:<id>#<n>`, an entry id), or
    /// `null`.
    #[serde(deserialize_with = "nullable")]
    pub cite: Option<String>,
}

/// Who cataloged a session by name, and when (`session catalog`, S14).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogedBy {
    /// When it was cataloged.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Who asked for it.
    pub by: Author,
}

/// Why a value was rejected as a session field.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    /// The id had characters outside letters, digits, `.`, `_` and `-`.
    #[error(
        "invalid session id '{0}': use 1-{max} letters, digits, '.', '_' or '-', not starting with '.'",
        max = SessionId::MAX_CHARS
    )]
    InvalidId(String),
    /// A link type other than `spawned_from` or `continues`.
    #[error("invalid link type '{0}': use spawned_from or continues")]
    InvalidLinkType(String),
}

/// A Claude Code session id (a uuid in practice). Also the record's file
/// name, so it is restricted to characters that are safe in one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionId(String);

impl SessionId {
    /// The longest id accepted, in characters.
    pub const MAX_CHARS: usize = 128;

    /// The synthetic source id on a citation whose session was erased.
    #[must_use]
    pub fn deleted() -> Self {
        Self(String::from("deleted"))
    }

    /// The id text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SessionId {
    type Error = SessionError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let valid = !value.is_empty()
            && value.len() <= Self::MAX_CHARS
            && !value.starts_with('.')
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        if valid {
            Ok(Self(value))
        } else {
            Err(SessionError::InvalidId(value))
        }
    }
}

impl FromStr for SessionId {
    type Err = SessionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s.to_owned())
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<SessionId> for String {
    fn from(id: SessionId) -> Self {
        id.0
    }
}

/// The short forms of session ids, git-style: each id prints as its shortest
/// prefix that no other known id shares, at least [`SHORT_ID_MIN`] characters.
/// Numeric `s-<n>` prefixes extend to avoid being read as row aliases.
/// The universe is every id the store resolves, not only the rows shown, so a
/// printed prefix is accepted back (STD-01 R32). A caller that prints other
/// ids, such as a group's seat sessions the store does not catalog, adds them
/// to the universe as well. Codex ids are UUIDv7, whose first eight characters
/// are a timestamp, so a fixed length would not be unique.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortIds {
    /// Every id, sorted, without duplicates.
    ids: Vec<String>,
    aliases: std::collections::BTreeMap<String, String>,
}

impl ShortIds {
    /// The short forms over `ids`.
    pub fn new<I, S>(ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut ids: Vec<String> = ids.into_iter().map(Into::into).collect();
        ids.sort_unstable();
        ids.dedup();
        Self {
            ids,
            aliases: std::collections::BTreeMap::new(),
        }
    }

    /// A copy that displays prefixes in place of aliases.
    #[must_use]
    pub fn prefixes_only(&self) -> Self {
        Self::new(self.ids.clone())
    }

    /// The stable alias when cataloged, otherwise the unique prefix.
    #[must_use]
    pub fn display<'a>(&'a self, id: &'a str) -> &'a str {
        self.aliases
            .get(id)
            .map_or_else(|| self.short(id), String::as_str)
    }

    /// The short form of `id`: its shortest unique prefix, at least
    /// [`SHORT_ID_MIN`] characters, or the whole id when it is shorter, is
    /// not a known id, or is itself a prefix of another id (an exact id wins
    /// over a prefix, so the whole id is accepted). Numeric `s-<n>` prefixes
    /// extend until they no longer parse as an alias, or reach the whole id.
    #[must_use]
    pub fn short<'a>(&self, id: &'a str) -> &'a str {
        let Ok(at) = self.ids.binary_search_by(|known| known.as_str().cmp(id)) else {
            return id;
        };
        let shared = |other: Option<&String>| {
            other.map_or(0, |other| {
                id.chars()
                    .zip(other.chars())
                    .take_while(|(left, right)| left == right)
                    .count()
            })
        };
        let before = shared(at.checked_sub(1).and_then(|index| self.ids.get(index)));
        let after = shared(self.ids.get(at.saturating_add(1)));
        let want = before.max(after).saturating_add(1).max(SHORT_ID_MIN);
        for (end, _) in id.char_indices().skip(want) {
            let prefix = &id[..end];
            let is_number = prefix
                .strip_prefix("s-")
                .is_some_and(|number| number.parse::<u64>().is_ok());
            if !is_number {
                return prefix;
            }
        }
        id
    }

    /// Associate provider ids with their stable session aliases. An alias
    /// that is another known id is left out: resolution gives an exact id
    /// precedence over `s-<n>`, so printing it would select the wrong
    /// session, and the session prints as its prefix instead (STD-01 R32).
    pub fn set_aliases(&mut self, aliases: impl IntoIterator<Item = (String, String)>) {
        self.aliases = aliases
            .into_iter()
            .filter(|(id, alias)| {
                id == alias
                    || self
                        .ids
                        .binary_search_by(|known| known.as_str().cmp(alias))
                        .is_err()
            })
            .collect();
    }
}

/// Whether more passes will update a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    /// The session may still be updated.
    Open,
    /// The session-end pass ran; the record is complete.
    Final,
}

impl SessionStatus {
    /// The canonical lowercase token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Final => "final",
        }
    }
}

/// Whether a segment may still be rewritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SegmentState {
    /// The last segment, which the next pass rewrites.
    Open,
    /// Never sent back to a model to rewrite and never changed.
    Sealed,
}

impl SegmentState {
    /// The canonical lowercase token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Sealed => "sealed",
        }
    }
}

/// What wrote a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SegmentOrigin {
    /// A session pass.
    Pass,
    /// `session rebuild`.
    Rebuild,
    /// `session catalog`.
    Catalog,
    /// The format-3-to-4 upgrade: the old summary and outcome.
    Upgrade,
}

impl SegmentOrigin {
    /// The canonical lowercase token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Rebuild => "rebuild",
            Self::Catalog => "catalog",
            Self::Upgrade => "upgrade",
        }
    }
}

/// One stretch of a session in the record's log: its metadata is an item of
/// the frontmatter's `log`, its text the body under `### <n>. <heading>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    /// Its number, from 1 with no gaps.
    #[serde(rename = "n")]
    pub number: NonZeroU32,
    /// At most [`SEGMENT_HEADING_CHARS`] characters, one line; equal to
    /// the body's heading.
    pub heading: String,
    /// The first transcript message it covers; `null` only for an
    /// upgraded segment, whose start is unknown.
    #[serde(deserialize_with = "nullable")]
    pub first_message: Option<String>,
    /// The last transcript message it covers.
    #[serde(deserialize_with = "nullable")]
    pub last_message: Option<String>,
    /// When its first message was sent.
    #[serde(with = "time::serde::rfc3339")]
    pub from: OffsetDateTime,
    /// When its last message was sent.
    #[serde(with = "time::serde::rfc3339")]
    pub to: OffsetDateTime,
    /// Open (the last segment only) or sealed.
    pub state: SegmentState,
    /// How many pass windows wrote it.
    pub windows: NonZeroU32,
    /// What wrote it.
    pub origin: SegmentOrigin,
    /// Its own filter labels.
    pub topics: Topics,
    /// References it mentions.
    pub related: Vec<Related>,
    /// What happened in it, model-written: the body under its heading.
    #[serde(skip)]
    pub text: String,
}

/// A phrase the user coined or defined in a session, kept in their exact
/// words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Term {
    /// The phrase, as the user writes it (`graduate to level 4`).
    pub term: String,
    /// A verbatim span of the user's turn that defines or first uses it.
    pub said: String,
    /// The uuid of that turn's message.
    pub message: String,
}

/// How a session relates to the session a link points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkType {
    /// A branched, forked or side session points at the session that
    /// started it: its parent.
    SpawnedFrom,
    /// A later session picks up an earlier one's work. Compaction keeps the
    /// session id, so it needs no link.
    Continues,
}

impl LinkType {
    /// The canonical token, as stored and printed.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SpawnedFrom => "spawned_from",
            Self::Continues => "continues",
        }
    }
}

impl FromStr for LinkType {
    type Err = SessionError;

    /// `spawned_from` or `continues`; `spawned-from` is accepted too.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "spawned_from" | "spawned-from" => Ok(Self::SpawnedFrom),
            "continues" => Ok(Self::Continues),
            _ => Err(SessionError::InvalidLinkType(s.to_owned())),
        }
    }
}

impl fmt::Display for LinkType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A typed link from one session (the child, which stores it) to another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionLink {
    /// How the child relates to `session`.
    #[serde(rename = "type")]
    pub kind: LinkType,
    /// The session pointed at.
    pub session: SessionId,
}

/// Why a link was refused. Each has a stable code ([`LinkError::code`]).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// The target is neither a session record nor a session ever switched on.
    #[error("no session {0} is known to scribe: it has no record and was never switched on")]
    UnknownSession(SessionId),
    /// A session cannot link to itself.
    #[error("a session cannot link to itself")]
    SelfLink,
    /// The link would close a loop: the target already leads back here.
    #[error("linking to {0} would make a cycle: it already links back to this session")]
    Cycle(SessionId),
    /// The session already has a `spawned_from` parent, another one.
    #[error("this session is already spawned_from {0}; a session has one parent")]
    Conflict(SessionId),
    /// The session itself is unknown: neither on nor recorded.
    #[error(
        "this session is not cataloged; use /scribe on --from <id> to switch it on and link it"
    )]
    NotCataloged,
}

impl LinkError {
    /// A stable `snake_case` code for machine output and the audit log.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownSession(_) => "link_unknown_session",
            Self::SelfLink => "link_self",
            Self::Cycle(_) => "link_cycle",
            Self::Conflict(_) => "link_conflict",
            Self::NotCataloged => "link_session_off",
        }
    }
}

/// A stored session record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionRecord {
    /// The session id; also the file name.
    pub id: SessionId,
    /// Whether more passes will update it.
    pub status: SessionStatus,
    /// Whether its content still describes something current; an inactive
    /// session is hidden from session lists and `search` by default, never
    /// removed. `search --include-hidden` includes it.
    pub active: bool,
    /// Exempts the session from automatic deactivation.
    pub keep_active: bool,
    /// The last change of `active` or `keep_active`, or `null`.
    #[serde(deserialize_with = "nullable")]
    pub active_change: Option<ActiveChange>,
    /// `null` for a session switched on with `/scribe on`; who cataloged it
    /// by name otherwise.
    #[serde(deserialize_with = "nullable")]
    pub cataloged_by: Option<CatalogedBy>,
    /// The agent that ran `session rebuild` to write this record, as its
    /// `--author`; `null` when no rebuild wrote it.
    #[serde(deserialize_with = "nullable")]
    pub rebuilt_by: Option<Author>,
    /// The repository the session ran in.
    pub project: Project,
    /// Filter labels the session model chose, reusing existing ones first.
    pub topics: Topics,
    /// References the session mentions, model-extracted.
    pub related: Vec<Related>,
    /// How this session relates to others, as the user asserted it; each
    /// link is stored here, on the child, only.
    pub links: Vec<SessionLink>,
    /// Phrases the user coined or defined in the session, in their words.
    pub terms: Vec<Term>,
    /// The tool, such as `claude-code`.
    pub provider: Label,
    /// The host it ran on.
    pub host: Label,
    /// When the record was first written.
    #[serde(with = "time::serde::rfc3339")]
    pub created: OffsetDateTime,
    /// When a pass last rewrote it.
    #[serde(with = "time::serde::rfc3339")]
    pub updated: OffsetDateTime,
    /// A one-line title, model-written.
    pub title: String,
    /// The session's working directory.
    pub cwd: String,
    /// When the session started; it also names the `<yyyy>/<mm>` directory.
    #[serde(with = "time::serde::rfc3339")]
    pub started: OffsetDateTime,
    /// For a pass-written record, the switch's `since` timestamp, or the
    /// pass time if absent. A forgotten session view uses the tombstone's
    /// erasure time instead.
    /// A normal pass can use the time of `/scribe on`. A catalog pass
    /// can use the time the user ran `/scribe catalog <id>` or an agent
    /// started `session catalog`. A retry preserves the saved `since` value.
    #[serde(with = "time::serde::rfc3339")]
    pub on_since: OffsetDateTime,
    /// The uuid of the last transcript message folded in.
    #[serde(deserialize_with = "nullable")]
    pub scribed_through: Option<String>,
    /// Successful model record updates, one per persisted window.
    pub passes: u32,
    /// How many items `next` lists.
    pub next_open: u32,
    /// The log's segments, oldest first; their texts are the body's
    /// `## Log`.
    pub log: Vec<Segment>,
    /// `## Summary`: a table of contents of the session.
    #[serde(skip)]
    pub summary: String,
    /// `## Goals`.
    #[serde(skip)]
    pub goals: String,
    /// `## Next`.
    #[serde(skip)]
    pub next: String,
}

impl SessionRecord {
    /// The open segment: the last one, when it is open.
    #[must_use]
    pub fn open_segment(&self) -> Option<&Segment> {
        self.log
            .last()
            .filter(|segment| segment.state == SegmentState::Open)
    }

    /// Segment `n`, from 1.
    #[must_use]
    pub fn segment(&self, count: u32) -> Option<&Segment> {
        self.log
            .iter()
            .find(|segment| segment.number.get() == count)
    }
}

/// The order a listing puts the matching records in, before its limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionOrder {
    /// By `started`, oldest first, then id. Internal reads that work
    /// chronologically use it.
    #[default]
    Started,
    /// By `updated`, newest first, then id: the order `session list` shows.
    Updated,
}

/// Which session records a listing returns. Every field set must match.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionFilter {
    /// Only sessions in this project.
    pub project: Option<Project>,
    /// Only sessions carrying every one of these topics, on the record or
    /// on any of its segments.
    pub topics: Vec<Topic>,
    /// Only sessions mentioning at least one of these references, on the
    /// record or in any of its segments (none set: any session).
    pub related: Vec<Related>,
    /// Only sessions with this status.
    pub status: Option<SessionStatus>,
    /// Only sessions that ran on a day in this range: from `started` to
    /// `updated`.
    pub dates: DateRange,
    /// Inactive sessions too; they are left out otherwise.
    pub include_inactive: bool,
    /// At most this many of the matching sessions.
    pub limit: Option<NonZeroUsize>,
    /// The order the matching sessions are cut to `limit` in.
    pub order: SessionOrder,
}

impl SessionFilter {
    /// Whether `record` passes every criterion (the limit aside).
    #[must_use]
    pub fn matches(&self, record: &SessionRecord) -> bool {
        (self.include_inactive || record.active)
            && self
                .project
                .as_ref()
                .is_none_or(|project| &record.project == project)
            && self.topics.iter().all(|topic| {
                record.topics.contains(topic)
                    || record
                        .log
                        .iter()
                        .any(|segment| segment.topics.contains(topic))
            })
            && (self.related.is_empty()
                || self.related.iter().any(|related| {
                    record.related.contains(related)
                        || record
                            .log
                            .iter()
                            .any(|segment| segment.related.contains(related))
                }))
            && self.status.is_none_or(|status| record.status == status)
            && self.dates.overlaps(record.started, record.updated)
    }

    /// Apply the filter to `records` in `order` (by `started`, oldest first,
    /// or by `updated`, newest first; the id breaks ties), then the limit.
    #[must_use]
    pub fn select(&self, mut records: Vec<SessionRecord>) -> Listing<SessionRecord> {
        match self.order {
            SessionOrder::Started => {
                records.sort_by(|left, right| {
                    left.started
                        .cmp(&right.started)
                        .then_with(|| left.id.cmp(&right.id))
                });
            }
            SessionOrder::Updated => {
                records.sort_by(|left, right| {
                    right
                        .updated
                        .cmp(&left.updated)
                        .then_with(|| left.id.cmp(&right.id))
                });
            }
        }
        Listing::select(records, |record| self.matches(record), self.limit)
    }
}

/// One session's cataloging switch, in `control.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionControl {
    /// Transcript provider; old controls are Claude Code.
    pub provider: crate::Provider,
    /// Whether cataloging is on.
    pub on: bool,
    /// When it was last switched on.
    #[serde(with = "time::serde::rfc3339::option")]
    pub since: Option<OffsetDateTime>,
    /// Whether a pass is due.
    pub due: bool,
    /// Whether the due pass is the session-end one.
    #[serde(rename = "final")]
    pub final_pass: bool,
    /// Consecutive failed session passes; success resets the counter.
    pub consecutive_failures: u32,
    /// Earliest automatic retry; explicit `--session` bypasses it.
    #[serde(with = "time::serde::rfc3339::option")]
    pub retry_after: Option<OffsetDateTime>,
    /// Links established before the session had a record; the next
    /// pass that writes the record moves them onto it and clears this.
    pub pending_links: Vec<SessionLink>,
    /// Who cataloged the session by name (`session catalog`, S14), copied
    /// onto its record; `null` for a `/scribe on` switch.
    #[serde(deserialize_with = "nullable")]
    pub cataloged_by: Option<CatalogedBy>,
    /// Explicit project for the catalog's first record, absent on older switches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_project: Option<Project>,
}

/// A session's latest failed pass: its stable error code and when it
/// failed (`pass_failures`, schema 25). Read beside the switch, which says
/// whether it still applies: only while `consecutive_failures` is above 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassFailure {
    /// The failure's stable code, such as `model_timeout`.
    pub code: String,
    /// When the pass failed.
    pub at: OffsetDateTime,
}

/// An ended session that passes found unread (`session_unread`, schema 38):
/// no transcript, or none with a message, where its provider's transcripts
/// could be found. Read beside the switch, which says whether it still
/// applies: only for a look after the switch was last turned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread {
    /// When a pass first found it so.
    pub since: OffsetDateTime,
    /// When it stopped waiting for its transcript; `None` while it waits.
    pub ended: Option<OffsetDateTime>,
}

/// Every session's switch, keyed by session id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlState {
    /// Last verified typed message processed in each Codex or Antigravity
    /// session (its ingestion cursor; ids only).
    pub codex_cursors: BTreeMap<SessionId, String>,
    /// Sessions with a switch or a pending continuation link.
    pub sessions: BTreeMap<SessionId, SessionControl>,
}

impl ControlState {
    /// The switch for `id`; absent until first switched on or linked through a handoff.
    #[must_use]
    pub fn get(&self, id: &SessionId) -> Option<&SessionControl> {
        self.sessions.get(id)
    }
}

/// A session record field a user may set by hand (`#scribe` session
/// metadata): its title or its project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionField {
    /// `title`.
    Title,
    /// `project`.
    Project,
}

/// Who summarises a provider's chats (docs/design/worker/2_design.md §9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Summaries {
    /// Nobody chose: Orbit's plugin summarises, as before the worker.
    #[default]
    NeverSet,
    /// Scribe's own worker, and nobody else.
    On,
    /// Nobody.
    Off,
}

/// A provider's summary switch and how often it changed. A run of Scribe's
/// own carries `changes`, so an answer that comes back after any change is
/// refused, an off-and-on included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SummarySwitch {
    /// Where the switch stands.
    pub position: Summaries,
    /// How often it was set to another position: 0 while never set.
    pub changes: u32,
}

/// A provider's refusal of Scribe's sign-in
/// (docs/design/worker/2_design.md §4). The provider is paused while the
/// refused file is still the one in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInRefusal {
    /// When the provider refused it.
    pub at: OffsetDateTime,
    /// The sign-in file that was refused, named by where and when it was
    /// written (`Store::claude_sign_in_file`), never by anything in it.
    pub file: String,
}

/// What `scribe summary on` found on this machine for the worker's runs
/// (docs/design/worker/2_design.md §2). The timer's job is written from
/// its paths, and every run starts the launcher it names. Paths are text:
/// a job file can carry nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerSetup {
    /// The full path of the provider's launcher as it was found, or `None`
    /// where none was. A run resolves its links again, since the program
    /// behind it moves.
    pub launcher: Option<String>,
    /// Each folder or file a run is told of by an environment variable:
    /// the variable's name and the path, sorted by name. They are the
    /// user's, the same for every provider.
    pub paths: Vec<(String, String)>,
    /// When it was recorded.
    pub recorded: OffsetDateTime,
}

/// How a provider's worker last ended (§7), kept while ends go on having
/// the same code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerEnd {
    /// The end's code, or `None` for an end without one.
    pub code: Option<String>,
    /// The first of the ends in a row that had this code.
    pub since: OffsetDateTime,
    /// The summary switch's counter at that end.
    pub changes: u32,
}

/// Who the user chose to write the profile
/// (docs/design/worker/2_design.md §6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileWriter {
    /// This provider's run of Scribe's own, and no other.
    Provider(crate::Provider),
    /// Nobody: the profile stays as it is.
    Nobody,
}

impl ProfileWriter {
    /// The stable spelling: a provider's, or `none`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Provider(provider) => provider.as_str(),
            Self::Nobody => "none",
        }
    }
}

/// The user's choice of a profile writer and what the worker's profile
/// runs came to. A profile run carries `changes`, so an answer that comes
/// back after the choice changed is refused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileTurn {
    /// The user's answer, or `None` while the question was never answered.
    pub choice: Option<ProfileWriter>,
    /// How often the answer changed: 0 while never answered.
    pub changes: u32,
    /// When a worker's profile run last finished.
    pub ran: Option<OffsetDateTime>,
    /// The last profile run that failed since one finished: when, and the
    /// failure's code.
    pub failed: Option<(OffsetDateTime, String)>,
}

/// What `#scribe forget s-<n>` did (`ProposalVerbs::settle` in scribe-core).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionForget {
    /// The provider's session id.
    pub id: SessionId,
    /// Its `s-<n>`.
    pub number: Option<std::num::NonZeroU64>,
    /// Stored messages deleted.
    pub messages: usize,
    /// Segments deleted.
    pub segments: usize,
    /// Archived records of the session (its record and checkpoints in the
    /// archive tables) erased.
    pub files: usize,
    /// Whether it was switched on, and is now off.
    pub was_on: bool,
}
