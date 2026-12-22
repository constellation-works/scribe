//! The memory app's rules.
//!
//! Memory: who the user is, what they have coming up, and what happened
//! (docs/design/0-scribe/2_design.md §15.5, §15.6). One fixed shape, the same
//! for every user, with no switches:
//!
//! - `memory/profile.md`: one document of seven sections fixed in code
//!   ([`profile::HEADINGS`]), rebuilt weekly by `scribe memory refresh`
//!   ([`profile`]); its `Pinned` section is the user's own and is copied
//!   byte for byte.
//! - `memory/now/<date>-<slug>.md`: something the user plans or must meet,
//!   always with a date ([`NowItem`]). It shows on the block until
//!   [`NOW_SHOWN_DAYS`] days past its date and stays in `now/` for
//!   [`NOW_KEEP_DAYS`] days; then, or once a session closes it, the refresh
//!   promotes it to a milestone or moves it to `memory_history`.
//! - `memory/milestones/<date>-<slug>.md`: a dated event that changed a
//!   profile fact or that the user called a milestone ([`Milestone`]).
//!
//! The session pass writes only `now` items and stated milestones, from the
//! user's own turns ([`check`], [`drafts`], [`plan`]). An undated `now`
//! candidate waits in `now_pending` until a later window of the same session
//! dates it, and is dropped when the session goes final. [`block`] renders
//! the `## Profile`, `## Now` and `## Milestones` block that `scribe memory
//! show` prints and `scribe brief` embeds. The items of formats 19–24
//! (`memory/m-<n>.md`) are no longer read: a store that still has them
//! keeps them in its archive tables (2_design.md §15.7, phase 8).
//!
//! No I/O (STD-02 R5): the store reads and writes the files and the
//! database, the CLI reads the transcript and the clock.
//!
//! A pass window's drafts also pass [`check_sensitive_drafts`] before they
//! are planned (§15.5).

pub mod profile;
mod when;

/// The one part of `profile` the binary names, as `memory::profile`.
#[cfg(not(test))]
pub mod profile_limits {
    pub use super::profile::PROFILE_CHARS;
}

use scribe_tools::session_distill::{MemoryAnswer, PassMessage};
use scribe_tools::text::has_phrase;
use time::{Date, Duration, OffsetDateTime, UtcOffset};

use crate::Redactor;
use crate::SessionId;
use crate::entry::Speaker;
use crate::store::{
    CloseOutcome, Milestone, NowClosed, NowItem, NowKind, Pending, ProfileView, Refusal, Stem,
    TEXT_CHARS, TITLE_CHARS,
};
use crate::transcript;

pub use scribe_tools::text::{finance_word, sensitive_word};
pub use when::when;

/// The most memory elements one pass invocation takes per session, across
/// its windows; a refused element uses its slot (§15.5).
pub const MAX_PER_PASS: usize = 3;

/// Phrases by which the user states a cancellation.
pub const CANCEL_WORDS: &[&str] = &[
    "cancel",
    "called off",
    "not going",
    "no longer",
    "won't",
    "skipping",
    "dropped",
];

/// The most undated `now` candidates one session keeps pending.
pub const MAX_PENDING: usize = 5;

/// Days a `now` item stays after its date.
pub const NOW_KEEP_DAYS: i64 = 14;

/// Days after its date an open `now` item still shows on the brief.
pub const NOW_SHOWN_DAYS: i64 = 2;

/// How many milestones the block shows, newest first.
pub const MILESTONE_LINES: usize = 5;

/// The shortest quote, in characters.
pub const QUOTE_MIN_CHARS: usize = 8;

/// The longest quote, in characters.
pub const QUOTE_CHARS: usize = 400;

/// The longest message id the model may name.
pub const MESSAGE_CHARS: usize = 128;

/// The phrases with which the user calls an event a milestone (§15.5): a
/// stated milestone is written only when its turn holds one, matched as a
/// capture trigger.
pub const USER_SAYS: &[&str] = &[
    "milestone",
    "big day",
    "remember this",
    "never forget",
    "life changing",
];

/// Phrases that ask an agent to do something (§15.5 check 3), matched on
/// the quote as a capture trigger: a quote holding one is an agent task.
pub const AGENT_ASK: &[&str] = &[
    "can you",
    "could you",
    "would you",
    "go ahead",
    "let's",
    "let us",
    "make sure",
    "I want you",
    "I need you",
    "you should",
    "for you to",
];

/// Phrases that report a request (§15.5 check 3), matched as whole words
/// on the title or text: a note holding one is an agent task.
pub const REPORTED_ASK: &[&str] = &[
    "asked for",
    "asked the agent",
    "asked to",
    "told the agent",
    "told it to",
    "instructed",
    "requested",
];

/// Phrases of a note on continuing the work (§15.5 check 4), matched on the
/// quote as a capture trigger: it is the next session's step, not memory.
pub const CONTINUE_WORDS: &[&str] = &[
    "continue",
    "resume",
    "pick up",
    "pick it up",
    "pick this up",
    "carry on",
    "get back to",
    "come back to",
    "wrap up",
    "finish up",
    "next session",
    "call it a day",
    "leave it there",
];

/// How memory text names the user (§15.5 check 7), whatever `[user] name`
/// is: memory is the generic shape every user gets.
pub const THE_USER: &str = "the user";

/// The shortest name token check 7 matches, in letters.
pub const NAME_MIN_LETTERS: usize = 3;

/// Mood words a `now` statement may hold only when its quote does (§13.4):
/// scribe stores what was said, never an inferred state.
pub const MOOD_WORDS: &[&str] = &[
    "sad",
    "solemn",
    "upset",
    "depressed",
    "anxious",
    "stressed",
    "grieving",
    "happy",
    "excited",
    "angry",
    "mood",
    "worried",
    "frustrated",
    "lonely",
    "nervous",
    "devastated",
];

/// The turn a pass window's elements name: its id, and when it was sent
/// (`None` when the transcript does not say).
pub type TurnTime<'a> = &'a dyn Fn(&str) -> Option<OffsetDateTime>;

/// What the memory checks read from outside the answer (§15.5 checks 4 and
/// 7): the words of the user's known names and the machine's UTC offset.
/// The CLI reads both once per pass, so the checks stay pure (STD-02 R5).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Guard {
    /// Lowercased name words of [`NAME_MIN_LETTERS`] letters or more, each
    /// once.
    names: Vec<String>,
    /// The offset a turn's local date is read in.
    offset: UtcOffset,
}

impl Guard {
    /// The guard for the known `names` (`[user] name`, the account's login
    /// and full name, the session cwd's git `user.name`) and the machine's
    /// `offset`. A name counts by its whole words of [`NAME_MIN_LETTERS`]
    /// letters or more; `user` is never one, since memory text must say
    /// [`THE_USER`].
    #[must_use]
    pub fn new(names: impl IntoIterator<Item = impl AsRef<str>>, offset: UtcOffset) -> Self {
        let mut words: Vec<String> = Vec::new();
        for name in names {
            for word in name.as_ref().split(|ch: char| !ch.is_alphanumeric()) {
                let word = word.to_lowercase();
                if word.chars().filter(|ch| ch.is_alphabetic()).count() >= NAME_MIN_LETTERS
                    && word != "user"
                    && !words.contains(&word)
                {
                    words.push(word);
                }
            }
        }
        Self {
            names: words,
            offset,
        }
    }

    /// The name words it matches.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The local date of a turn sent `at`, or the date as sent when the local
    /// one is past the last date `time` holds.
    #[must_use]
    pub fn local_date(&self, at: OffsetDateTime) -> Date {
        at.checked_to_offset(self.offset).unwrap_or(at).date()
    }
}

impl Default for Guard {
    fn default() -> Self {
        Self::new(std::iter::empty::<&str>(), UtcOffset::UTC)
    }
}

/// What kind of memory a pass element writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementKind {
    /// A `now` item, or a pending candidate when it has no date.
    Now,
    /// A milestone the user called one.
    Milestone,
    /// Close a listed open item.
    Close,
}

/// One element that passed every model-free check, on its way to the
/// original-transcript check and the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// What it writes.
    pub kind: ElementKind,
    /// The title, on one line.
    pub title: String,
    /// The prose, on one line.
    pub text: String,
    /// The user's words.
    pub quote: String,
    /// The turn named.
    pub message: String,
    /// The date as the model gave it, checked later against the turn.
    pub date: Option<String>,
    /// A `now` item's kind.
    pub now_kind: NowKind,
    /// The listed `now` item this updates.
    pub update: Option<Stem>,
    /// The pending candidate this dates.
    pub completes: Option<i64>,
    /// Outcome for a close.
    pub outcome: Option<CloseOutcome>,
}

/// What [`check`] made of a window's elements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckReport {
    /// The elements that passed.
    pub checked: Vec<Checked>,
    /// One code per refused element.
    pub refused: Vec<Refusal>,
    /// The titles of the elements refused as open steps
    /// ([`Refusal::routes_to_next`]), in order, for the record's `next`.
    pub routed: Vec<String>,
    /// The slots used: every element taken, written or refused.
    pub used: usize,
}

/// What [`drafts`] made of the checked elements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drafted {
    /// The elements tied to their turns.
    pub drafts: Vec<Draft>,
    /// One code per refused element.
    pub refused: Vec<Refusal>,
    /// The titles of the elements refused as open steps, for `next`.
    pub routed: Vec<String>,
}

/// A checked element tied to its turn in the original transcript, ready for
/// the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// The element.
    pub checked: Checked,
    /// The date, kept only when real and within a year before and two years
    /// after the turn.
    pub date: Option<Date>,
    /// The user's own words of the turn (pasted blocks left out), against
    /// which the store repeats the verbatim check under its lock.
    pub turn: String,
    /// When the turn was sent.
    pub at: OffsetDateTime,
}

/// One change a pass window's memory makes (§15.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassChange {
    /// Write a `now` file whole; the messages it cites (session, message
    /// id), kept so a forget deletes them.
    Now(NowItem, Vec<(SessionId, String)>),
    /// Write a milestone file whole, and the messages it cites.
    Milestone(Milestone, Vec<(SessionId, String)>),
    /// Keep an undated candidate.
    AddPending {
        /// The turn.
        message: String,
        /// The title.
        subject: String,
        /// The prose.
        text: String,
    },
    /// Drop a pending candidate a dated element completed.
    DropPending(i64),
}

/// Split a pass window's `drafts` into those the planner may use and a
/// [`Refusal::Sensitive`] for each one whose title, text or quote redaction
/// would change, in draft order. Pure: no store read.
pub fn check_sensitive_drafts(drafts: &[Draft], redactor: &Redactor) -> (Vec<Draft>, Vec<Refusal>) {
    let mut kept = Vec::new();
    let mut refused = Vec::new();
    for draft in drafts {
        let checked = &draft.checked;
        if redactor.mask(&checked.title) != checked.title
            || redactor.mask(&checked.text) != checked.text
            || redactor.mask(&checked.quote) != checked.quote
        {
            refused.push(Refusal::Sensitive);
        } else {
            kept.push(draft.clone());
        }
    }
    (kept, refused)
}

/// Whether `statement` names a mood that `quote` does not.
#[must_use]
pub fn inferred_mood(statement: &str, quote: &str) -> bool {
    MOOD_WORDS
        .iter()
        .any(|word| has_phrase(statement, word) && !has_phrase(quote, word))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Check the model's memory elements for one window (§15.5, §13.8), at most
/// `slots` of them (the rest are ignored and use no slot). In the design's
/// order: the shape and bounds, with `owner`; the quote, a verbatim span of
/// the user's own words of the turn it names in `messages`; the owner, the
/// continuation, the date and the name checks ([`screen`], with the turn's
/// time from `sent`); the redactor (`masks` says whether it would change a
/// text); the finance words; and the mood rule. Sensitive events are kept:
/// `now` items and milestones may hold them. An element refused as an open step
/// gives its title to [`CheckReport::routed`].
#[must_use]
pub fn check(
    answers: &[MemoryAnswer],
    messages: &[PassMessage],
    slots: usize,
    masks: &dyn Fn(&str) -> bool,
    sent: TurnTime<'_>,
    guard: &Guard,
) -> CheckReport {
    let mut report = CheckReport::default();
    for answer in answers.iter().take(slots) {
        report.used = report.used.saturating_add(1);
        match check_one(answer, messages, masks, sent, guard) {
            Ok(checked) => report.checked.push(checked),
            Err(refusal) => {
                if refusal.routes_to_next() {
                    report.routed.push(one_line(&answer.title));
                }
                report.refused.push(refusal);
            }
        }
    }
    report
}

/// Whether `text` holds a work reference (§15.5 check 3): a task id
/// (`[A-Z][A-Z0-9]+-\d+`), a pull request or issue (`#\d+`, `pr:`), a
/// version (`v?\d+\.\d+\.\d+`) or a scribe record id (`s-\d+`, `g-\d+`,
/// `p-\d+`); each but `#` starts a word.
#[must_use]
pub fn work_reference(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let digits = |from: usize| {
        chars[from.min(chars.len())..]
            .iter()
            .take_while(|ch| ch.is_ascii_digit())
            .count()
    };
    (0..chars.len()).any(|index| {
        let other_ch = chars[index];
        if other_ch == '#' && digits(index + 1) > 0 {
            return true;
        }
        // The other patterns start a word.
        if index > 0 && chars[index - 1].is_alphanumeric() {
            return false;
        }
        // A task id: an uppercase letter, uppercase letters or digits, `-`,
        // digits.
        if other_ch.is_ascii_uppercase() {
            let body = chars[index + 1..]
                .iter()
                .take_while(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
                .count();
            let dash = index + 1 + body;
            if body > 0 && chars.get(dash) == Some(&'-') && digits(dash + 1) > 0 {
                return true;
            }
        }
        if other_ch.eq_ignore_ascii_case(&'p')
            && chars
                .get(index + 1)
                .is_some_and(|ch| ch.eq_ignore_ascii_case(&'r'))
            && chars.get(index + 2) == Some(&':')
        {
            return true;
        }
        if matches!(other_ch, 's' | 'g' | 'p')
            && chars.get(index + 1) == Some(&'-')
            && digits(index + 2) > 0
        {
            return true;
        }
        // A version: `v` or a digit starts it, then three dotted numbers.
        let start = if other_ch == 'v' { index + 1 } else { index };
        let mut at = start;
        for part in 0..3 {
            let count = digits(at);
            if count == 0 {
                return false;
            }
            at += count;
            if part < 2 {
                if chars.get(at) != Some(&'.') {
                    return false;
                }
                at += 1;
            }
        }
        true
    })
}

/// Whether a note is an agent's task (§15.5 check 3, after `owner`): the
/// quote holds one of [`AGENT_ASK`] as a capture trigger, the title or text
/// one of [`REPORTED_ASK`], or any of them a [`work_reference`].
#[must_use]
pub fn agent_task(quote: &str, title: &str, text: &str) -> bool {
    AGENT_ASK
        .iter()
        .any(|phrase| crate::trigger::find(phrase, quote).is_some())
        || REPORTED_ASK
            .iter()
            .any(|phrase| has_phrase(title, phrase) || has_phrase(text, phrase))
        || [quote, title, text].into_iter().any(work_reference)
}

/// Whether a note continues the work (§15.5 check 4): the quote holds one
/// of [`CONTINUE_WORDS`] as a capture trigger, or `plan` is `(date, turn)`
/// for a `plan` element dated `date` whose turn's local date is `turn`, and
/// `date` is that day or the next.
#[must_use]
pub fn continuation(quote: &str, plan: Option<(Date, Date)>) -> bool {
    CONTINUE_WORDS
        .iter()
        .any(|phrase| crate::trigger::find(phrase, quote).is_some())
        || plan.is_some_and(|(date, turn)| date == turn || turn.next_day() == Some(date))
}

/// Whether a note names the user (§15.5 check 7): its title or text holds
/// one of `guard`'s name words, or its text does not say [`THE_USER`].
#[must_use]
pub fn named(title: &str, text: &str, guard: &Guard) -> bool {
    names_in(title, guard) || names_in(text, guard) || !has_phrase(text, THE_USER)
}

/// Whether `text` holds one of `guard`'s name words (§15.5 check 7, first
/// half). The refresh runs only this half on the generated profile
/// sections, which need not say "the user" in each.
#[must_use]
pub fn names_in(text: &str, guard: &Guard) -> bool {
    guard.names().iter().any(|name| has_phrase(text, name))
}

/// Checks 3 to 7 of §15.5, in order, on one note: [`agent_task`],
/// [`continuation`], the date checks (5 and 6) and [`named`]. `plan` is the
/// element's date and its turn's local date for a dated `plan`, else `None`.
/// `date` is the element's date and `turn` its turn's local date; the date
/// checks run only when `turn` is known.
///
/// # Errors
///
/// [`Refusal::AgentTask`], [`Refusal::Continuation`],
/// [`Refusal::DateUnsaid`], [`Refusal::DateMismatch`] or [`Refusal::Named`],
/// the first that holds.
pub fn screen(
    quote: &str,
    title: &str,
    text: &str,
    plan: Option<(Date, Date)>,
    date: Option<Date>,
    turn: Option<Date>,
    guard: &Guard,
) -> Result<(), Refusal> {
    if agent_task(quote, title, text) {
        return Err(Refusal::AgentTask);
    }
    if continuation(quote, plan) {
        return Err(Refusal::Continuation);
    }
    if let Some(turn) = turn {
        check_date(quote, date, turn)?;
    }
    if named(title, text, guard) {
        return Err(Refusal::Named);
    }
    Ok(())
}

/// The date and turn day check 4 holds a `plan` to: `Some` only for a
/// dated `now` element of kind `plan`.
fn plan_days(element: &Checked, date: Option<Date>, turn: Date) -> Option<(Date, Date)> {
    date.filter(|_| element.kind == ElementKind::Now && element.now_kind == NowKind::Plan)
        .map(|date| (date, turn))
}

/// [`screen`] on a checked element tied to its turn.
fn screen_draft(
    element: &Checked,
    date: Option<Date>,
    at: OffsetDateTime,
    guard: &Guard,
) -> Result<(), Refusal> {
    if element.kind == ElementKind::Close {
        return Ok(());
    }
    let turn = guard.local_date(at);
    screen(
        &element.quote,
        &element.title,
        &element.text,
        plan_days(element, date, turn),
        date,
        Some(turn),
        guard,
    )
}

fn check_date(quote: &str, date: Option<Date>, turn: Date) -> Result<(), Refusal> {
    if let Some(date) = date.filter(|date| plausible_date(*date, turn)) {
        let (start, end) = when(quote, turn).ok_or(Refusal::DateUnsaid)?;
        if !(start..=end).contains(&date) {
            return Err(Refusal::DateMismatch);
        }
    }
    Ok(())
}

fn check_one(
    answer: &MemoryAnswer,
    messages: &[PassMessage],
    masks: &dyn Fn(&str) -> bool,
    sent: TurnTime<'_>,
    guard: &Guard,
) -> Result<Checked, Refusal> {
    let kind = match answer.kind.trim() {
        "now" => ElementKind::Now,
        "milestone" => ElementKind::Milestone,
        "close" => ElementKind::Close,
        _ => return Err(Refusal::Invalid),
    };
    let title = one_line(&answer.title);
    let text = one_line(&answer.text);
    let quote = answer.quote.clone();
    let quote_chars = quote.trim().chars().count();
    if (kind != ElementKind::Close && (title.is_empty() || text.is_empty()))
        || title.chars().count() > TITLE_CHARS
        || text.chars().count() > TEXT_CHARS
        || !(QUOTE_MIN_CHARS..=QUOTE_CHARS).contains(&quote_chars)
        || answer.message.is_empty()
        || answer.message.chars().count() > MESSAGE_CHARS
    {
        return Err(Refusal::Invalid);
    }
    let agent = match answer.owner.trim() {
        "" if kind == ElementKind::Close => false,
        "user" => false,
        "agent" => true,
        _ => return Err(Refusal::Invalid),
    };
    let now_kind = match kind {
        ElementKind::Now => answer
            .now_kind
            .as_deref()
            .unwrap_or("plan")
            .parse()
            .map_err(|_| Refusal::Invalid)?,
        ElementKind::Milestone | ElementKind::Close => NowKind::Event,
    };
    let update = match answer
        .update
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        Some(stem) => Some(stem.parse::<Stem>().map_err(|_| Refusal::Unknown)?),
        None => None,
    };
    let completes = match answer
        .completes
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        Some(id) => Some(
            id.strip_prefix("pending-")
                .unwrap_or(id)
                .parse::<i64>()
                .map_err(|_| Refusal::Unknown)?,
        ),
        None => None,
    };
    let outcome = if kind == ElementKind::Close {
        if update.is_none() {
            return Err(Refusal::Unknown);
        }
        Some(match answer.outcome.as_deref() {
            Some("happened") => CloseOutcome::Happened,
            Some("cancelled") => CloseOutcome::Cancelled,
            _ => return Err(Refusal::Invalid),
        })
    } else {
        None
    };
    if kind == ElementKind::Milestone && (update.is_some() || completes.is_some()) {
        return Err(Refusal::Invalid);
    }
    let own = messages.iter().any(|message| {
        message.uuid == answer.message
            && message.role == Speaker::User
            && crate::claim::own_span(&message.text, &quote)
    });
    if !own {
        return Err(Refusal::Unverified);
    }
    if kind == ElementKind::Close {
        return Ok(Checked {
            kind,
            title,
            text,
            quote,
            message: answer.message.clone(),
            date: None,
            now_kind,
            update,
            completes,
            outcome,
        });
    }
    if agent {
        return Err(Refusal::AgentTask);
    }
    let date = answer
        .date
        .as_deref()
        .map(str::trim)
        .filter(|date| !date.is_empty())
        .map(str::to_owned);
    let day = date.as_deref().and_then(|text| crate::parse_day(text).ok());
    let turn = sent(&answer.message).map(|at| guard.local_date(at));
    let plan = (kind == ElementKind::Now && now_kind == NowKind::Plan)
        .then_some(())
        .and(day.zip(turn));
    screen(&quote, &title, &text, plan, day, turn, guard)?;
    if masks(&title) || masks(&text) || masks(&quote) {
        return Err(Refusal::Sensitive);
    }
    if finance_word(&title) || finance_word(&text) || finance_word(&quote) {
        return Err(Refusal::Sensitive);
    }
    if inferred_mood(&format!("{title} {text}"), &quote) {
        return Err(Refusal::Inferred);
    }
    Ok(Checked {
        kind,
        title,
        text,
        quote,
        message: answer.message.clone(),
        date,
        now_kind,
        update,
        completes,
        outcome,
    })
}

/// Tie each checked element to its turn in the original transcript, never
/// the model's metadata: only the user's turns, and only when the quote is
/// their own span of that turn's original text. An element that fails here
/// is refused `memory_unverified`; one that then fails [`screen`] against
/// its turn's time is refused with that code, and an open step gives its
/// title to [`Drafted::routed`].
#[must_use]
pub fn drafts(checked: Vec<Checked>, messages: &[transcript::Message], guard: &Guard) -> Drafted {
    let mut out = Drafted::default();
    for element in checked {
        let found = messages
            .iter()
            .find(|message| message.uuid == element.message && message.role == Speaker::User)
            .and_then(|message| Some((message, transcript::user_turn(message)?)))
            .filter(|(message, turn)| {
                crate::claim::own_span(&turn.own, &element.quote)
                    && message.text().contains(&element.quote)
            });
        let Some((message, turn)) = found else {
            out.refused.push(Refusal::Unverified);
            continue;
        };
        let said = element
            .date
            .as_deref()
            .and_then(|text| crate::parse_day(text).ok());
        if let Err(refusal) = screen_draft(&element, said, message.at, guard) {
            if refusal.routes_to_next() {
                out.routed.push(element.title.clone());
            }
            out.refused.push(refusal);
            continue;
        }
        let date = said.filter(|date| plausible_date(*date, guard.local_date(message.at)));
        out.drafts.push(Draft {
            checked: element,
            date,
            turn: turn.own,
            at: message.at,
        });
    }
    out
}

/// The words a `next` item or a title is compared by: case-folded, with
/// punctuation dropped.
fn folded_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Append each of `titles` to the record's `next` (one `- <item>` line per
/// item) as `- <title>` (§15.5, "Where a refused note goes"), unless an item
/// already contains every word of the title (case-folded, punctuation
/// dropped), or the line would take `next` past `budget` characters: such
/// a note is dropped, still counted under its refusal code. The budget also
/// applies after `mask`, as it will be persisted. Returns how
/// many it appended.
pub fn route_next(
    next: &mut String,
    titles: &[String],
    budget: usize,
    mask: &dyn Fn(&str) -> String,
) -> usize {
    let mut routed = 0;
    for title in titles {
        let title = one_line(title);
        let words = folded_words(&title);
        if words.is_empty() {
            continue;
        }
        let listed = next.lines().any(|item| {
            let item = folded_words(item);
            words.iter().all(|word| item.contains(word))
        });
        if listed {
            continue;
        }
        let line = format!("- {title}");
        let grown = if next.is_empty() {
            line
        } else {
            format!("{next}\n{line}")
        };
        if grown.chars().count() > budget || mask(&grown).chars().count() > budget {
            continue;
        }
        *next = grown;
        routed += 1;
    }
    routed
}

/// Whether `date` lies within a year before and two years after `turn`.
#[must_use]
pub fn plausible_date(date: Date, turn: Date) -> bool {
    date >= turn - Duration::days(365) && date <= turn + Duration::days(730)
}

/// Whether the user's `turn` calls its event a milestone: one of
/// [`USER_SAYS`] occurs in it, matched as a capture trigger.
#[must_use]
pub fn user_says_milestone(turn: &str) -> bool {
    USER_SAYS
        .iter()
        .any(|phrase| crate::trigger::find(phrase, turn).is_some())
}

/// The changes `drafts` make for `session` against the current `now` items,
/// milestones and this session's pending candidates, and the elements
/// refused under the lock. In order, per draft:
///
/// - **milestone**: needs a date and a turn that calls it one; written by
///   stem (`<date>-<slug of title>`), merging its sources into one already
///   there.
/// - **dated `now`**: an update rewrites the listed item in place, keeping
///   its stem and raised mark; a completion writes the item with the
///   candidate's session among its sources and drops the candidate;
///   otherwise the item is written by stem, joining one already there.
/// - **undated `now`**: kept pending, one per subject, at most
///   [`MAX_PENDING`] per session; an undated update or completion is
///   refused.
///
/// Checks 3 to 7 ([`screen`]) run again on each draft first, and checks 3,
/// 4 and 7 on the pending candidate a completion names (it is undated), so
/// an agent task never waits as a candidate. A candidate stores only the
/// model's subject and text, so it is screened with its original turn from
/// `turns` (message id, the user's own words of that turn) as the quote: a
/// continuation or an agent request only the turn says still refuses the
/// completion. A candidate whose turn is not in `turns` is refused
/// [`Refusal::Unverified`].
///
/// Each file's `updated` is its turn's time, so a replayed window writes
/// the same bytes.
#[must_use]
pub fn plan(
    drafts: &[Draft],
    now_items: &[NowItem],
    milestones: &[Milestone],
    pending: &[Pending],
    session: &SessionId,
    guard: &Guard,
    turns: &[(String, String)],
) -> (Vec<PassChange>, Vec<Refusal>) {
    let mut changes: Vec<PassChange> = Vec::new();
    let mut refused = Vec::new();
    let mut now: Vec<NowItem> = now_items.to_vec();
    let mut miles: Vec<Milestone> = milestones.to_vec();
    let mut pending: Vec<Pending> = pending
        .iter()
        .filter(|pending| &pending.session == session)
        .cloned()
        .collect();
    let add_source = |sources: &mut Vec<SessionId>, session_id: &SessionId| {
        if !sources.contains(session_id) {
            sources.push(session_id.clone());
        }
    };
    for draft in drafts {
        let element = &draft.checked;
        if !crate::claim::own_span(&draft.turn, &element.quote) {
            refused.push(Refusal::Unverified);
            continue;
        }
        if let Err(refusal) = screen_draft(element, draft.date, draft.at, guard) {
            refused.push(refusal);
            continue;
        }
        match (element.kind, draft.date) {
            (ElementKind::Close, _) => {
                let Some(item) = now.iter_mut().find(|item| {
                    Some(&item.stem) == element.update.as_ref() && item.closed.is_none()
                }) else {
                    refused.push(Refusal::Unknown);
                    continue;
                };
                let Some(outcome) = element.outcome else {
                    refused.push(Refusal::Invalid);
                    continue;
                };
                if outcome == CloseOutcome::Happened && guard.local_date(draft.at) < item.date {
                    refused.push(Refusal::CloseEarly);
                    continue;
                }
                if outcome == CloseOutcome::Cancelled
                    && !CANCEL_WORDS
                        .iter()
                        .any(|word| crate::trigger::find(word, &element.quote).is_some())
                {
                    refused.push(Refusal::CloseUnstated);
                    continue;
                }
                item.closed = Some(NowClosed {
                    outcome,
                    at: draft.at,
                    session: session.clone(),
                });
                changes.push(PassChange::Now(
                    item.clone(),
                    vec![(session.clone(), element.message.clone())],
                ));
            }
            (ElementKind::Milestone, None) => refused.push(Refusal::Undated),
            (ElementKind::Milestone, Some(date)) => {
                if !user_says_milestone(&draft.turn) {
                    refused.push(Refusal::NotStated);
                    continue;
                }
                let stem = Stem::new(date, &element.title);
                let item = match miles.iter_mut().find(|milestone| milestone.stem == stem) {
                    Some(other_milestone) => {
                        add_source(&mut other_milestone.sources, session);
                        other_milestone.title.clone_from(&element.title);
                        other_milestone.text.clone_from(&element.text);
                        other_milestone.updated = draft.at;
                        other_milestone.clone()
                    }
                    None => {
                        let milestone = Milestone {
                            stem,
                            date,
                            sources: vec![session.clone()],
                            updated: draft.at,
                            title: element.title.clone(),
                            text: element.text.clone(),
                        };
                        miles.push(milestone.clone());
                        milestone
                    }
                };
                changes.push(PassChange::Milestone(
                    item,
                    vec![(session.clone(), element.message.clone())],
                ));
            }
            (ElementKind::Now, None) => {
                if element.update.is_some() || element.completes.is_some() {
                    refused.push(Refusal::Undated);
                    continue;
                }
                if pending
                    .iter()
                    .any(|pending| pending.subject == element.title)
                {
                    continue;
                }
                if pending.len() >= MAX_PENDING {
                    refused.push(Refusal::PendingFull);
                    continue;
                }
                pending.push(Pending {
                    id: 0,
                    session: session.clone(),
                    message: element.message.clone(),
                    subject: element.title.clone(),
                    text: element.text.clone(),
                });
                changes.push(PassChange::AddPending {
                    message: element.message.clone(),
                    subject: element.title.clone(),
                    text: element.text.clone(),
                });
            }
            (ElementKind::Now, Some(date)) => {
                // Resolve the target before consuming a pending candidate. A closed
                // item cannot be updated, including through its generated stem.
                let target = match &element.update {
                    Some(stem) => match now.iter().position(|item| &item.stem == stem) {
                        Some(index) if now[index].closed.is_none() => Some(index),
                        _ => {
                            refused.push(Refusal::Unknown);
                            continue;
                        }
                    },
                    None => {
                        let stem = Stem::new(date, &element.title);
                        match now.iter().position(|item| item.stem == stem) {
                            Some(index) if now[index].closed.is_some() => {
                                refused.push(Refusal::Unknown);
                                continue;
                            }
                            other => other,
                        }
                    }
                };
                let mut sources = Vec::new();
                let mut cites = vec![(session.clone(), element.message.clone())];
                if let Some(id) = element.completes {
                    let Some(at) = pending
                        .iter()
                        .position(|pending| pending.id == id && pending.id != 0)
                    else {
                        refused.push(Refusal::Unknown);
                        continue;
                    };
                    let candidate = &pending[at];
                    let Some((_, original)) =
                        turns.iter().find(|(item, _)| *item == candidate.message)
                    else {
                        refused.push(Refusal::Unverified);
                        continue;
                    };
                    if let Err(refusal) = screen(
                        original,
                        &candidate.subject,
                        &candidate.text,
                        None,
                        None,
                        None,
                        guard,
                    ) {
                        refused.push(refusal);
                        continue;
                    }
                    let done = pending.remove(at);
                    add_source(&mut sources, &done.session);
                    cites.push((done.session.clone(), done.message.clone()));
                    changes.push(PassChange::DropPending(id));
                }
                add_source(&mut sources, session);
                let item = match target {
                    Some(index) => {
                        let item = &mut now[index];
                        for id in &sources {
                            add_source(&mut item.sources, id);
                        }
                        item.date = date;
                        item.kind = element.now_kind;
                        item.title.clone_from(&element.title);
                        item.text.clone_from(&element.text);
                        item.updated = draft.at;
                        item.said = Some(element.quote.clone());
                        item.clone()
                    }
                    None => {
                        let item = NowItem {
                            stem: Stem::new(date, &element.title),
                            date,
                            kind: element.now_kind,
                            sources,
                            updated: draft.at,
                            raised: None,
                            said: Some(element.quote.clone()),
                            closed: None,
                            title: element.title.clone(),
                            text: element.text.clone(),
                        };
                        now.push(item.clone());
                        item
                    }
                };
                changes.push(PassChange::Now(item, cites));
            }
        }
    }
    (changes, refused)
}

/// Whether a `now` item dated `date` is past its stay on `today`: more than
/// [`NOW_KEEP_DAYS`] days after its date.
#[must_use]
pub fn expired(date: Date, today: Date) -> bool {
    date + Duration::days(NOW_KEEP_DAYS) < today
}

/// Whether a `now` item is due for the weekly job to settle on `today`: it
/// is past its stay ([`expired`]) or a session closed it (§15.6).
#[must_use]
pub fn settles(item: &NowItem, today: Date) -> bool {
    item.closed.is_some() || expired(item.date, today)
}

/// The `now` items the block shows on `today` (§15.4): the open ones dated
/// [`NOW_SHOWN_DAYS`] days before `today` or later, oldest date first, so
/// passed items lead. A closed item is never shown; the tail up to
/// [`NOW_KEEP_DAYS`] stays in `now/` and in search.
#[must_use]
pub fn shown_now(now: &[NowItem], today: Date) -> Vec<&NowItem> {
    let mut shown: Vec<&NowItem> = now
        .iter()
        .filter(|item| item.closed.is_none() && item.date + Duration::days(NOW_SHOWN_DAYS) >= today)
        .collect();
    shown.sort_by(|left, right| {
        left.date
            .cmp(&right.date)
            .then_with(|| left.stem.cmp(&right.stem))
    });
    shown
}

/// The block's `## Now` line for `item` on `today`: `due <date>` for today
/// and later, `passed <date>` for the days before.
#[must_use]
pub fn now_line(item: &NowItem, today: Date) -> String {
    format!(
        "- {} · {} {} · {}",
        item.stem,
        if item.date < today { "passed" } else { "due" },
        scribe_store::record::nullable_date::format(item.date),
        item.title
    )
}

/// The memory block (§15.4): `## Profile (as of <date>)` with the profile
/// in full, `## Now` with the [`shown_now`] items on `today`, and
/// `## Milestones` with the last [`MILESTONE_LINES`], newest first. An empty
/// part prints its heading and `(none)`.
#[must_use]
pub fn block(
    profile: Option<&ProfileView>,
    now: &[NowItem],
    milestones: &[Milestone],
    today: Date,
) -> String {
    let mut out = String::new();
    match profile {
        Some(view) => {
            match view.as_of {
                Some(date) => out.push_str(&format!(
                    "## Profile (as of {})\n",
                    scribe_store::record::nullable_date::format(date)
                )),
                None => out.push_str("## Profile\n"),
            }
            out.push_str(view.text.trim_end());
            out.push('\n');
        }
        None => out.push_str("## Profile\n(none)\n"),
    }
    out.push_str("## Now\n");
    let now = shown_now(now, today);
    if now.is_empty() {
        out.push_str("(none)\n");
    }
    for item in now {
        out.push_str(&now_line(item, today));
        out.push('\n');
    }
    out.push_str("## Milestones\n");
    let shown = newest_milestones(milestones);
    if shown.is_empty() {
        out.push_str("(none)\n");
    }
    for milestone in shown {
        out.push_str(&format!(
            "- {} · {} · {}\n",
            milestone.stem,
            scribe_store::record::nullable_date::format(milestone.date),
            milestone.title
        ));
    }
    out
}

/// The milestones the block shows: the last [`MILESTONE_LINES`], newest
/// first.
#[must_use]
pub fn newest_milestones(milestones: &[Milestone]) -> Vec<&Milestone> {
    let mut shown: Vec<&Milestone> = milestones.iter().collect();
    shown.sort_by(|left, right| {
        right
            .date
            .cmp(&left.date)
            .then_with(|| right.stem.cmp(&left.stem))
    });
    shown.truncate(MILESTONE_LINES);
    shown
}
