//! Pure portrait shapes and rules (docs/design/portrait/2_design.md §1–§4,
//! §6): the sample's limits, the seeded draw, the text the reader is given,
//! the answer's checks and the file the `scribe-portrait` job writes.
//!
//! No I/O, no clock and no randomness: the caller passes the turns, the
//! times and the draw's seed (STD-02 R5).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use time::{Date, OffsetDateTime};

use crate::text::{finance_word, sensitive_word};

/// The fewest characters a drawn message has; a shorter one is counted as
/// too short.
pub const MIN_CHARS: usize = 20;

/// The most characters a drawn message has: a longer one is pasted material.
pub const MAX_CHARS: usize = 500;

/// How far back the sample reaches, in days.
pub const WINDOW_DAYS: i64 = 180;

/// The most messages in a sample.
pub const MAX_MESSAGES: usize = 1000;

/// The most characters in a sample, each message's text and its reply's tail
/// counted.
pub const MAX_SAMPLE_CHARS: usize = 300_000;

/// How much of a reply the reader sees: its last characters.
pub const REPLY_TAIL_CHARS: usize = 150;

/// The fewest eligible messages a run reads; with fewer it writes nothing.
pub const FLOOR: usize = 200;

/// The longest portrait, in characters.
pub const PORTRAIT_CHARS: usize = 6000;

/// The most lines.
pub const MAX_LINES: usize = 7;

/// The longest line, in characters.
pub const LINE_CHARS: usize = 200;

/// The fewest messages a line cites.
pub const LINE_CITES: usize = 3;

/// One typed turn that has a reply, before the draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The session it belongs to.
    pub session: String,
    /// The provider's message id.
    pub message: String,
    /// When it was sent.
    pub at: OffsetDateTime,
    /// The stored text.
    pub text: String,
    /// The reply's tail ([`reply_tail`]), already checked.
    pub reply: String,
}

impl Candidate {
    /// What it takes from [`MAX_SAMPLE_CHARS`].
    fn chars(&self) -> usize {
        self.text.chars().count() + self.reply.chars().count()
    }
}

/// SplitMix64: a small generator for the draw, seeded by the caller.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut state = self.0;
        state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        state ^ (state >> 31)
    }

    /// A number in `0..bound`, every one as likely (`bound` > 0).
    fn below(&mut self, bound: usize) -> usize {
        let bound = u64::try_from(bound).unwrap_or(u64::MAX);
        let zone = u64::MAX - (u64::MAX % bound);
        loop {
            let value = self.next();
            if value < zone {
                return usize::try_from(value % bound).unwrap_or(0);
            }
        }
    }
}

/// The days a sample covers, `YYYY-MM-DD`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortraitWindow {
    /// The first day.
    pub from: String,
    /// The last day.
    pub to: String,
}

/// What a sample number stands for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleRef {
    /// The sample number, from 1.
    #[serde(rename = "n")]
    pub number: usize,
    /// The session.
    pub session: String,
    /// The provider's message id.
    pub message: String,
}

/// What `prepare` returns: the sample and what was left out, or the reason
/// there is too little to read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedPortrait {
    /// Fewer than [`FLOOR`] eligible messages: the job reads nothing and
    /// writes nothing.
    pub too_little: bool,
    /// One line saying what was found.
    pub summary: String,
    /// The days read.
    pub window: PortraitWindow,
    /// Messages of [`MIN_CHARS`] to [`MAX_CHARS`] with a reply.
    pub eligible: usize,
    /// Messages under [`MIN_CHARS`] that otherwise qualify.
    pub too_short: usize,
    /// Messages of [`MIN_CHARS`] to [`MAX_CHARS`] left out for no reply,
    /// including those whose reply failed the checks.
    pub no_reply: usize,
    /// Messages drawn.
    pub count: usize,
    /// The text the reader is given; `None` when there is too little.
    pub sample: Option<String>,
    /// The sample numbers, in order.
    pub refs: Vec<SampleRef>,
}

/// The tally a sample's text opens with and its summary reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Messages of [`MIN_CHARS`] to [`MAX_CHARS`] with a reply.
    pub eligible: usize,
    /// Messages under [`MIN_CHARS`] that otherwise qualify.
    pub too_short: usize,
    /// Messages of [`MIN_CHARS`] to [`MAX_CHARS`] with no usable reply.
    pub no_reply: usize,
}

impl Tally {
    /// The share of otherwise qualifying messages left out as too short, in
    /// whole percent.
    #[must_use]
    pub fn short_percent(&self) -> usize {
        let all = self.eligible + self.too_short;
        if all == 0 {
            return 0;
        }
        (self.too_short * 100 + all / 2) / all
    }
}

/// One line: what an agent should do differently, with the messages it
/// rests on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortraitLine {
    /// One sentence.
    pub text: String,
    /// The sample numbers it rests on.
    pub cites: Vec<i64>,
}

/// The reader's answer, unchecked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortraitAnswer {
    /// The portrait, its claims citing sample numbers as `[n]` or
    /// `[n, m]`.
    pub portrait: String,
    /// At most [`MAX_LINES`] lines.
    pub lines: Vec<PortraitLine>,
}

/// What `apply` is given: the prepared numbering and header facts, the
/// reader's step output, and whether a refusal may be retried.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortraitApplyRequest {
    /// The days read.
    pub window: PortraitWindow,
    /// Messages drawn.
    pub count: usize,
    /// Messages left out for no reply.
    pub no_reply: usize,
    /// The sample numbers.
    pub refs: Vec<SampleRef>,
    /// The crew that read the sample: the header's model when the step
    /// output names none.
    pub crew: String,
    /// The reader's step output: the answer beside Orbit's record of the
    /// invocation ([`crate::activity_output`]).
    pub answer: Value,
    /// Whether a refusal returns a correction instead of failing.
    #[serde(default)]
    pub allow_retry: bool,
}

impl PortraitApplyRequest {
    /// The model the header names: the step output's `model` when Orbit
    /// recorded one, else the crew.
    #[must_use]
    pub fn model(&self) -> String {
        self.answer
            .get("model")
            .and_then(Value::as_str)
            .filter(|item| !item.trim().is_empty())
            .map_or_else(|| self.crew.clone(), str::to_owned)
    }
}

/// Why an answer is refused (§3); nothing is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortraitRefusal {
    /// `portrait_unknown_cite`: a citation that is not a sample number.
    UnknownCite,
    /// `portrait_thin_line`: a line citing fewer than [`LINE_CITES`]
    /// messages.
    ThinLine,
    /// `portrait_shape`: more than [`MAX_LINES`] lines, a line over
    /// [`LINE_CHARS`], an empty line or portrait, or a portrait over
    /// [`PORTRAIT_CHARS`].
    Shape,
    /// `portrait_sensitive`: text the redactor masks, or a listed finance
    /// or sensitive-event word.
    Sensitive,
}

impl PortraitRefusal {
    /// The stable code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::UnknownCite => "portrait_unknown_cite",
            Self::ThinLine => "portrait_thin_line",
            Self::Shape => "portrait_shape",
            Self::Sensitive => "portrait_sensitive",
        }
    }

    /// What the reader is told to fix on its one retry.
    #[must_use]
    pub fn correction(self) -> String {
        let fix = match self {
            Self::UnknownCite => String::from(
                "every citation must be a sample number shown in the sample, written as [n] or [n, m] with each number listed (no ranges), and every line's cites must be such numbers",
            ),
            Self::ThinLine => format!(
                "every line must cite at least {LINE_CITES} different sample numbers; drop a line the sample does not support that often"
            ),
            Self::Shape => format!(
                "return a non-empty portrait of at most {PORTRAIT_CHARS} characters and at most {MAX_LINES} lines, each one non-empty sentence of at most {LINE_CHARS} characters"
            ),
            Self::Sensitive => String::from(
                "remove every credential or secret value, financial detail and sensitive-event wording (illness, death, money troubles and the like) from the portrait and the lines",
            ),
        };
        format!("Your previous answer was refused ({}): {fix}.", self.code())
    }
}

/// The header facts of `memory/portrait.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// The day the portrait was written.
    pub date: Date,
    /// The days read.
    pub window: PortraitWindow,
    /// Messages read.
    pub count: usize,
    /// Messages left out for no reply.
    pub no_reply: usize,
    /// The model that read them.
    pub model: String,
}

/// A message's length as the sample counts it: its characters, surrounding
/// whitespace aside.
#[must_use]
pub fn typed_chars(text: &str) -> usize {
    text.trim().chars().count()
}

/// The last [`REPLY_TAIL_CHARS`] characters of `reply`, each run of
/// whitespace as one space.
#[must_use]
pub fn reply_tail(reply: &str) -> String {
    let flat = reply.split_whitespace().collect::<Vec<_>>().join(" ");
    let skip = flat.chars().count().saturating_sub(REPLY_TAIL_CHARS);
    flat.chars().skip(skip).collect()
}

/// The first day of the window that ends on `today`.
#[must_use]
pub fn window_start(today: Date) -> Date {
    today
        .checked_sub(time::Duration::days(WINDOW_DAYS))
        .unwrap_or(Date::MIN)
}

/// Draw the sample from `candidates`: a uniformly random order from `seed`,
/// taken while the sample stays within [`MAX_MESSAGES`] and
/// [`MAX_SAMPLE_CHARS`] (the first message that would pass the character
/// cap ends the draw, so a long message is as likely as a short one to be
/// drawn), then put in date order.
#[must_use]
pub fn draw(mut candidates: Vec<Candidate>, seed: u64) -> Vec<Candidate> {
    let mut rng = SplitMix64(seed);
    let mut chars = 0;
    let mut taken = 0;
    let total = candidates.len();
    while taken < total && taken < MAX_MESSAGES {
        let pick = taken + rng.below(total - taken);
        candidates.swap(taken, pick);
        let size = candidates[taken].chars();
        if chars + size > MAX_SAMPLE_CHARS {
            break;
        }
        chars += size;
        taken += 1;
    }
    candidates.truncate(taken);
    candidates.sort_by(|left, right| {
        (left.at, &left.session, &left.message).cmp(&(right.at, &right.session, &right.message))
    });
    candidates
}

/// Prepare the sample: [`PreparedPortrait`] with `too_little` set when
/// `tally.eligible` is under [`FLOOR`], else the drawn `sample` numbered in
/// date order, with the text the reader is given.
#[must_use]
pub fn prepare(window: PortraitWindow, tally: Tally, sample: &[Candidate]) -> PreparedPortrait {
    let too_little = tally.eligible < FLOOR;
    let summary = if too_little {
        format!(
            "too little to read: {} messages of {MIN_CHARS} to {MAX_CHARS} characters with a reply from {} to {}, fewer than {FLOOR}; nothing written",
            tally.eligible, window.from, window.to
        )
    } else {
        format!(
            "drew {} of {} messages of {MIN_CHARS} to {MAX_CHARS} characters with a reply from {} to {}; {} left out for no reply, {} as too short",
            sample.len(),
            tally.eligible,
            window.from,
            window.to,
            tally.no_reply,
            tally.too_short
        )
    };
    if too_little {
        return PreparedPortrait {
            too_little,
            summary,
            window,
            eligible: tally.eligible,
            too_short: tally.too_short,
            no_reply: tally.no_reply,
            count: 0,
            sample: None,
            refs: Vec::new(),
        };
    }
    let mut text = format!(
        "Left out as too short (under {MIN_CHARS} characters): {}% of the {} messages that otherwise qualify.\n",
        tally.short_percent(),
        tally.eligible + tally.too_short,
    );
    let mut refs = Vec::with_capacity(sample.len());
    for (index, turn) in sample.iter().enumerate() {
        let count = index + 1;
        let _ = write!(
            text,
            "\n[{count}] {}\nagent: …{}\nuser: {}\n",
            turn.at.date(),
            turn.reply,
            turn.text.trim()
        );
        refs.push(SampleRef {
            number: count,
            session: turn.session.clone(),
            message: turn.message.clone(),
        });
    }
    PreparedPortrait {
        too_little,
        summary,
        window,
        eligible: tally.eligible,
        too_short: tally.too_short,
        no_reply: tally.no_reply,
        count: sample.len(),
        sample: Some(text),
        refs,
    }
}

/// The sample numbers `[n]` and `[n, m, ...]` groups in `text` cite, in
/// order, each group as its byte range and numbers. A bracket that holds
/// anything but numbers (each optionally written `#n`) separated by commas
/// is text, not a citation.
fn cite_groups(text: &str) -> Vec<(std::ops::Range<usize>, Vec<i64>)> {
    let mut groups = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find('[').map(|index| from + index) {
        let Some(close) = text[open..].find(']').map(|index| open + index) else {
            break;
        };
        let inner = &text[open + 1..close];
        let numbers: Option<Vec<i64>> = inner
            .split(',')
            .map(|token| {
                let token = token.trim();
                let digits = token.strip_prefix('#').unwrap_or(token);
                (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
                    .then(|| digits.parse::<i64>().unwrap_or(i64::MAX))
            })
            .collect();
        match numbers {
            Some(numbers) if !inner.trim().is_empty() => {
                groups.push((open..close + 1, numbers));
                from = close + 1;
            }
            _ => from = open + 1,
        }
    }
    groups
}

/// Every sample number `text` cites.
#[must_use]
pub fn cites_in(text: &str) -> Vec<i64> {
    cite_groups(text)
        .into_iter()
        .flat_map(|(_, numbers)| numbers)
        .collect()
}

/// Check the reader's `answer` against a sample of `count` messages (§3),
/// in order: the shape, the citations, the lines' evidence, and the
/// model-free sensitive checks (`masks` says whether the redactor would
/// change a text).
///
/// # Errors
///
/// The first check that fails.
pub fn check(
    answer: &PortraitAnswer,
    count: usize,
    masks: &dyn Fn(&str) -> bool,
) -> Result<(), PortraitRefusal> {
    let over = |text: &str, cap: usize| text.chars().count() > cap;
    if answer.portrait.trim().is_empty()
        || over(&answer.portrait, PORTRAIT_CHARS)
        || answer.lines.len() > MAX_LINES
        || answer
            .lines
            .iter()
            .any(|line| line.text.trim().is_empty() || over(&line.text, LINE_CHARS))
    {
        return Err(PortraitRefusal::Shape);
    }
    let known = |inner_count: &i64| {
        usize::try_from(*inner_count).is_ok_and(|other_count| (1..=count).contains(&other_count))
    };
    let cited = cites_in(&answer.portrait).into_iter().chain(
        answer
            .lines
            .iter()
            .flat_map(|line| line.cites.iter().copied().chain(cites_in(&line.text))),
    );
    if cited.into_iter().any(|count| !known(&count)) {
        return Err(PortraitRefusal::UnknownCite);
    }
    if answer.lines.iter().any(|line| {
        let distinct: BTreeSet<i64> = line
            .cites
            .iter()
            .copied()
            .chain(cites_in(&line.text))
            .collect();
        distinct.len() < LINE_CITES
    }) {
        return Err(PortraitRefusal::ThinLine);
    }
    let texts = std::iter::once(answer.portrait.as_str())
        .chain(answer.lines.iter().map(|line| line.text.as_str()));
    for text in texts {
        if masks(text) || finance_word(text) || sensitive_word(text).is_some() {
            return Err(PortraitRefusal::Sensitive);
        }
    }
    Ok(())
}

/// A sample number's reference: the session and message, as a message hit
/// cites them.
fn reference(refs: &[SampleRef], other_count: i64) -> String {
    usize::try_from(other_count)
        .ok()
        .and_then(|count| refs.iter().find(|reference| reference.number == count))
        .map_or_else(
            || format!("#{other_count}"),
            |reference| {
                format!(
                    "session:{} message:{}",
                    one_line(&reference.session),
                    one_line(&reference.message)
                )
            },
        )
}

/// `text` with each citation group's numbers replaced by their references.
fn rewrite(text: &str, refs: &[SampleRef]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (range, numbers) in cite_groups(text) {
        out.push_str(&text[last..range.start]);
        let shown: Vec<String> = numbers
            .iter()
            .map(|number| reference(refs, *number))
            .collect();
        let _ = write!(out, "[{}]", shown.join("; "));
        last = range.end;
    }
    out.push_str(&text[last..]);
    out
}

/// `memory/portrait.md` for a checked `answer` (§4): the header, the
/// portrait, then the lines, every sample number replaced by its session
/// and message.
#[must_use]
pub fn render(header: &Header, answer: &PortraitAnswer, refs: &[SampleRef]) -> String {
    let mut out = format!(
        "# Portrait\n\n\
         - date: {}\n\
         - window: {} to {}\n\
         - messages read: {}\n\
         - left out for no reply: {}\n\
         - model: {}\n\n",
        header.date,
        one_line(&header.window.from),
        one_line(&header.window.to),
        header.count,
        header.no_reply,
        one_line(&header.model),
    );
    out.push_str(rewrite(answer.portrait.trim(), refs).as_str());
    out.push_str("\n\n## Lines\n\n");
    for line in &answer.lines {
        let cites: Vec<String> = line
            .cites
            .iter()
            .map(|count| reference(refs, *count))
            .collect();
        let _ = write!(out, "- {}", one_line(&rewrite(line.text.trim(), refs)));
        if !cites.is_empty() {
            let _ = write!(out, " [{}]", cites.join("; "));
        }
        out.push('\n');
    }
    out
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
