//! The metadata every stored record carries in its frontmatter: where it was
//! recorded (`project`, `provider`, `host`), what it is about (`topics`) and
//! what it mentions (`related`), plus list selection shared by every record
//! kind.
//!
//! Pure values with validating constructors (STD-02 R14) and no I/O
//! (STD-02 R5): like every contract, it imports nothing from `db/` or
//! `repository/` (`scripts/check-dependency-direction.sh`). The serde shapes
//! are what `scribe.db` rows hold and exports write as frontmatter, so a
//! field is never renamed or retyped without a database migration
//! (`driver/sqlite/schema/mod.rs`'s `MIGRATIONS`) and, for an exported shape,
//! a `FORMAT` bump (`codec/mod.rs`).

/// `review_after` and other calendar dates: `YYYY-MM-DD`, `null` when
/// absent, the key always present.
pub mod nullable_date {
    /// A calendar date whose key must hold one: `YYYY-MM-DD`, never `null`.
    pub mod required {
        use serde::{Deserialize, Deserializer, Serializer};
        use time::Date;

        /// Write `date` as `YYYY-MM-DD`.
        pub fn serialize<S: Serializer>(date: &Date, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str(&super::format(*date))
        }

        /// Read a `YYYY-MM-DD` date.
        pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
            let text = String::deserialize(deserializer)?;
            Date::parse(&text, super::FORMAT).map_err(serde::de::Error::custom)
        }
    }

    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;
    use time::format_description::BorrowedFormatItem;
    use time::macros::format_description;

    pub(crate) const FORMAT: &[BorrowedFormatItem<'static>] =
        format_description!("[year]-[month]-[day]");

    /// Render a date as `YYYY-MM-DD`.
    pub fn format(date: Date) -> String {
        date.format(FORMAT).unwrap_or_else(|_| date.to_string())
    }

    /// Serialize an optional date as `YYYY-MM-DD` or `null`.
    pub fn serialize<S: Serializer>(date: &Option<Date>, serializer: S) -> Result<S::Ok, S::Error> {
        match date {
            Some(date) => serializer.serialize_str(&format(*date)),
            None => serializer.serialize_none(),
        }
    }

    /// Deserialize `YYYY-MM-DD` or `null` into an optional date.
    ///
    /// # Errors
    ///
    /// When the text is not a `YYYY-MM-DD` date.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Date>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|text| Date::parse(&text, FORMAT).map_err(serde::de::Error::custom))
            .transpose()
    }
}

use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use std::num::NonZeroUsize;
use std::str::FromStr;
use time::{Date, OffsetDateTime};

/// The user channel's author name in stores before format 23, read as
/// [`Author::user`].
const LEGACY_USER_NAME: &str = "daniel";

/// Why a value was rejected as record metadata.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    /// A project, provider or host was empty, too long or had whitespace.
    #[error(
        "invalid {what} '{value}': use 1-{max} characters with no spaces or control characters",
        max = Label::MAX_CHARS
    )]
    InvalidLabel {
        /// Which field: `project`, `provider` or `host`.
        what: &'static str,
        /// The rejected value.
        value: String,
    },
    /// A topic was not lowercase kebab-case.
    #[error(
        "invalid topic '{0}': use 1-{max} lowercase letters or digits in words joined by '-', such as ci or crew-routing",
        max = Topic::MAX_CHARS
    )]
    InvalidTopic(String),
    /// More topics than [`Topics::MAX`], or one repeated.
    #[error("a record carries at most {max} distinct topics; got {0}", max = Topics::MAX)]
    InvalidTopics(String),
    /// A related reference did not have a known `kind:` prefix and a target.
    #[error(
        "invalid related reference '{0}': expected task:<id>, pr:<owner>/<repo>#<n>, repo:<slug>, session:<id>, doc:<repo>/<path>#<anchor> or proposal:p-<n>"
    )]
    InvalidRelated(String),
    /// An author name was not 1-40 lowercase letters, digits, `.`, `_` or `-`.
    #[error(
        "invalid author name '{0}': use 1-{max} lowercase letters, digits, '.', '_' or '-'",
        max = AuthorName::MAX_CHARS
    )]
    InvalidAuthor(String),
    /// A seat role was blank, too long, or not one line. The value is not
    /// echoed: it may hold the line breaks being refused.
    #[error(
        "invalid role: use 1-{max} characters on one line, with words separated by spaces and no tabs, line breaks or other control characters",
        max = Role::MAX_CHARS
    )]
    InvalidRole,
}

/// Through which channel a record was written (2_design.md §3). `kind`
/// means the channel, not a claimed identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthorKind {
    /// A typed `#scribe` turn: the user's own words. Stores before format
    /// 23 wrote it `daniel`, which still reads as this kind.
    #[serde(alias = "daniel")]
    User,
    /// A CLI write verb, named by its `--author`.
    Agent,
    /// scribe's own routine (proposals and activity changes only).
    Scribe,
}

impl AuthorKind {
    /// The canonical lowercase token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
            Self::Scribe => "scribe",
        }
    }
}

/// An author's name: lowercase `[a-z0-9._-]`, 1-40 characters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AuthorName(String);

impl AuthorName {
    /// The longest name accepted, in characters.
    pub const MAX_CHARS: usize = 40;

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this name belongs to a non-agent channel (`user`, the name
    /// stores before format 23 gave it, or scribe's routine: `scribe` and
    /// its `consistency`, `session-pass` and `tag-retired` names), so a CLI
    /// write verb recording `kind: agent` may never use it. Reads still
    /// accept it as a filter.
    #[must_use]
    pub fn is_reserved(&self) -> bool {
        matches!(
            self.0.as_str(),
            "user" | LEGACY_USER_NAME | "scribe" | "consistency" | "session-pass" | "tag-retired"
        )
    }
}

impl AuthorName {
    /// The name as stores since format 23 write it: `daniel`, the user's
    /// name before, reads as `user`, so a filter written before still
    /// selects the user's records. Any other name is itself.
    #[must_use]
    pub fn current(self) -> Self {
        if self.0 == LEGACY_USER_NAME {
            Self(String::from("user"))
        } else {
            self
        }
    }
}

impl TryFrom<String> for AuthorName {
    type Error = RecordError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let valid = !value.is_empty()
            && value.len() <= Self::MAX_CHARS
            && value.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'-')
            });
        if valid {
            Ok(Self(value))
        } else {
            Err(RecordError::InvalidAuthor(value))
        }
    }
}

impl FromStr for AuthorName {
    type Err = RecordError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s.to_owned())
    }
}

impl fmt::Display for AuthorName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<AuthorName> for String {
    fn from(name: AuthorName) -> Self {
        name.0
    }
}

/// Who wrote a record or a change: `{kind, name}` (store format 4).
///
/// Read through [`StoredAuthor`], so a user author stored before format 23
/// (`{kind: daniel, name: daniel}`) reads as [`Author::user`] in every
/// document, and the next write persists `user`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "StoredAuthor")]
pub struct Author {
    /// The channel.
    pub kind: AuthorKind,
    /// `user`, the agent's `--author`, or the routine's name.
    pub name: AuthorName,
}

impl Author {
    /// The user, through a typed `#scribe` turn.
    #[must_use]
    pub fn user() -> Self {
        Self {
            kind: AuthorKind::User,
            name: AuthorName(String::from("user")),
        }
    }

    /// An agent or a person at a terminal, through a CLI write verb's
    /// `--author <name>`.
    #[must_use]
    pub fn agent(name: AuthorName) -> Self {
        Self {
            kind: AuthorKind::Agent,
            name,
        }
    }

    /// The assistant of a cataloged session, whose turn the user kept by
    /// approving a session-pass candidate: an agent-channel author, since
    /// the words are the assistant's and the transcript names no crew.
    #[must_use]
    pub fn assistant() -> Self {
        Self {
            kind: AuthorKind::Agent,
            name: AuthorName(String::from("assistant")),
        }
    }

    /// scribe's session pass, proposing unmarked user statements.
    #[must_use]
    pub fn session_pass() -> Self {
        Self {
            kind: AuthorKind::Scribe,
            name: AuthorName(String::from("session-pass")),
        }
    }

    /// scribe's annotation cataloging at `Stop` (2_design.md §14.4): the
    /// `stated_by` of an entry whose content is scribe's statement of a
    /// turn the user marked with `#scribe`.
    #[must_use]
    pub fn annotation() -> Self {
        Self {
            kind: AuthorKind::Scribe,
            name: AuthorName(String::from("annotation")),
        }
    }

    /// scribe's consistency routine.
    #[must_use]
    pub fn consistency() -> Self {
        Self {
            kind: AuthorKind::Scribe,
            name: AuthorName(String::from("consistency")),
        }
    }

    /// scribe's retired-tag cleanup, closing open candidates whose tag is no
    /// longer in the tag table (2_design.md §11.3).
    #[must_use]
    pub fn tag_retired() -> Self {
        Self {
            kind: AuthorKind::Scribe,
            name: AuthorName(String::from("tag-retired")),
        }
    }
}

impl From<StoredAuthor> for Author {
    fn from(stored: StoredAuthor) -> Self {
        if stored.kind == AuthorKind::User && stored.name.as_str() == LEGACY_USER_NAME {
            return Self::user();
        }
        Self {
            kind: stored.kind,
            name: stored.name,
        }
    }
}

impl fmt::Display for Author {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind.as_str(), self.name)
    }
}

/// An author as stored, before the pre-format-23 user name is mapped.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredAuthor {
    kind: AuthorKind,
    name: AuthorName,
}

/// A short single-token label: the project slug, the provider, the host.
///
/// One token because the piped output form is one tab-separated line per
/// record (STD-01 R9): a tab or line break would split a record.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Label(String);

impl Label {
    /// The longest label accepted, in characters.
    pub const MAX_CHARS: usize = 128;

    /// `text` made into a label: each whitespace or control character
    /// becomes `-` and it is cut to [`Label::MAX_CHARS`]; an empty result is
    /// `fallback`. For values read from the host (its name, a directory
    /// name) that must become a label rather than be refused.
    #[must_use]
    pub fn sanitized(text: &str, fallback: &str) -> Self {
        let clean = |token: &str| -> String {
            token
                .chars()
                .map(|ch| {
                    if ch.is_whitespace() || ch.is_control() {
                        '-'
                    } else {
                        ch
                    }
                })
                .take(Self::MAX_CHARS)
                .collect()
        };
        let label = clean(text);
        if label.is_empty() {
            let fallback = clean(fallback);
            Self(if fallback.is_empty() {
                String::from("-")
            } else {
                fallback
            })
        } else {
            Self(label)
        }
    }

    fn parse_as(what: &'static str, value: String) -> Result<Self, RecordError> {
        let chars = value.chars().count();
        let valid = (1..=Self::MAX_CHARS).contains(&chars)
            && !value
                .chars()
                .any(|ch| ch.is_whitespace() || ch.is_control());
        if valid {
            Ok(Self(value))
        } else {
            Err(RecordError::InvalidLabel { what, value })
        }
    }

    /// The label text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Label {
    type Error = RecordError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse_as("label", value)
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<Label> for String {
    fn from(label: Label) -> Self {
        label.0
    }
}

/// A group seat's role (`captain`, `copy editor`): one line of at most
/// [`Role::MAX_CHARS`] characters.
///
/// A SessionStart hook states the role inside a context line, so a role
/// stays one line: its only whitespace is the ASCII space, and it has no
/// control characters. Unlike a [`Label`] it may hold spaces between words,
/// but not before or after them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role(String);

impl Role {
    /// The longest role accepted, in characters: a [`Label`]'s bound.
    pub const MAX_CHARS: usize = Label::MAX_CHARS;

    /// The role text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Role {
    type Error = RecordError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let valid = (1..=Self::MAX_CHARS).contains(&value.chars().count())
            && value.trim() == value
            && value
                .chars()
                .all(|ch| ch == ' ' || !(ch.is_whitespace() || ch.is_control()));
        if valid {
            Ok(Self(value))
        } else {
            Err(RecordError::InvalidRole)
        }
    }
}

impl FromStr for Role {
    type Err = RecordError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s.to_owned())
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The repository slug a record belongs to (`orbit`,
/// `constellation-works/scribe`), or `global`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Project(Label);

impl Project {
    /// A record not tied to a repository.
    pub const GLOBAL: &'static str = "global";

    /// `text` made into a project label, as [`Label::sanitized`]; empty is
    /// [`Project::GLOBAL`].
    #[must_use]
    pub fn sanitized(text: &str) -> Self {
        Self(Label::sanitized(text, Self::GLOBAL))
    }

    /// The project text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for Project {
    type Error = RecordError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Label::parse_as("project", value).map(Self)
    }
}

impl FromStr for Project {
    type Err = RecordError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s.to_owned())
    }
}

impl fmt::Display for Project {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<Project> for String {
    fn from(project: Project) -> Self {
        project.0.into()
    }
}

/// A filter label: lowercase kebab-case words such as `ci` or
/// `crew-routing`. Distinct from a tag, which names where an entry goes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Topic(String);

impl Topic {
    /// The longest topic accepted, in characters.
    pub const MAX_CHARS: usize = 40;

    /// The topic text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Topic {
    type Error = RecordError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if is_kebab(&value, Self::MAX_CHARS) {
            Ok(Self(value))
        } else {
            Err(RecordError::InvalidTopic(value))
        }
    }
}

impl FromStr for Topic {
    type Err = RecordError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s.to_owned())
    }
}

impl fmt::Display for Topic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<Topic> for String {
    fn from(topic: Topic) -> Self {
        topic.0
    }
}

/// A record's topics: at most [`Topics::MAX`], none repeated, in the order
/// they were given.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Topic>", into = "Vec<Topic>")]
pub struct Topics(Vec<Topic>);

impl Topics {
    /// The most topics one record carries.
    pub const MAX: usize = 5;

    /// The topics, in order.
    #[must_use]
    pub fn as_slice(&self) -> &[Topic] {
        &self.0
    }

    /// Whether `topic` is one of them.
    #[must_use]
    pub fn contains(&self, topic: &Topic) -> bool {
        self.0.contains(topic)
    }
}

impl TryFrom<Vec<Topic>> for Topics {
    type Error = RecordError;

    fn try_from(topics: Vec<Topic>) -> Result<Self, Self::Error> {
        let repeated = topics
            .iter()
            .enumerate()
            .any(|(index, topic)| topics[..index].contains(topic));
        if topics.len() > Self::MAX || repeated {
            let listed: Vec<&str> = topics.iter().map(Topic::as_str).collect();
            return Err(RecordError::InvalidTopics(listed.join(", ")));
        }
        Ok(Self(topics))
    }
}

impl From<Topics> for Vec<Topic> {
    fn from(topics: Topics) -> Self {
        topics.0
    }
}

/// What a [`Related`] reference points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RelatedKind {
    /// An Orbit task.
    Task,
    /// A pull request, `<owner>/<repo>#<n>`.
    Pr,
    /// A repository slug.
    Repo,
    /// Another session record.
    Session,
    /// A document section, `<repo>/<path>#<anchor>`.
    Doc,
    /// A proposal by its canonical id.
    Proposal,
}

impl RelatedKind {
    fn from_prefix(prefix: &str) -> Option<Self> {
        match prefix {
            "task" => Some(Self::Task),
            "pr" => Some(Self::Pr),
            "repo" => Some(Self::Repo),
            "session" => Some(Self::Session),
            "doc" => Some(Self::Doc),
            "proposal" => Some(Self::Proposal),
            _ => None,
        }
    }

    /// The `kind:` prefix, without the colon.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Pr => "pr",
            Self::Repo => "repo",
            Self::Session => "session",
            Self::Doc => "doc",
            Self::Proposal => "proposal",
        }
    }
}

/// A reference a record mentions: `task:<id>`, `pr:<owner>/<repo>#<n>`,
/// `repo:<slug>`, `session:<id>`, `doc:<repo>/<path>#<anchor>` or
/// `proposal:p-<n>`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Related {
    kind: RelatedKind,
    target: String,
}

impl Related {
    /// The `session:deleted` reference a forgotten session leaves behind.
    pub fn deleted_session() -> Self {
        Self {
            kind: RelatedKind::Session,
            target: String::from("deleted"),
        }
    }

    /// What it points at.
    #[must_use]
    pub fn kind(&self) -> RelatedKind {
        self.kind
    }

    /// The part after the `kind:` prefix.
    #[must_use]
    pub fn target(&self) -> &str {
        &self.target
    }
}

impl TryFrom<String> for Related {
    type Error = RecordError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let parsed = value.split_once(':').and_then(|(prefix, target)| {
            let kind = RelatedKind::from_prefix(prefix)?;
            let ok = !target.is_empty()
                && target.chars().count() <= Label::MAX_CHARS
                && !target
                    .chars()
                    .any(|ch| ch.is_whitespace() || ch.is_control())
                && (kind != RelatedKind::Doc || doc_target(target))
                && (kind != RelatedKind::Proposal || proposal_number(target).is_some());
            ok.then(|| Self {
                kind,
                target: target.to_owned(),
            })
        });
        parsed.ok_or(RecordError::InvalidRelated(value))
    }
}

impl FromStr for Related {
    type Err = RecordError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s.to_owned())
    }
}

impl fmt::Display for Related {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind.as_str(), self.target)
    }
}

impl From<Related> for String {
    fn from(related: Related) -> Self {
        related.to_string()
    }
}

/// A list's or search's `--since`/`--until`: calendar days, both ends
/// included. A record matches when a day it covers falls in the range: an
/// instant on that day, or a span (a session, a segment) that overlaps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateRange {
    /// The first day kept.
    pub since: Option<Date>,
    /// The last day kept.
    pub until: Option<Date>,
}

impl DateRange {
    /// The range from `since` to `until`.
    ///
    /// # Errors
    ///
    /// The usage message when it ends before it starts.
    pub fn checked(since: Option<Date>, until: Option<Date>) -> std::result::Result<Self, String> {
        if let (Some(since), Some(until)) = (since, until)
            && until < since
        {
            return Err(format!(
                "--until {} is before --since {}; give a range that ends on or after it starts",
                Self::day(until),
                Self::day(since)
            ));
        }
        Ok(Self { since, until })
    }

    /// A day as `YYYY-MM-DD`.
    #[must_use]
    pub fn day(date: Date) -> String {
        nullable_date::format(date)
    }

    /// Whether `at`'s day (in its own offset) is in the range.
    #[must_use]
    pub fn contains(&self, at: OffsetDateTime) -> bool {
        self.overlaps(at, at)
    }

    /// Whether the span from `from` to `to` has a day in the range. A span
    /// given backwards is read forwards.
    #[must_use]
    pub fn overlaps(&self, from: OffsetDateTime, to: OffsetDateTime) -> bool {
        let (first, last) = if from <= to {
            (from.date(), to.date())
        } else {
            (to.date(), from.date())
        };
        self.since.is_none_or(|since| last >= since)
            && self.until.is_none_or(|until| first <= until)
    }
}

/// What a listing found: the records returned and how many matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing<T> {
    /// The matching records, in the listing's order, cut to its limit.
    pub items: Vec<T>,
    /// How many records matched before the limit was applied.
    pub total: usize,
}

impl<T> Listing<T> {
    /// Keep the records `keep` accepts, in their given order, then cut to
    /// `limit`. The filter applies before the limit, and `total` counts every
    /// match, so a cut list can say how much it left out (STD-01 R33, R34).
    pub fn select(items: Vec<T>, keep: impl Fn(&T) -> bool, limit: Option<NonZeroUsize>) -> Self {
        let mut items: Vec<T> = items.into_iter().filter(|item| keep(item)).collect();
        let total = items.len();
        if let Some(limit) = limit {
            items.truncate(limit.get());
        }
        Self { items, total }
    }

    /// Whether the limit left matching records out (STD-01 R34).
    #[must_use]
    pub fn truncated(&self) -> bool {
        self.items.len() < self.total
    }
}

/// Lowercase letters and digits in words joined by single hyphens.
pub fn is_kebab(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn doc_target(target: &str) -> bool {
    target.split_once('#').is_some_and(|(location, anchor)| {
        !anchor.is_empty()
            && !anchor.contains('#')
            && location
                .split_once('/')
                .is_some_and(|(repo, path)| !repo.is_empty() && !path.is_empty())
    })
}

/// Parse a calendar day, `YYYY-MM-DD`.
///
/// # Errors
///
/// A message naming the text and the expected form.
pub fn parse_day(text: &str) -> std::result::Result<Date, String> {
    Date::parse(text, nullable_date::FORMAT)
        .map_err(|_| format!("{text:?} is not a date in the form YYYY-MM-DD"))
}

/// Deserialize an `Option` whose key must be present: `null` is `None`, a
/// missing key is an error. serde treats a missing `Option` field as `None`
/// unless the field names its own deserializer, which this is; a record
/// with a missing frontmatter key is refused, not defaulted.
pub fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// Parse the canonical proposal id shared by references and proposal records.
pub(crate) fn proposal_number(value: &str) -> Option<std::num::NonZeroU64> {
    value
        .strip_prefix("p-")
        .filter(|name| name.bytes().all(|byte| byte.is_ascii_digit()) && !name.starts_with('0'))
        .and_then(|name| name.parse().ok())
}
