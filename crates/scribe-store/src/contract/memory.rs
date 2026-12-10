//! The memory shapes the store reads and writes (docs/design/0-scribe/2_design.md
//! §15.5, §15.6): a `now` item and a milestone with their file stems and
//! front matter, an undated pending candidate, the profile as the block shows
//! it, and the codes a refused element is counted by. The memory app checks
//! and plans them.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use time::{Date, OffsetDateTime};

use crate::record::nullable;
use crate::session::SessionId;

/// The longest title, in characters.
pub const TITLE_CHARS: usize = 80;

/// The longest item text, in characters.
pub const TEXT_CHARS: usize = 400;

/// The longest slug of a file stem, in characters.
pub const SLUG_CHARS: usize = 48;

/// What a `now` item is: a deadline the user must meet, an event they
/// attend, or something they plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NowKind {
    /// A date by which something is due.
    Deadline,
    /// Something that happens on the date.
    Event,
    /// Something the user plans to do by or on the date.
    Plan,
}

impl NowKind {
    /// The kind's name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deadline => "deadline",
            Self::Event => "event",
            Self::Plan => "plan",
        }
    }
}

impl FromStr for NowKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "deadline" => Ok(Self::Deadline),
            "event" => Ok(Self::Event),
            "plan" => Ok(Self::Plan),
            other => Err(format!(
                "'{other}' is not a now kind; use deadline, event or plan"
            )),
        }
    }
}

/// A `now` or milestone file's stem and id: `<YYYY-MM-DD>-<slug>`, the slug
/// lowercase ASCII letters and digits in runs joined by `-`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Stem(String);

impl Stem {
    /// The stem for an item dated `date` titled `title`: the title's words
    /// as a slug, cut at [`SLUG_CHARS`] on a word, or `item` when it has
    /// none.
    #[must_use]
    pub fn new(date: Date, title: &str) -> Self {
        let mut slug = String::new();
        for word in title
            .to_lowercase()
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
        {
            let extra = usize::from(!slug.is_empty()) + word.len();
            if slug.len() + extra > SLUG_CHARS {
                break;
            }
            if !slug.is_empty() {
                slug.push('-');
            }
            slug.push_str(word);
        }
        if slug.is_empty() {
            slug.push_str("item");
        }
        Self(format!(
            "{}-{slug}",
            crate::record::nullable_date::format(date)
        ))
    }

    /// The stem text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The date the stem starts with.
    #[must_use]
    pub fn date(&self) -> Option<Date> {
        self.0
            .get(..10)
            .and_then(|day| crate::record::parse_day(day).ok())
    }
}

impl TryFrom<String> for Stem {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let slug = value.get(11..).unwrap_or_default();
        let valid = value
            .get(..10)
            .is_some_and(|day| crate::record::parse_day(day).is_ok())
            && value.as_bytes().get(10) == Some(&b'-')
            && crate::record::is_kebab(slug, SLUG_CHARS);
        if valid {
            Ok(Self(value))
        } else {
            Err(format!(
                "'{value}' is not a memory file stem (<YYYY-MM-DD>-<slug>)"
            ))
        }
    }
}

impl FromStr for Stem {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s.to_owned())
    }
}

impl fmt::Display for Stem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<Stem> for String {
    fn from(stem: Stem) -> Self {
        stem.0
    }
}

/// When an agent last raised a `now` item (`scribe memory ack`): it limits
/// unprompted mentions, never what the block shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Raised {
    /// When.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// In which session.
    pub session: SessionId,
}

/// How the user closed a `now` item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseOutcome {
    /// The event happened.
    Happened,
    /// The event was cancelled.
    Cancelled,
}

impl CloseOutcome {
    /// The outcome's name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Happened => "happened",
            Self::Cancelled => "cancelled",
        }
    }
}

/// The turn that closed a `now` item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NowClosed {
    /// What happened to the item.
    pub outcome: CloseOutcome,
    /// When the user said it.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Which session closed it.
    pub session: SessionId,
}

/// One `now` item: `memory/now/<stem>.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowItem {
    /// Its file stem and id.
    pub stem: Stem,
    /// The event date or deadline.
    pub date: Date,
    /// What it is.
    pub kind: NowKind,
    /// The sessions it came from, in the order they were added.
    pub sources: Vec<SessionId>,
    /// When it last changed: the turn that wrote it.
    pub updated: OffsetDateTime,
    /// When an agent last raised it.
    pub raised: Option<Raised>,
    /// The user's verbatim quote admitting the item, absent in legacy files.
    pub said: Option<String>,
    /// How a later session closed the item, if any.
    pub closed: Option<NowClosed>,
    /// Its one-line title.
    pub title: String,
    /// Its prose.
    pub text: String,
}

/// One milestone: `memory/milestones/<stem>.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Milestone {
    /// Its file stem and id.
    pub stem: Stem,
    /// When it happened.
    pub date: Date,
    /// The sessions it came from.
    pub sources: Vec<SessionId>,
    /// When it last changed.
    pub updated: OffsetDateTime,
    /// Its one-line title.
    pub title: String,
    /// Its prose.
    pub text: String,
}

/// The frontmatter of a `now` file, as stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NowFront {
    /// The event date or deadline.
    #[serde(with = "crate::record::nullable_date::required")]
    pub date: Date,
    /// What it is.
    pub kind: NowKind,
    /// The sessions it came from.
    pub sources: Vec<SessionId>,
    /// When it last changed.
    #[serde(with = "time::serde::rfc3339")]
    pub updated: OffsetDateTime,
    /// When an agent last raised it.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    pub raised: Option<Raised>,
    /// The user's verbatim quote admitting the item, absent in legacy files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// How a later session closed the item, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<NowClosed>,
}

/// The frontmatter of a milestone file, as stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MilestoneFront {
    /// When it happened.
    #[serde(with = "crate::record::nullable_date::required")]
    pub date: Date,
    /// The sessions it came from.
    pub sources: Vec<SessionId>,
    /// When it last changed.
    #[serde(with = "time::serde::rfc3339")]
    pub updated: OffsetDateTime,
}

/// Why the pass refused a memory element; counted in the pass report by
/// code and audited by code only, never with its text (§13.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Refusal {
    /// `memory_invalid`: an unknown kind, or a field empty or past its
    /// bound.
    Invalid,
    /// `memory_unverified`: the quote is not the user's own verbatim span
    /// of the turn named, in this window and in the original transcript.
    Unverified,
    /// `memory_sensitive`: a credential or anything the redactor changes,
    /// or a listed finance word.
    Sensitive,
    /// `memory_inferred`: a `now` text naming a mood its quote does not.
    Inferred,
    /// `memory_undated`: a milestone, an update or a completion with no
    /// real date within a year before and two years after the turn.
    Undated,
    /// `memory_not_stated`: a milestone whose turn does not call it one.
    NotStated,
    /// `memory_unknown`: an update naming no listed `now` item, or a
    /// completion naming no pending candidate of this session.
    Unknown,
    /// The event was reported before its date.
    CloseEarly,
    /// Cancellation was not stated in the quote.
    CloseUnstated,
    /// `memory_pending_full`: the session already holds `MAX_PENDING`
    /// undated candidates.
    PendingFull,
    /// `memory_agent_task`: the model said `owner: agent`, or the quote
    /// asks an agent, the title or text reports a request, or any of them
    /// holds a work reference (§15.5 check 3).
    AgentTask,
    /// `memory_continuation`: the quote is a note on continuing the work,
    /// or a `plan` is dated the turn's local date or the day after (§15.5
    /// check 4).
    Continuation,
    /// `memory_date_unsaid`: the quote has no recognized date.
    DateUnsaid,
    /// `memory_date_mismatch`: the date is outside the quoted range.
    DateMismatch,
    /// `memory_named`: the title or text holds a known user name, or the
    /// text does not call the user "the user" (§15.5 check 7).
    Named,
}

impl Refusal {
    /// The stable code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Invalid => "memory_invalid",
            Self::Unverified => "memory_unverified",
            Self::Sensitive => "memory_sensitive",
            Self::Inferred => "memory_inferred",
            Self::Undated => "memory_undated",
            Self::NotStated => "memory_not_stated",
            Self::Unknown => "memory_unknown",
            Self::CloseEarly => "memory_close_early",
            Self::CloseUnstated => "memory_close_unstated",
            Self::PendingFull => "memory_pending_full",
            Self::AgentTask => "memory_agent_task",
            Self::Continuation => "memory_continuation",
            Self::DateUnsaid => "memory_date_unsaid",
            Self::DateMismatch => "memory_date_mismatch",
            Self::Named => "memory_named",
        }
    }

    /// Whether a refused element is an open step of the session rather
    /// than memory: its title goes to the record's `next` (§15.5, "Where a
    /// refused note goes").
    #[must_use]
    pub fn routes_to_next(self) -> bool {
        matches!(self, Self::AgentTask | Self::Continuation)
    }
}

/// An undated `now` candidate kept in `now_pending` (§15.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    /// Its row id; the model names it `pending-<id>` to date it.
    pub id: i64,
    /// The session it came from.
    pub session: SessionId,
    /// The turn it came from.
    pub message: String,
    /// What it is about: the element's title.
    pub subject: String,
    /// The element's prose.
    pub text: String,
}

/// The profile as the block shows it: its text and the date of the
/// revision it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileView {
    /// `profile.md`, or the committed revision while a journal is open.
    pub text: String,
    /// The day of its last revision; `None` for a file no revision wrote.
    pub as_of: Option<Date>,
}

/// A `now` item or milestone as a model reads it: stem, date and title.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryContext {
    /// Its file stem.
    pub stem: String,
    /// Its date, `YYYY-MM-DD`.
    pub date: String,
    /// Its title.
    pub title: String,
}

/// A pending candidate as the session model reads it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingContext {
    /// `pending-<n>`.
    pub id: String,
    /// What it is about.
    pub subject: String,
}
