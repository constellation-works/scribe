//! Deterministic recovery after the model's one correction attempt.

use super::{BUDGETS, Distilled, Invalid, Rules, SEGMENT_CHARS, check, check_with_rules};
use crate::session_distill::{
    Budgets, NewSegmentAnswer, OpenSegment, PassMessage, SegmentAnswer, SessionAnswer,
    SessionWindowInput,
};

/// Where window messages sit, for placing new-segment starts.
struct Starts<'a> {
    conversation: &'a [PassMessage],
    request: &'a SessionWindowInput,
    /// The conversation index of the open segment's last message.
    last_open: Option<usize>,
}

impl Starts<'_> {
    fn window_index(&self, uuid: &str) -> Option<usize> {
        self.request
            .messages
            .iter()
            .position(|message| message.uuid == uuid)
    }

    fn follows(&self, uuid: &str) -> bool {
        self.last_open.is_none_or(|last| {
            self.conversation
                .iter()
                .position(|message| message.uuid == uuid)
                .is_some_and(|index| index > last)
        })
    }

    /// Whether the final check accepts this start as it stands.
    fn accepted(&self, uuid: &str) -> bool {
        self.window_index(uuid).is_some() && self.follows(uuid)
    }
}

/// Where a new segment with an invalid start went.
enum Placed {
    /// Appended to the open segment whole.
    Continued,
    /// Appended to the open segment and cut at the named boundary.
    Sealed(&'static str),
    /// Opened at this window index, with its start moved there.
    Opened(usize, NewSegmentAnswer),
}

/// Where `cut` may end the text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CutKind {
    /// At the last sentence end that fits, else at a word.
    SentenceOrWord,
    /// At a word only.
    Word,
}

/// Repair only header lengths, segment text lengths and starts outside the
/// window or at/before the previous open segment's last message. Other shape
/// defects still refuse the whole answer, including defects beyond a cut.
/// Call only after the existing model retry; the result is fully checked.
pub fn repair(
    mut answer: SessionAnswer,
    conversation: &[PassMessage],
    request: &SessionWindowInput,
) -> Result<Distilled, Invalid> {
    check_with_rules(
        answer.clone(),
        conversation,
        request,
        Budgets {
            title: usize::MAX,
            summary: usize::MAX,
            goals: usize::MAX,
            next: usize::MAX,
        },
        Rules::Repairable,
    )?;
    let mut repairs = Vec::new();
    cut_header(&mut answer, &mut repairs);

    let expected = request
        .previous
        .as_ref()
        .and_then(|previous| previous.open.as_ref());
    start_unexpected_open(&mut answer, expected, request)?;
    let over_open = answer
        .open
        .as_ref()
        .is_some_and(|answer| answer.text.trim().chars().count() > SEGMENT_CHARS);
    cut_segment_texts(&mut answer, &mut repairs);
    let forced_seal = relocate_starts(&mut answer, expected, conversation, request, &mut repairs)?;

    let seal_open = (over_open || forced_seal) && answer.new.is_empty();
    if seal_open {
        repairs.push(String::from(
            "repaired open segment: sealed at window end after text cut",
        ));
    }
    let mut distilled = check(answer, conversation, request)?;
    distilled.repairs = repairs;
    distilled.seal_open = seal_open;
    Ok(distilled)
}

/// Cut the title, summary and goals to their budgets, and drop `next` bullets
/// past its budget.
fn cut_header(answer: &mut SessionAnswer, repairs: &mut Vec<String>) {
    for (field, text, max) in [
        ("title", &mut answer.title, BUDGETS.title),
        ("summary", &mut answer.summary, BUDGETS.summary),
        ("goals", &mut answer.goals, BUDGETS.goals),
    ] {
        cut_field(field, text, max, repairs);
    }
    let items = super::next_items(&answer.next);
    let next_chars = items
        .iter()
        .map(|text| text.chars().count() + 2)
        .sum::<usize>()
        + items.len().saturating_sub(1);
    if next_chars > BUDGETS.next {
        let mut kept = Vec::new();
        let mut chars = 0;
        let mut boundary = "bullet";
        for item in items {
            let size = item.chars().count() + 2 + usize::from(!kept.is_empty());
            if chars + size > BUDGETS.next {
                if kept.is_empty() {
                    kept.push(cut(&item, BUDGETS.next - 2, CutKind::Word).0);
                    boundary = "word";
                }
                break;
            }
            chars += size;
            kept.push(item);
        }
        repairs.push(format!(
            "repaired next: cut at {boundary} boundary (budget {} characters)",
            BUDGETS.next
        ));
        answer.next = kept;
    }
}

/// Match check's tolerant unexpected-open conversion before repairing text
/// and ranges. Its segment count was checked above.
fn start_unexpected_open(
    answer: &mut SessionAnswer,
    expected: Option<&OpenSegment>,
    request: &SessionWindowInput,
) -> Result<(), Invalid> {
    if expected.is_none()
        && let Some(open) = answer.open.take()
    {
        let first = request.messages.first().ok_or_else(|| {
            Invalid::Segment(String::from("cannot repair starts_at in an empty window"))
        })?;
        answer.new.insert(
            0,
            NewSegmentAnswer {
                starts_at: first.uuid.clone(),
                heading: open.heading,
                text: open.text,
                topics: open.topics,
                related: open.related,
            },
        );
    }
    Ok(())
}

/// Cut the open and each new segment's text to the segment budget.
fn cut_segment_texts(answer: &mut SessionAnswer, repairs: &mut Vec<String>) {
    if let Some(open) = &mut answer.open {
        cut_field("open segment text", &mut open.text, SEGMENT_CHARS, repairs);
    }
    for (other_index, segment) in answer.new.iter_mut().enumerate() {
        cut_field(
            &format!("new segment {} text", other_index + 1),
            &mut segment.text,
            SEGMENT_CHARS,
            repairs,
        );
    }
}

/// Move each new segment whose `starts_at` the final check would refuse:
/// into the open segment, to the first message that can hold it, or to the
/// window's first message. Returns whether a segment was cut into the open
/// segment because no start could hold it.
fn relocate_starts(
    answer: &mut SessionAnswer,
    expected: Option<&OpenSegment>,
    conversation: &[PassMessage],
    request: &SessionWindowInput,
    repairs: &mut Vec<String>,
) -> Result<bool, Invalid> {
    let starts = Starts {
        conversation,
        request,
        last_open: expected
            .and_then(|segment| segment.last_message.as_ref())
            .and_then(|id| conversation.iter().position(|message| &message.uuid == id)),
    };
    // Starts the final check accepts as they stand; a relocated segment must
    // land before them, so the transcript order the check enforces holds.
    let earliest_kept = answer
        .new
        .iter()
        .filter(|answer| starts.follows(&answer.starts_at))
        .filter_map(|answer| starts.window_index(&answer.starts_at))
        .min();
    let mut kept = Vec::new();
    let mut relocated: Vec<NewSegmentAnswer> = Vec::new();
    let mut last_anchor = None;
    let mut forced_seal = false;
    for (index, mut segment) in std::mem::take(&mut answer.new).into_iter().enumerate() {
        if starts.accepted(&segment.starts_at) {
            kept.push(segment);
            continue;
        }
        if let Some(previous) = expected {
            let open = answer
                .open
                .get_or_insert_with(|| segment_answer_of(previous));
            match place_after_open(open, segment, &starts, earliest_kept, last_anchor) {
                Placed::Continued => repairs.push(format!(
                    "repaired new segment {} starts_at: continued the open segment",
                    index + 1
                )),
                Placed::Sealed(boundary) => {
                    forced_seal = true;
                    repairs.push(format!(
                        "repaired new segment {} starts_at: continued the open segment, cut at {boundary} boundary (budget {SEGMENT_CHARS} characters)",
                        index + 1
                    ));
                }
                Placed::Opened(at, placed) => {
                    last_anchor = Some(at);
                    relocated.push(placed);
                    repairs.push(format!(
                        "repaired new segment {} starts_at: opened at the first window message after the open segment",
                        index + 1
                    ));
                }
            }
            continue;
        }
        // No open segment: the first new segment starts the window.
        let first = request.messages.first().ok_or_else(|| {
            Invalid::Segment(String::from("cannot repair starts_at in an empty window"))
        })?;
        segment.starts_at.clone_from(&first.uuid);
        // Keep the content, ahead of valid later starts. The final check still
        // refuses collisions; never discard another new segment to make room.
        relocated.push(segment);
        repairs.push(format!(
            "repaired new segment {} starts_at: opened at the window's first message",
            index + 1
        ));
    }
    relocated.extend(kept);
    answer.new = relocated;
    Ok(forced_seal)
}

/// The previous open segment as an unchecked answer, to extend.
fn segment_answer_of(previous: &OpenSegment) -> SegmentAnswer {
    SegmentAnswer {
        heading: previous.heading.clone(),
        text: previous.text.clone(),
        topics: previous
            .topics
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect(),
        related: previous.related.iter().map(ToString::to_string).collect(),
    }
}

/// Place a new segment whose start is invalid when an open segment exists.
fn place_after_open(
    open: &mut SegmentAnswer,
    mut segment: NewSegmentAnswer,
    starts: &Starts<'_>,
    earliest_kept: Option<usize>,
    last_anchor: Option<usize>,
) -> Placed {
    let continuation = format!("{}\n\n{}", open.text.trim(), segment.text.trim());
    if continuation.chars().count() <= SEGMENT_CHARS {
        merge_into(open, segment, continuation);
        return Placed::Continued;
    }
    // The first window message after the open segment's last message
    // that the check can place before every start it keeps.
    let anchor = starts
        .request
        .messages
        .iter()
        .enumerate()
        .find(|(at, message)| {
            last_anchor.is_none_or(|last| *at > last)
                && earliest_kept.is_none_or(|kept| *at < kept)
                && starts.follows(&message.uuid)
        });
    let Some((at, first)) = anchor else {
        // No start can hold this content: it ends the open segment at
        // the window's end instead, cut to the segment budget.
        let (text, boundary) = cut(&continuation, SEGMENT_CHARS, CutKind::SentenceOrWord);
        merge_into(open, segment, text);
        return Placed::Sealed(boundary);
    };
    segment.starts_at.clone_from(&first.uuid);
    Placed::Opened(at, segment)
}

/// Append a new segment's content to the open segment. The open answer may
/// repeat a label, which the final check dedups, so count only distinct labels
/// against the cap: keep the first five distinct topics in input order.
fn merge_into(open: &mut SegmentAnswer, segment: NewSegmentAnswer, text: String) {
    open.text = text;
    let mut topics: Vec<String> = Vec::new();
    for topic in std::mem::take(&mut open.topics)
        .into_iter()
        .chain(segment.topics)
    {
        if !topics.contains(&topic) && topics.len() < 5 {
            topics.push(topic);
        }
    }
    open.topics = topics;
    for related in segment.related {
        if !open.related.contains(&related) {
            open.related.push(related);
        }
    }
}

fn cut_field(field: &str, text: &mut String, max: usize, repairs: &mut Vec<String>) {
    if text.trim().chars().count() > max {
        let (bounded, boundary) = cut(text.trim(), max, CutKind::SentenceOrWord);
        *text = bounded;
        repairs.push(format!(
            "repaired {field}: cut at {boundary} boundary (budget {max} characters)"
        ));
    }
}

/// Sentence punctuation must end a word; decimals and punctuation inside a
/// token do not count. A token with no word boundary is cut by Unicode char.
fn cut(text: &str, max: usize, kind: CutKind) -> (String, &'static str) {
    let prefix: String = text.chars().take(max).collect();
    if kind == CutKind::SentenceOrWord {
        let mut end = None;
        for (index, ch) in prefix.char_indices() {
            if matches!(ch, '.' | '!' | '?' | '。' | '！' | '？') {
                let mut after = index + ch.len_utf8();
                for closing in text[after..].chars() {
                    if !matches!(closing, '"' | '\'' | '”' | '’' | ')' | ']' | '}') {
                        break;
                    }
                    after += closing.len_utf8();
                }
                if after <= prefix.len()
                    && (matches!(ch, '。' | '！' | '？')
                        || text[after..].chars().next().is_none_or(char::is_whitespace))
                {
                    end = Some(after);
                }
            }
        }
        if let Some(end) = end {
            return (prefix[..end].trim_end().to_owned(), "sentence");
        }
    }
    let prefix: String = text.chars().take(max.saturating_sub(1)).collect();
    let boundary = if text[prefix.len()..].starts_with(char::is_whitespace) {
        Some(prefix.len())
    } else {
        prefix.rfind(char::is_whitespace)
    };
    let word = boundary
        .map_or(prefix.as_str(), |end| &prefix[..end])
        .trim_end();
    (format!("{word}…"), "word")
}
