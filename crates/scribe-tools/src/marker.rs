//! `#scribe` lines: finding them in a typed turn, and the model-free
//! settling commands (docs/design/0-scribe/2_design.md §4.1, §4.2, §14).
//!
//! [`lines`] reads a prompt line by line. A line is a `#scribe` line when it
//! starts with `#scribe` (after optional leading whitespace) and is not inside
//! a code fence or a blockquote, the markup he writes to mention text rather
//! than say it. Text he pastes is his: a `<pasted_content>` block's lines are
//! read like the rest of his turn, its tags left out (4_decisions.md, "Text
//! Daniel pastes into his own turn is his"). A bare `#decision` or any other
//! hashtag is not one.
//!
//! Since §14 step 2 a `#scribe` line records nothing here: like a marker
//! inside a sentence it marks the turn, and the same turn's `Stop` catalogs
//! it with a statement and his quoted words (`crate::annotation`). The
//! grammar of forms 1 to 3 and the referent call are gone. Only form 4 is
//! parsed here, a whole line, model-free:
//!
//! 4. `#scribe approve|reject <p-id>` · `#scribe retire|forget <entry-id>` ·
//!    `#scribe forget <session-id>` (`s-<n>`, or a provider-id prefix; §15.7)
//!
//! It parses to a [`Settling`] (scribe-core's `consistency::settle` applies it).
//! A settling verb with the wrong kind of id is refused,
//! never read as a marker, and so is [`GLOBAL_OPENER`] on a settling line.
//!
//! Pure functions over text: no I/O (STD-02 R5).

pub mod control;

use scribe_store::ProposalId;
use scribe_store::TagTable;
use scribe_store::entry::{EntryId, TagName};
use scribe_store::record::{Topic, Topics};
use scribe_store::session::SessionId;
use std::borrow::Cow;
use std::fmt;

/// The marker that opens a `#scribe` line, or marks a turn anywhere in a
/// sentence (§14.1).
pub const MARKER: &str = "#scribe";

/// The opener that records the entry with `project: global` instead of the
/// cwd's project, in place of [`MARKER`]. It is not a topic hashtag and not
/// a tag.
pub const GLOBAL_OPENER: &str = "#scribe/global";

/// Verbs that settle a proposal or hide an entry (form 4).
pub(crate) const SETTLING: [&str; 4] = ["approve", "reject", "retire", "forget"];

/// The group lengths of a UUID, which a Claude Code or Codex session id is.
const UUID_GROUPS: [usize; 5] = [8, 4, 4, 4, 12];

/// The most markers one turn may hold; a fourth is refused
/// [`MarkProblem::TooMany`] before any model call (§14.5).
pub const MAX_MARKS: usize = 3;

/// What a word after a marker sheds at its end.
const PUNCTUATION: [char; 9] = [':', ',', '.', ';', '!', '?', ')', ']', '}'];

/// The prepositions before the tag that ends a folded form 2 or 3 line.
const PREPOSITIONS: [&str; 3] = ["to", "in", "under"];

/// The optional determiners before that tag.
const DETERMINERS: [&str; 2] = ["my", "the"];

/// Built-in settings commands whose args are a value Claude Code writes into a
/// setting (`/model claude-haiku-5-5`), not words Daniel says. Their args are
/// never his turn: a typed `/model` and one the desktop app writes when another
/// session changes the model leave the same line, so origin cannot tell them
/// apart.
const SETTINGS_COMMANDS: &[&str] = &[
    "/config",
    "/effort",
    "/fast",
    "/model",
    "/output-style",
    "/permissions",
];

/// Why a settling line was not applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A settling verb whose id is not the kind it takes.
    BadId {
        /// The verb as typed, lowercased.
        verb: String,
        /// What it takes, for the reply.
        expected: &'static str,
    },
    /// [`GLOBAL_OPENER`] on a settling line, which records no entry.
    MarkerNotOnEntry,
}

impl Refusal {
    /// The stable code the audit log and the reply carry (STD-01 R19).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadId { .. } | Self::MarkerNotOnEntry => "unparsed_instruction",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadId { verb, expected } => write!(f, "#scribe {verb} takes {expected}"),
            Self::MarkerNotOnEntry => write!(
                f,
                "{GLOBAL_OPENER} records an entry for every repository; a settling line takes #scribe"
            ),
        }
    }
}

/// A settling line that was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The line's number within the prompt, from 1.
    pub line: u32,
    /// The whole line exactly as typed.
    pub said: String,
    /// Why.
    pub reason: Refusal,
}

impl Refused {
    /// The text the hook echoes.
    #[must_use]
    pub fn message(&self) -> String {
        self.reason.to_string()
    }
}

/// A form-4 line: settle a proposal, or hide or blank an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settling {
    /// The line's number within the prompt, from 1.
    pub line: u32,
    /// The whole line exactly as typed.
    pub said: String,
    /// What it does.
    pub action: Settle,
}

/// The result for one settling line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parsed {
    /// It settles a proposal or changes an entry's status (form 4).
    Settle(Settling),
    /// It was refused.
    Refused(Refused),
}

impl Parsed {
    /// The line's number within the prompt.
    #[must_use]
    pub fn line(&self) -> u32 {
        match self {
            Self::Settle(settling) => settling.line,
            Self::Refused(refused) => refused.line,
        }
    }
}

/// A settling instruction (form 4): `#scribe approve|reject <p-id>` or
/// `#scribe retire|forget <entry-id>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settle {
    /// Apply a proposal: its older entry becomes `superseded` (or `retired`
    /// for a stale proposal).
    Approve(ProposalId),
    /// Close a proposal for good; its pair is never proposed again.
    Reject(ProposalId),
    /// Hide an entry from answers; it stays on disk.
    Retire(EntryId),
    /// Blank an entry's text for good; its id, cite and status stay.
    Forget(EntryId),
    /// Erase a session's stored record and sources (`s-<n>`, its provider
    /// id or a unique prefix of it, which the store resolves), leaving an
    /// id-only tombstone. Open claims sourced from it are withdrawn, citing
    /// entries are detached, and handoffs naming it are deleted
    /// (2_design.md §15.7). The store applies it
    /// (`ProposalVerbs::settle` in scribe-core).
    ForgetSession(SessionId),
    /// Try the literal dotted selector first, then its punctuation-free form.
    ForgetSessionDotted(SessionId, SessionId),
    /// A dotted session selector that could also be a punctuated entry id.
    ForgetEntryDotted(SessionId, EntryId),
}

impl Settle {
    /// The id the instruction names, as typed.
    #[must_use]
    pub fn target(&self) -> String {
        match self {
            Self::Approve(id) | Self::Reject(id) => id.to_string(),
            Self::Retire(id) | Self::Forget(id) => id.to_string(),
            Self::ForgetSession(id) | Self::ForgetSessionDotted(id, _) => id.to_string(),
            Self::ForgetEntryDotted(id, _) => id.to_string(),
        }
    }
}

/// Why a marker is refused before any model call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkProblem {
    /// A settling verb after a marker inside a sentence: settling needs
    /// its own line (§14.1).
    Settling,
    /// `#scribe/<word>` with a word other than `global`.
    BadOpener,
    /// A marker past [`MAX_MARKS`] in one turn.
    TooMany,
}

impl MarkProblem {
    /// The refusal code it is recorded and audited with.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Settling | Self::BadOpener => "unparsed_instruction",
            Self::TooMany => "too_many_marks",
        }
    }

    /// Why, for Daniel's echo.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Settling => String::from(
                "settling needs its own line: #scribe approve|reject <p-id> or #scribe retire|forget <entry-id>",
            ),
            Self::BadOpener => format!("only {MARKER} and {GLOBAL_OPENER} mark a message"),
            Self::TooMany => format!("at most {MAX_MARKS} #scribe markers in one message"),
        }
    }
}

/// One `#scribe` marker of a typed turn (§14.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// Its number in the turn, from 1, in text order.
    pub number: u32,
    /// The line it is on, from 1, as `capture::lines` numbers lines.
    pub line: u32,
    /// That line as typed.
    pub said: String,
    /// It was `#scribe/global`: the entry's project is `global`.
    pub global: bool,
    /// The word right after it, lowercased and without a trailing `:`,
    /// when there is one; a hint only when it names a tag ([`Mark::hint`]).
    pub word: Option<String>,
    /// For a marker that opens its line, the last word after `to`, `in` or
    /// `under` (and an optional `my` or `the`) at the end of the line: the
    /// tag of a folded form 2 or 3 (`#scribe add this to preferences`).
    pub tail: Option<String>,
    /// Hashtags after it on its line: the entry's topics.
    pub topics: Topics,
    /// Why it is refused before any call; `None` for a marker the model
    /// reads.
    pub problem: Option<MarkProblem>,
}

impl Mark {
    /// The tag its next word names (a tag or an alias), else the tag its
    /// line ends with ([`Mark::tail`]), which the model may not change;
    /// `None` when neither names one.
    #[must_use]
    pub fn hint<'a>(&self, tags: &'a TagTable) -> Option<&'a TagName> {
        [self.word.as_deref(), self.tail.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|word| tags.resolve(word))
            .map(|def| &def.name)
            .next()
    }
}

/// A harness paste tag found by [`next_paste_tag`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PasteTag {
    Open,
    Close,
}

/// Every settling line of `prompt` (form 4), in order, parsed. A `#scribe`
/// line that does not open with a settling verb is a marker, not a command,
/// and is not here (`crate::annotation::marks` has it).
#[must_use]
pub fn scan(prompt: &str) -> Vec<Parsed> {
    lines(prompt)
        .into_iter()
        .filter_map(|(line, said)| parse(line, &said))
        .collect()
}

/// Whether `said`, a `#scribe` line, is a settling command (form 4) rather
/// than a marker.
#[must_use]
pub fn settles(said: &str) -> bool {
    parse(0, said).is_some()
}

/// The instruction lines of `prompt`, unparsed: `(number from 1, the line
/// as typed)`. Lines in code fences and blockquotes are skipped; a pasted
/// block's lines are read as his. Empty for a prompt with no `#scribe` line, which
/// is most of them.
#[must_use]
pub fn lines(prompt: &str) -> Vec<(u32, Cow<'_, str>)> {
    plain_lines(prompt)
        .into_iter()
        .filter(|(_, line)| is_instruction(line.trim_start()))
        .collect()
}

/// The lines of `prompt` that are typed text: `(number from 1, the line
/// without its `\r`)`, every line inside a code fence (and the fence lines
/// themselves) and a blockquote line left out. A `<pasted_content>` block's
/// lines are his words like any other: only its tags are left out, and a
/// line holding nothing but a tag is dropped.
#[must_use]
pub fn plain_lines(prompt: &str) -> Vec<(u32, Cow<'_, str>)> {
    let mut found = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut pasting = false;
    for (index, raw) in prompt.split('\n').enumerate() {
        let Some(line) = without_paste_tags(raw.strip_suffix('\r').unwrap_or(raw), &mut pasting)
        else {
            continue;
        };
        let trimmed = line.trim_start();
        if let Some((mark, len)) = fence {
            if fence_marker(trimmed).is_some_and(|(ch, other_len)| ch == mark && other_len >= len)
                && trimmed.trim_start_matches(mark).trim().is_empty()
            {
                fence = None;
            }
            continue;
        }
        if let Some(open) = fence_marker(trimmed) {
            fence = Some(open);
            continue;
        }
        if trimmed.starts_with('>') {
            continue;
        }
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        found.push((number, line));
    }
    found
}

/// The 1-based numbers of the lines of `prompt` that [`plain_lines`] drops
/// only because they hold nothing but harness paste tags: the tags cut away
/// to blank, with no fence or blockquote markup left on the line. A tag-only
/// line inside a code fence stays fence content and is not listed. A span
/// reader bridges these lines so pasted text stays in its span, while every
/// other dropped line (a fence or a blockquote) still splits spans.
#[must_use]
pub fn paste_tag_only_lines(prompt: &str) -> Vec<u32> {
    let mut dropped = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut pasting = false;
    for (index, raw) in prompt.split('\n').enumerate() {
        let Some(line) = without_paste_tags(raw.strip_suffix('\r').unwrap_or(raw), &mut pasting)
        else {
            if fence.is_none() {
                let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
                dropped.push(number);
            }
            continue;
        };
        let trimmed = line.trim_start();
        if let Some((mark, len)) = fence {
            if fence_marker(trimmed).is_some_and(|(ch, other_len)| ch == mark && other_len >= len)
                && trimmed.trim_start_matches(mark).trim().is_empty()
            {
                fence = None;
            }
            continue;
        }
        if let Some(open) = fence_marker(trimmed) {
            fence = Some(open);
            continue;
        }
        if trimmed.starts_with('>') {
            continue;
        }
    }
    dropped
}

/// The first harness paste wrapper in `text`: its kind and the byte range of
/// the whole tag, `>` included. An opening tag is `<pasted_content` then
/// whitespace or `>`; a closing tag is `</pasted_content` then whitespace or
/// `>` (the desktop app repeats the block's id in it), found only while
/// `inside` a block, so a closing-looking literal with no wrapper before it
/// and a longer name such as `</pasted_content_examples>` are typed text.
pub(crate) fn next_paste_tag(
    text: &str,
    inside: bool,
) -> Option<(PasteTag, std::ops::Range<usize>)> {
    const OPEN: &str = "<pasted_content";
    const CLOSE: &str = "</pasted_content";
    let mut from = 0;
    while let Some(lt) = text[from..].find('<').map(|index| from + index) {
        from = lt + 1;
        let tail = &text[lt..];
        let (kind, name) = if tail.starts_with(OPEN) {
            (PasteTag::Open, OPEN)
        } else if inside && tail.starts_with(CLOSE) {
            (PasteTag::Close, CLOSE)
        } else {
            continue;
        };
        let after = &tail[name.len()..];
        if !after.starts_with(|ch: char| ch == '>' || ch.is_whitespace()) {
            continue;
        }
        if let Some(end) = after.find('>') {
            return Some((kind, lt..lt + name.len() + end + 1));
        }
    }
    None
}

/// `line` with its harness paste tags cut away and everything else kept;
/// `None` when a tag was all the line held. `inside` is whether an earlier
/// line left a block open, and is updated for the next line.
fn without_paste_tags<'a>(line: &'a str, inside: &mut bool) -> Option<std::borrow::Cow<'a, str>> {
    let mut out = String::new();
    let mut rest = line;
    let mut tagged = false;
    while let Some((kind, range)) = next_paste_tag(rest, *inside) {
        out.push_str(&rest[..range.start]);
        rest = &rest[range.end..];
        *inside = kind == PasteTag::Open;
        tagged = true;
    }
    if !tagged {
        return Some(std::borrow::Cow::Borrowed(line));
    }
    out.push_str(rest);
    (!out.trim().is_empty()).then_some(std::borrow::Cow::Owned(out))
}

/// A fence opener or closer: three or more backticks or tildes.
fn fence_marker(trimmed: &str) -> Option<(char, usize)> {
    let mark = trimmed
        .chars()
        .next()
        .filter(|ch| matches!(ch, '`' | '~'))?;
    let len = trimmed.chars().take_while(|&ch| ch == mark).count();
    (len >= 3).then_some((mark, len))
}

fn is_instruction(trimmed: &str) -> bool {
    // A `#scribe/` line is an attempted global opener; a malformed one is
    // refused as a marker (`crate::annotation::marks`), never ignored.
    if trimmed.starts_with("#scribe/") {
        return true;
    }
    trimmed
        .strip_prefix(MARKER)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

fn is(word: &str, set: &[&str]) -> bool {
    let lower = word.to_lowercase();
    set.contains(&lower.as_str())
}

/// Parse one `#scribe` line as a settling command; `None` when its first
/// word after the opener is not a settling verb (it is a marker).
fn parse(line: u32, said: &str) -> Option<Parsed> {
    let all = words(said.trim_start());
    let opener = *all.first()?;
    let global = opener == GLOBAL_OPENER;
    if opener != MARKER && !global {
        return None;
    }
    let mut body: Vec<&str> = all.iter().skip(1).copied().collect();
    let first = *body.first()?;
    if !is(first, &SETTLING) {
        return None;
    }
    // Trailing hashtags are not part of the command.
    while body.len() > 1 && body.last().is_some_and(|word| word.starts_with('#')) {
        body.pop();
    }
    let refuse = |reason| {
        Some(Parsed::Refused(Refused {
            line,
            said: said.to_owned(),
            reason,
        }))
    };
    if global {
        return refuse(Refusal::MarkerNotOnEntry);
    }
    let verb = first.to_lowercase();
    let raw_id = match body.as_slice() {
        [_, id] => id.trim_end_matches(['!', ',', ';']),
        _ => "",
    };
    let id = raw_id.trim_end_matches('.');
    let action = match verb.as_str() {
        "approve" | "reject" => id.parse::<ProposalId>().ok().map(|id| {
            if verb == "approve" {
                Settle::Approve(id)
            } else {
                Settle::Reject(id)
            }
        }),
        "forget" if session_id(id).is_some() => session_id(id).map(|short| {
            if raw_id != id
                && let Ok(literal) = raw_id.parse()
            {
                return Settle::ForgetSessionDotted(literal, short);
            }
            Settle::ForgetSession(short)
        }),
        "forget"
            if raw_id != id
                && is_numeric_prefixed_session_prefix(raw_id)
                && id.parse::<EntryId>().is_ok() =>
        {
            raw_id
                .parse()
                .ok()
                .zip(id.parse().ok())
                .map(|(session, entry)| Settle::ForgetEntryDotted(session, entry))
        }
        "forget"
            if raw_id != id
                && is_numeric_prefixed_session_prefix(raw_id)
                && id.parse::<EntryId>().is_err() =>
        {
            raw_id.parse().ok().map(Settle::ForgetSession)
        }
        _ => id.parse::<EntryId>().ok().map(|id| {
            if verb == "retire" {
                Settle::Retire(id)
            } else {
                Settle::Forget(id)
            }
        }),
    };
    match action {
        Some(action) => Some(Parsed::Settle(Settling {
            line,
            said: said.to_owned(),
            action,
        })),
        None => {
            let expected = match verb.as_str() {
                "approve" | "reject" => "a proposal id, such as p-4",
                "forget" => {
                    "an entry id, such as preferences-12, or a session id, such as s-4 or 7c2b9d14"
                }
                _ => "an entry id, such as preferences-12",
            };
            refuse(Refusal::BadId { verb, expected })
        }
    }
}

/// The session a forget names: `s-<n>` (no leading zero), a provider
/// session id in UUID form, or a prefix of one (at least
/// [`crate::session::MIN_ID_PREFIX`] characters, as a table prints it). A UUID
/// or its prefix is read as a session before an entry id, which it could
/// otherwise swallow when its last group is all digits. Numeric-prefixed
/// provider ids also need a prefix after `s-<n>`; preserve entry ids when the
/// same text has their shape. The store resolves a prefix, refusing an
/// ambiguous one. Anything else is an entry id or nothing.
fn session_id(id: &str) -> Option<SessionId> {
    let numbered = id.strip_prefix("s-").is_some_and(|numbered| {
        !numbered.is_empty()
            && !numbered.starts_with('0')
            && numbered.bytes().all(|byte| byte.is_ascii_digit())
    });
    (numbered || is_numeric_prefixed_session_prefix(id) || is_uuid_prefix(id))
        .then(|| id.parse().ok())
        .flatten()
}

/// Whether `id` extends a numeric `s-<n>` alias as a provider-id prefix.
/// Entry-shaped ids keep their existing meaning when the two grammars overlap.
fn is_numeric_prefixed_session_prefix(id: &str) -> bool {
    if id.parse::<EntryId>().is_ok() {
        return false;
    }
    let Some(rest) = id.strip_prefix("s-") else {
        return false;
    };
    let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 {
        return false;
    }
    let digits = &rest[..digits_len];
    !rest[digits_len..].is_empty() || digits.parse::<u64>().is_err()
}

/// Whether `id` is a UUID, whole or cut anywhere after its first
/// [`crate::session::MIN_ID_PREFIX`] characters: hex groups of 8-4-4-4-12, every
/// group but the last complete and the last neither empty nor too long.
fn is_uuid_prefix(id: &str) -> bool {
    let groups: Vec<&str> = id.split('-').collect();
    let Some((last, whole)) = groups.split_last() else {
        return false;
    };
    let hex = |other_group: &str| other_group.bytes().all(|byte| byte.is_ascii_hexdigit());
    id.len() >= crate::session::MIN_ID_PREFIX
        && groups.len() <= UUID_GROUPS.len()
        && whole
            .iter()
            .zip(UUID_GROUPS)
            .all(|(group, len)| group.len() == len && hex(group))
        && !last.is_empty()
        && last.len() <= UUID_GROUPS[whole.len()]
        && hex(last)
}

/// The tag word a folded form 2 or 3 line ends with: `… (to|in|under)
/// [my|the] <tag>`, before any trailing hashtags.
fn tail(rest: &str) -> Option<String> {
    let mut words: Vec<&str> = rest.split_whitespace().collect();
    while words.last().is_some_and(|word| word.starts_with('#')) {
        words.pop();
    }
    let tag = words.pop()?.trim_end_matches(PUNCTUATION).to_lowercase();
    if words
        .last()
        .is_some_and(|word| DETERMINERS.contains(&word.to_lowercase().as_str()))
    {
        words.pop();
    }
    words
        .last()
        .is_some_and(|word| PREPOSITIONS.contains(&word.to_lowercase().as_str()))
        .then_some(tag)
        .filter(|tag| !tag.is_empty())
}

/// The markers of a typed turn, in text order, numbered from 1 (§14.1).
///
/// Lines inside code fences and blockquotes hold none (as
/// `capture::plain_lines` leaves them out; a pasted block's lines are his), nor does an indented
/// code line or a whole-line settling command (form 4). Within a line,
/// a token in an inline code span or a double-quoted span (`"…"`, `“…”`) is
/// a mention, not a marker; a backtick or quote with no partner on its line
/// (`a 12" pipe`) opens no span. A marker is [`MARKER`] or `#scribe/<word>`
/// that starts the line or follows whitespace or an opening bracket, and
/// is followed by the end of the line, whitespace, `:`, a closing bracket
/// or sentence punctuation.
#[must_use]
pub fn marks(text: &str) -> Vec<Mark> {
    let mut found = Vec::new();
    for (line, said) in plain_lines(text) {
        // A settling line is a command (form 4); an indented line is code.
        let said = said.as_ref();
        if settles(said) || said.starts_with("    ") || said.starts_with('\t') {
            continue;
        }
        for start in mark_starts(said) {
            let number = u32::try_from(found.len() + 1).unwrap_or(u32::MAX);
            let mut mark = parse_mark(number, line, said, start);
            if found.len() >= MAX_MARKS {
                mark.problem = Some(MarkProblem::TooMany);
            }
            found.push(mark);
        }
    }
    found
}

/// The args of a slash command Daniel typed, when `text` is one: the text
/// inside its `<command-args>` tag, trimmed. Claude Code writes the command's
/// name and args as tags, but the args are his own words. `/clear` and
/// `/compact`, a settings command ([`SETTINGS_COMMANDS`]), a command with no
/// args and a `/scribe` control line give none.
#[must_use]
pub fn slash_command_args(text: &str) -> Option<&str> {
    let start = text.trim_start();
    if !(start.starts_with("<command-name>") || start.starts_with("<command-message>")) {
        return None;
    }
    let name = between(text, "<command-name>", "</command-name>")?.trim();
    if matches!(name, "/clear" | "/compact") || SETTINGS_COMMANDS.contains(&name) {
        return None;
    }
    let args = between(text, "<command-args>", "</command-args>")?.trim();
    if args.is_empty() || control::parse(&format!("{name} {args}")).is_some() {
        return None;
    }
    Some(args)
}

/// The text between the first `open` and the `close` after it.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let from = text.find(open)? + open.len();
    let to = text[from..].find(close)? + from;
    Some(&text[from..to])
}

/// The markers of a typed turn as the transcript holds it (§14.1): [`marks`]
/// of its text, or, for a slash command Daniel typed, of the command's args,
/// which are his words ([`slash_command_args`], §4.1). An args
/// marker keeps the line number of the turn's whole text, so its cite and the
/// lines an older store recorded verbatim agree with the prompt the line is
/// in.
#[must_use]
pub fn turn_marks(text: &str) -> Vec<Mark> {
    let Some(args) = slash_command_args(text) else {
        return marks(text);
    };
    // `args` is a slice of `text`; its first line is the line it starts on.
    let start = (args.as_ptr() as usize).saturating_sub(text.as_ptr() as usize);
    let before = text
        .get(..start)
        .map_or(0, |head| head.matches('\n').count());
    let shift = u32::try_from(before).unwrap_or(u32::MAX);
    marks(args)
        .into_iter()
        .map(|mut mark| {
            mark.line = mark.line.saturating_add(shift);
            mark
        })
        .collect()
}

/// Byte offsets in `line` where a marker starts, outside code and quotes.
fn mark_starts(line: &str) -> Vec<usize> {
    let lone = unpaired(line);
    let mut out = Vec::new();
    let (mut code, mut quoted, mut curly) = (false, false, false);
    let mut prev: Option<char> = None;
    for (at, other_ch) in line.char_indices() {
        match other_ch {
            _ if lone.contains(&at) => {}
            '`' => code = !code,
            '"' if !code => quoted = !quoted,
            '“' if !code => curly = true,
            '”' if !code => curly = false,
            '#' if !code && !quoted && !curly => {
                let opens =
                    prev.is_none_or(|ch| ch.is_whitespace() || matches!(ch, '(' | '[' | '{'));
                let rest = &line[at..];
                let ends = rest.strip_prefix(MARKER).is_some_and(|after| {
                    after.is_empty()
                        || after.starts_with(char::is_whitespace)
                        || after.starts_with([':', '/', ')', ']', '}', ',', '.', ';', '!', '?'])
                });
                if opens && ends {
                    out.push(at);
                }
            }
            _ => {}
        }
        prev = Some(other_ch);
    }
    out
}

/// Byte offsets of the span openers in `line` that no partner closes: the
/// last backtick of an odd count, the last straight quote of an odd count
/// outside code, and a `“` with no `”` after it. Such an opener is a stray
/// character (`a 12" pipe`), so it hides nothing that follows it.
fn unpaired(line: &str) -> Vec<usize> {
    let mut lone = Vec::new();
    let ticks: Vec<usize> = line.match_indices('`').map(|(at, _)| at).collect();
    if ticks.len() % 2 == 1 {
        lone.extend(ticks.last());
    }
    let mut code = false;
    let mut quotes = Vec::new();
    let mut open_curly = None;
    for (at, ch) in line.char_indices() {
        match ch {
            '`' if !lone.contains(&at) => code = !code,
            '"' if !code => quotes.push(at),
            '“' if !code && open_curly.is_none() => open_curly = Some(at),
            '”' if !code => open_curly = None,
            _ => {}
        }
    }
    if quotes.len() % 2 == 1 {
        lone.extend(quotes.last());
    }
    lone.extend(open_curly);
    lone
}

/// The marker starting at byte `start` of `said`.
fn parse_mark(number: u32, line: u32, said: &str, start: usize) -> Mark {
    let rest = &said[start + MARKER.len()..];
    let mut words = rest.split_whitespace();
    let opener_tail = if rest.starts_with('/') {
        // Sentence punctuation may follow the opener: `… #scribe/global.`
        words.next().map(|word| word.trim_end_matches(PUNCTUATION))
    } else {
        None
    };
    let (global, bad) = match opener_tail {
        None => (false, false),
        Some(tail) => (tail == "/global", tail != "/global"),
    };
    // `#scribe: idea` and `#scribe idea:` both read `idea` as the word.
    let mut next = words.next().map(|word| word.trim_start_matches(':'));
    if next.is_some_and(str::is_empty) {
        next = words.next();
    }
    let word = next
        .map(|word| word.trim_end_matches(PUNCTUATION).to_lowercase())
        .filter(|word| !word.is_empty() && !word.starts_with('#'));
    let mut topics: Vec<Topic> = Vec::new();
    for hashtag in rest
        .split_whitespace()
        .filter_map(|word| word.strip_prefix('#'))
    {
        let tag = hashtag.trim_end_matches(PUNCTUATION).to_lowercase();
        if let Ok(topic) = Topic::try_from(tag)
            && !topics.contains(&topic)
            && topics.len() < Topics::MAX
            && topic.as_str() != "scribe"
        {
            topics.push(topic);
        }
    }
    let problem = if bad {
        Some(MarkProblem::BadOpener)
    } else if word.as_deref().is_some_and(|word| SETTLING.contains(&word)) {
        Some(MarkProblem::Settling)
    } else {
        None
    };
    let opens_line = said[..start].trim().is_empty();
    Mark {
        number,
        line,
        said: said.to_owned(),
        global,
        word,
        tail: if opens_line { tail(rest) } else { None },
        topics: Topics::try_from(topics).unwrap_or_default(),
        problem,
    }
}
