//! What a handoff is about, for the line of a session that has no record
//! (docs/design/0-scribe/specs/brief-handoffs.md): the beginning of the
//! first sentence under `## State`, as one plain line.
//!
//! An agent wrote the text and it reaches every new chat unasked, so what
//! is taken from it is one line of words: no line break, no control
//! character, no Markdown mark that opens a block, and never more than
//! [`SUBJECT_CHARS`] characters as the brief prints them. The brief still
//! prints it inside its block of derived data, where `<` and `>` are
//! written as escapes.
//!
//! Pure values, no I/O (STD-02 R5).

use scribe_tools::text::{Fence, output_escapes};

use crate::app::entry;

/// The longest subject, in characters as the brief prints them: a `<` or
/// `>` counts as the four of its escape.
pub const SUBJECT_CHARS: usize = 100;

/// What Scribe writes in place of a secret (`scribe-store`'s `redact.rs`).
const MASK: &str = "[redacted:";

/// `text` on one line: control characters and runs of whitespace, newlines
/// included, become one space.
pub(super) fn one_line(text: &str) -> String {
    text.chars()
        .map(|ch| if output_escapes(ch) { ' ' } else { ch })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The subject of a handoff whose body is `content`: the beginning of the
/// first sentence under `## State`. `None` when the body has no such
/// heading or no words under it.
pub(super) fn subject(content: &str) -> Option<String> {
    let state = entry::state_section(content)?;
    let opening = one_line(&opening(state).replace('`', ""));
    let line = cut(sentence(&opening));
    (!line.is_empty()).then_some(line)
}

/// The words `state` begins with: its first paragraph, list item or line
/// of code, without the marks that make it one, up to the end of its
/// first sentence.
fn opening(state: &str) -> String {
    let mut words = String::new();
    let mut fence = Fence::default();
    for line in state.lines() {
        let was_open = fence.is_open();
        let fenced = fence.holds(line);
        let line = line.trim();
        // The line that opens a block of code, or closes it, has no words.
        if fenced && !(was_open && fence.is_open()) {
            if !words.is_empty() {
                break;
            }
            continue;
        }
        let (marked, rest) = if fenced {
            (false, line)
        } else {
            unmarked(line)
        };
        if rest.is_empty() || (marked && !words.is_empty()) {
            // A blank line, or the next item or heading, ends what began.
            if !words.is_empty() {
                break;
            }
            continue;
        }
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(rest);
        // A line of code is taken alone: the next line is another command.
        if fenced || sentence(&words).len() < words.len() || ends_sentence(&words) {
            break;
        }
    }
    words
}

/// `line` without the marks that begin a Markdown block (a quote, a
/// heading, a list item, a task box), and whether it had one. A line of
/// marks alone, as a rule is, has no words left.
fn unmarked(line: &str) -> (bool, &str) {
    let mut rest = line;
    loop {
        let before = rest;
        rest = rest.trim_start();
        if let Some(quoted) = rest.strip_prefix('>') {
            rest = quoted;
        } else if let Some(item) = ["- ", "* ", "+ ", "[ ] ", "[x] ", "[X] "]
            .iter()
            .find_map(|mark| rest.strip_prefix(mark))
        {
            rest = item;
        } else if let Some(title) = rest.trim_start_matches('#').strip_prefix(' ')
            && rest.starts_with('#')
        {
            rest = title;
        } else if let Some(item) = numbered(rest) {
            rest = item;
        }
        if rest.len() == before.len() {
            break;
        }
    }
    let rest = rest.trim();
    let words = if rest
        .chars()
        .all(|ch| matches!(ch, '-' | '*' | '_' | '=' | '#' | ' '))
    {
        ""
    } else {
        rest
    };
    (words.len() < line.len(), words)
}

/// What follows the number of a numbered list item (`1. `, `12) `).
fn numbered(line: &str) -> Option<&str> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let rest = &line[digits..];
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
}

/// The first sentence of `text`, with the mark that ends it: up to the
/// first `.`, `!` or `?` that a space follows. The whole of a text that
/// has none.
fn sentence(text: &str) -> &str {
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        if matches!(ch, '.' | '!' | '?')
            && chars.peek().is_some_and(|(_, next)| next.is_whitespace())
        {
            return &text[..at + ch.len_utf8()];
        }
    }
    text
}

/// Whether `text` ends where a sentence does.
fn ends_sentence(text: &str) -> bool {
    text.ends_with(['.', '!', '?'])
}

/// `line` cut to [`SUBJECT_CHARS`] as the brief prints it, `…` last when
/// something was left out. The cut falls between characters, and never
/// inside what the brief writes as an escape or inside a mask.
fn cut(line: &str) -> String {
    let mut out = String::new();
    let mut width = 0usize;
    let mut rest = line;
    while !rest.is_empty() {
        let unit = unit(rest);
        let after = &rest[unit.len()..];
        // What comes after the last unit needs no room for the `…`.
        let room = SUBJECT_CHARS - usize::from(!after.is_empty());
        if width + printed(unit) > room {
            out.truncate(out.trim_end().len());
            out.push('…');
            return out;
        }
        out.push_str(unit);
        width += printed(unit);
        rest = after;
    }
    out
}

/// What `rest` begins with that is kept or left out whole: a mask, or one
/// character.
fn unit(rest: &str) -> &str {
    if let Some(name) = rest.strip_prefix(MASK)
        && let Some(end) = name.find(']')
        && end > 0
        && name[..end]
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
    {
        return &rest[..MASK.len() + end + 1];
    }
    let first = rest.chars().next().map_or(0, char::len_utf8);
    &rest[..first]
}

/// How many characters the brief prints for `unit`.
fn printed(unit: &str) -> usize {
    unit.chars()
        .map(|ch| if matches!(ch, '<' | '>') { 4 } else { 1 })
        .sum()
}
