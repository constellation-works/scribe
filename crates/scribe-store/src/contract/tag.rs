//! The tag table: which tags exist, their aliases, and how long an entry in
//! each stays fresh.
//!
//! Tags come from `config.toml` (`[tags.<name>]`), merged over the shipped
//! defaults and agent-created `tags.json`. The shipped set includes
//! `decision`, `handoff`, `open-item`, `preferences` and the action tag
//! `standard` and `rule`. Declaring `[tags.<name>]`
//! adds a new tag and overrides only the fields set on a shipped tag. A
//! config word that collides with a shipped name or alias wins: that shipped
//! tag loses the word, and `tag list` warns ("Config tags merge with the
//! shipped set").
//! An action tag's entries are work items a consumer outside scribe picks
//! up; `search` can find them like other entries, subject to its filters. A
//! memory tag configured with `require_evidence = true` (such as `finding`
//! when configured) records an
//! agent's measured or verified result with an evidence pointer: no consumer,
//! no transcript window; `search` can find these entries by words and filter
//! them by tag.
//! A tag's capture rules make it a catcher (2_design.md §15.2: `from`,
//! `route`, `triggers`, `criteria`, `not`, `max_open`): they decide which
//! turns, the user's, the assistant's or both, the session pass may claim
//! under it, and what a claim becomes. `preferences`, `standard` and `rule` ship
//! rules, the shipped values below, and config overrides them field by
//! field; any other catcher is config alone (specs/catchers.md). Pure values
//! and no I/O (STD-02 R5).

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use time::{Date, Duration};

use crate::entry::TagName;

/// The longest `criteria` or `not` text, in characters.
pub const CAPTURE_TEXT_CHARS: usize = 300;

/// A catcher's open-claim cap when `max_open` is unset (2_design.md §15.2).
pub const DEFAULT_MAX_OPEN: u32 = 10;

/// The shipped capture rules: `(tag, route, triggers, criteria, not)`
/// (2_design.md §15.2), every one reading the user's turns. Any other
/// catcher, such as the `idea` and `issue` examples of specs/catchers.md,
/// is config alone.
const SHIPPED_CAPTURE: [(&str, CaptureRoute, &[&str], &str, &str); 2] = [
    (
        "preferences",
        CaptureRoute::Propose,
        &[
            "always",
            "never",
            "should not",
            "from now on",
            "I prefer",
            "by default",
        ],
        "Name the situation, future choice, and what is new in the supplied evidence. Retain a \
         plausible preference of unclear scope and explicitly say whether its reach beyond \
         this task or shift is uncertain. A changed default or narrower exception can \
         qualify.",
        "Exclude acknowledgements, no-choice remarks (like cleaner) and guidance explicitly \
         limited to a task, shift or component. A shift alone is no limit; keep uncertain \
         reach. Omit equivalents shown in evidence; bare references prove nothing. One duty's \
         time bound does not limit another unless linked.",
    ),
    (
        "standard",
        CaptureRoute::Propose,
        &[
            "as a standard",
            "our standard",
            "every repo",
            "all repos",
            "across repos",
            "house style",
            "convention",
        ],
        "A rule for how code or docs are written across {user}'s projects.",
        "A rule for one repository or one change; a preference about how agents talk or work.",
    ),
];

/// The action tags scribe ships: `(name, description, require_quote)`.
const SHIPPED_ACTION_TAGS: [(&str, &str, bool); 1] = [(
    "standard",
    "A rule for how code or docs are written across {user}'s projects, in {user}'s words.",
    true,
)];

/// Historical name of the `finding` tag (no longer shipped by default; kept
/// for approving stored format-10 assistant candidates).
pub const FINDING_TAG: &str = "finding";

/// Why a tag table was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TagError {
    /// Two tags claim the same name or alias, so a `#scribe` naming it would
    /// be ambiguous.
    #[error(
        "tag word '{word}' is claimed by both {first} and {second}; give each tag its own names"
    )]
    Ambiguous {
        /// The name or alias claimed twice.
        word: String,
        /// The first tag claiming it.
        first: String,
        /// The second tag claiming it.
        second: String,
    },
}

/// One effective routing definition, from config or the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagDef {
    /// The tag's name, which is also its directory under `entries/`.
    pub name: TagName,
    /// Other words that name it in a `#scribe` line (`preference`, `pref`).
    pub aliases: Vec<TagName>,
    /// What belongs in it, for the refusal list and `tag list`.
    pub description: Option<String>,
    /// Days after which an entry is due for review; `None` is never.
    pub stale_after_days: Option<NonZeroU32>,
    /// `Some` for an action tag (config `action = true`): its entries are
    /// work items for a consumer, captured with a transcript window.
    pub action: Option<ActionTag>,
    /// An agent entry must quote the user's words verbatim from one of their
    /// typed turns in the session it names (`standard`, `handoff`, or config
    /// `require_quote = true`).
    pub require_quote: bool,
    /// An agent entry must carry an evidence pointer and an as-of date
    /// (config `require_evidence = true`).
    /// Memory tags only; action tags refuse the flag in config.
    pub require_evidence: bool,
    /// Which turns the session pass may turn into a claim under it
    /// (docs/design/0-scribe/2_design.md §11.2): the shipped defaults for its
    /// name, field by field overridden by `[tags.<name>.capture]`. Empty
    /// for a tag with neither, which the pass never captures.
    pub capture: CaptureRules,
}

impl TagDef {
    /// The `review_after` date for an entry created on `created`.
    #[must_use]
    pub fn review_after(&self, created: Date) -> Option<Date> {
        self.stale_after_days
            .and_then(|days| created.checked_add(Duration::days(i64::from(days.get()))))
    }

    /// Whether an agent entry under this tag must carry `--quote` verified
    /// verbatim against one of the user's typed turns in the session it names.
    #[must_use]
    pub fn requires_quote(&self) -> bool {
        self.require_quote || self.action.is_some_and(|action| action.require_quote)
    }
}

/// Whose turns a tag's capture rules read (`from`, 2_design.md §15.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureFrom {
    /// The user's typed turns, with the pass's exclusions.
    User,
    /// The assistant's turns. A claim from one records the speaker, and is
    /// never presented as the user's words.
    Assistant,
    /// Both.
    Both,
}

impl CaptureFrom {
    /// Parse the config token.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            "both" => Some(Self::Both),
            _ => None,
        }
    }

    /// The config token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Both => "both",
        }
    }

    /// Whether a turn by `speaker` is read.
    #[must_use]
    pub fn reads(self, speaker: crate::entry::Speaker) -> bool {
        use crate::entry::Speaker;
        match (self, speaker) {
            (Self::User | Self::Both, Speaker::User)
            | (Self::Assistant | Self::Both, Speaker::Assistant) => true,
            (Self::User, Speaker::Assistant) | (Self::Assistant, Speaker::User) => false,
        }
    }
}

/// What a claim under the tag becomes (`route`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureRoute {
    /// A claim the user settles (§5.3).
    Propose,
    /// The pass writes the entry itself, with no claim: a collector
    /// (§11.6, §15.2).
    Write,
}

impl CaptureRoute {
    /// Parse the config token.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "propose" => Some(Self::Propose),
            "write" => Some(Self::Write),
            _ => None,
        }
    }

    /// The config token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Propose => "propose",
            Self::Write => "write",
        }
    }
}

/// Where a capture-rule field's value came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleOrigin {
    /// scribe's shipped default for the tag.
    Shipped,
    /// `config.toml`, at this 1-based line when known.
    Config {
        /// The line of the key.
        line: Option<usize>,
    },
}

impl RuleOrigin {
    /// `shipped` or `config`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shipped => "shipped",
            Self::Config { .. } => "config",
        }
    }
}

/// One capture-rule field's effective value and its origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule<T> {
    /// The value in force.
    pub value: T,
    /// Where it came from.
    pub origin: RuleOrigin,
}

impl<T> Rule<T> {
    fn shipped(value: T) -> Self {
        Self {
            value,
            origin: RuleOrigin::Shipped,
        }
    }
}

/// A tag's effective capture rules: each field `None` when neither the
/// shipped defaults nor config give it (origin `none`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureRules {
    /// Whose turns are read.
    pub from: Option<Rule<CaptureFrom>>,
    /// What a claim becomes.
    pub route: Option<Rule<CaptureRoute>>,
    /// The trigger phrases (`scribe_tools::text::trigger`); a configured list replaces
    /// the shipped one whole, and an empty one captures nothing.
    pub triggers: Option<Rule<Vec<String>>>,
    /// What qualifies, given to the `session` model.
    pub criteria: Option<Rule<String>>,
    /// What does not, given beside `criteria`.
    pub not: Option<Rule<String>>,
    /// The most open claims the tag may hold ([`DEFAULT_MAX_OPEN`] when
    /// unset), under the store-wide cap.
    pub max_open: Option<Rule<NonZeroU32>>,
}

impl CaptureRules {
    /// The rules scribe ships for the tag named `name`; empty for any other.
    #[must_use]
    pub fn shipped(name: &str) -> Self {
        let name = if name == "rule" { "standard" } else { name };
        SHIPPED_CAPTURE
            .iter()
            .find(|(tag, ..)| *tag == name)
            .map(|(_, route, triggers, criteria, not)| Self {
                from: Some(Rule::shipped(CaptureFrom::User)),
                route: Some(Rule::shipped(*route)),
                triggers: Some(Rule::shipped(
                    triggers
                        .iter()
                        .map(|trigger| (*trigger).to_owned())
                        .collect(),
                )),
                criteria: Some(Rule::shipped((*criteria).to_owned())),
                not: Some(Rule::shipped((*not).to_owned())),
                max_open: None,
            })
            .unwrap_or_default()
    }

    /// The triggers the session pass matches for the tag; `None` for a tag
    /// that is no catcher (no `from`, `route` or `triggers`).
    #[must_use]
    pub fn pass_triggers(&self) -> Option<&[String]> {
        self.from.as_ref()?;
        self.route.as_ref()?;
        self.triggers.as_ref().map(|rule| rule.value.as_slice())
    }

    /// Whose turns the catcher reads, if it is one.
    #[must_use]
    pub fn from(&self) -> Option<CaptureFrom> {
        self.from.as_ref().map(|rule| rule.value)
    }

    /// The most open claims the tag may hold.
    #[must_use]
    pub fn max_open(&self) -> u32 {
        self.max_open
            .as_ref()
            .map_or(DEFAULT_MAX_OPEN, |rule| rule.value.get())
    }

    /// Whether the pass writes a checked claim under the tag as an entry
    /// itself (`route = "write"`, 2_design.md §11.6) rather than opening a
    /// candidate proposal.
    #[must_use]
    pub fn writes(&self) -> bool {
        self.pass_triggers().is_some() && self.route() == Some(CaptureRoute::Write)
    }

    /// The route in force, if any.
    #[must_use]
    pub fn route(&self) -> Option<CaptureRoute> {
        self.route.as_ref().map(|rule| rule.value)
    }
}

/// How an action tag treats agent-written entries
/// (docs/design/0-scribe/2_design.md §4.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionTag {
    /// An agent's entry must quote the user's correction, found verbatim in
    /// one of the user's typed turns of the session it names (`standard`).
    pub require_quote: bool,
    /// Agents ask the user before writing an entry here, instead of writing it
    /// unasked.
    pub ask_first: bool,
}

impl ActionTag {
    /// `ask-first` or `free`, as `tag list` shows it.
    #[must_use]
    pub fn mode(self) -> &'static str {
        if self.ask_first { "ask-first" } else { "free" }
    }
}

/// Effective tags, sorted by name, with no name or alias claimed twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagTable {
    tags: Vec<TagDef>,
}

impl TagTable {
    /// A table of `tags`, refused when a name or alias is claimed twice.
    pub fn new(mut tags: Vec<TagDef>) -> Result<Self, TagError> {
        tags.sort_by(|left, right| left.name.cmp(&right.name));
        let mut claimed: BTreeMap<&str, &str> = BTreeMap::new();
        for tag in &tags {
            for word in std::iter::once(&tag.name).chain(&tag.aliases) {
                if let Some(first) = claimed.insert(word.as_str(), tag.name.as_str()) {
                    return Err(TagError::Ambiguous {
                        word: word.to_string(),
                        first: first.to_owned(),
                        second: tag.name.to_string(),
                    });
                }
            }
        }
        Ok(Self { tags })
    }

    /// The tags scribe ships, sorted by name.
    #[must_use]
    pub fn defaults() -> Self {
        let mut tags: Vec<TagDef> = Self::shipped_preferences()
            .into_iter()
            .chain(Self::shipped_handoff())
            .chain(Self::shipped_rule())
            .chain(Self::shipped(crate::entry::DECISION_TAG))
            .chain(Self::shipped(crate::entry::OPEN_ITEM_TAG))
            .collect();
        for (name, _, _) in SHIPPED_ACTION_TAGS {
            if let Some(def) = Self::shipped_action(name) {
                tags.push(def);
            }
        }
        tags.sort_by(|left, right| left.name.cmp(&right.name));
        Self { tags }
    }

    /// The shipped tag named `name`.
    /// A partial `[tags.<name>]` table inherits the fields it omits from this.
    #[must_use]
    pub fn shipped(name: &str) -> Option<TagDef> {
        match name {
            "preferences" => Self::shipped_preferences(),
            "rule" => Self::shipped_rule(),
            crate::handoff::HANDOFF_TAG => Self::shipped_handoff(),
            crate::entry::DECISION_TAG => Self::shipped_base(
                name,
                &["decisions", "dec"],
                "A decision that outlives its task.",
            ),
            crate::entry::OPEN_ITEM_TAG => Self::shipped_base(
                name,
                &["open-items", "item"],
                "A question or action that waits for {user}.",
            ),
            _ => Self::shipped_action(name),
        }
    }

    /// The shipped `handoff` tag: a memory tag with `require_quote = true`
    /// and no capture rules (2_design.md §16).
    #[must_use]
    pub fn shipped_handoff() -> Option<TagDef> {
        let base = Self::shipped_base(
            crate::handoff::HANDOFF_TAG,
            &[],
            "An agent-written session handoff, recorded on {user}'s request.",
        )?;
        Some(TagDef {
            require_quote: true,
            ..base
        })
    }

    /// The shipped `preferences` tag on its own: aliases `preference` and
    /// `pref`, the shipped description, stale after 180 days.
    #[must_use]
    pub fn shipped_preferences() -> Option<TagDef> {
        let base = Self::shipped_base(
            "preferences",
            &["preference", "pref"],
            "A standing rule {user} wants agents to follow.",
        )?;
        Some(TagDef {
            stale_after_days: NonZeroU32::new(180),
            capture: CaptureRules::shipped("preferences"),
            ..base
        })
    }

    /// The shipped operating rule tag, with the same capture settings as standard.
    #[must_use]
    pub fn shipped_rule() -> Option<TagDef> {
        let base = Self::shipped_base(
            "rule",
            &["rules"],
            "An operating rule for agents across sessions and hosts, in the user's words: what to do or never do, where it applies, and its source. A rule for how code or docs are written is a standard.",
        )?;
        Some(TagDef {
            capture: CaptureRules::shipped("rule"),
            ..base
        })
    }

    /// The shipped action tag named `name`, as scribe defines it.
    #[must_use]
    pub fn shipped_action(name: &str) -> Option<TagDef> {
        let &(inner_name, description, require_quote) = SHIPPED_ACTION_TAGS
            .iter()
            .find(|(other_name, _, _)| *other_name == name)?;
        let base = Self::shipped_base(inner_name, &[], description)?;
        Some(TagDef {
            action: Some(ActionTag {
                require_quote,
                ask_first: false,
            }),
            require_quote,
            capture: CaptureRules::shipped(inner_name),
            ..base
        })
    }

    /// The parsed name, aliases and description of a shipped tag, with every
    /// other field at its unset default: no review interval, no action, no
    /// quote or evidence requirement, and no capture rules. A shipped
    /// constructor states its non-default settings over this. `None` when the
    /// name or an alias is not a valid tag name.
    fn shipped_base(name: &str, aliases: &[&str], description: &str) -> Option<TagDef> {
        Some(TagDef {
            name: name.parse().ok()?,
            aliases: aliases
                .iter()
                .map(|alias| alias.parse())
                .collect::<Result<_, _>>()
                .ok()?,
            description: Some(description.to_owned()),
            stale_after_days: None,
            action: None,
            require_quote: false,
            require_evidence: false,
            capture: CaptureRules::default(),
        })
    }

    /// The action settings of the tag named `name`, or `None` for a memory
    /// tag or an unknown one.
    #[must_use]
    pub fn action(&self, name: &TagName) -> Option<ActionTag> {
        self.get(name).and_then(|def| def.action)
    }

    /// Whether the tag named `name` requires an evidence pointer on an
    /// agent entry (a config `require_evidence = true` memory tag).
    #[must_use]
    pub fn require_evidence(&self, name: &TagName) -> bool {
        self.get(name).is_some_and(|def| def.require_evidence)
    }

    /// The tags, sorted by name.
    #[must_use]
    pub fn tags(&self) -> &[TagDef] {
        &self.tags
    }

    /// The tag with this exact name.
    #[must_use]
    pub fn get(&self, name: &TagName) -> Option<&TagDef> {
        self.tags.iter().find(|tag| &tag.name == name)
    }

    /// The tag a word in a `#scribe` line names: its name or an alias,
    /// compared case-insensitively.
    #[must_use]
    pub fn resolve(&self, word: &str) -> Option<&TagDef> {
        let word = word.trim().to_lowercase();
        self.tags.iter().find(|tag| {
            tag.name.as_str() == word || tag.aliases.iter().any(|name| name.as_str() == word)
        })
    }
}

/// A tag created through a CLI write, persisted in tags.json.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreTag {
    /// Canonical name.
    pub name: TagName,
    /// Alternate names.
    pub aliases: Vec<TagName>,
    /// Redacted description.
    pub description: String,
    /// Optional review interval.
    #[serde(deserialize_with = "crate::record::nullable")]
    pub stale_after_days: Option<NonZeroU32>,
    /// Creator, always an agent.
    pub author: crate::Author,
    /// Last updater, or null.
    #[serde(deserialize_with = "crate::record::nullable")]
    pub updated_by: Option<crate::Author>,
    /// Creation time.
    #[serde(with = "time::serde::rfc3339")]
    pub created: time::OffsetDateTime,
    /// Last change.
    #[serde(with = "time::serde::rfc3339")]
    pub updated: time::OffsetDateTime,
}

impl StoreTag {
    /// Its routing definition.
    #[must_use]
    pub fn definition(&self) -> TagDef {
        TagDef {
            name: self.name.clone(),
            aliases: self.aliases.clone(),
            description: Some(self.description.clone()),
            stale_after_days: self.stale_after_days,
            action: None,
            require_quote: false,
            require_evidence: false,
            capture: CaptureRules::default(),
        }
    }
}
