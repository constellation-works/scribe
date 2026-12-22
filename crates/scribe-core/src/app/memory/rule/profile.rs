//! `memory/profile.md`: one document, who the user is now
//! (docs/design/0-scribe/2_design.md §15.5, §15.6). Its seven `## ` headings
//! are fixed here, in order; the weekly job rebuilds it and preserves the
//! Pinned body after trimming trailing newlines, carriage returns, spaces
//! and tabs from both bodies. No I/O.

use std::collections::BTreeSet;

use super::{finance_word, sensitive_word};

pub use scribe_tools::memory_refresh::{HEADINGS, PROFILE_CHARS};

/// The longest hand-edit diff the job reads, in characters.
pub const DIFF_CHARS: usize = 4000;

/// The heading whose body the job copies unchanged.
pub const PINNED: &str = "Pinned";

/// Why the job's profile is refused (§15.6); nothing is written and the
/// cursor stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileRefusal {
    /// `profile_shape`: not the seven headings, in order.
    Shape,
    /// `profile_pinned`: Pinned changed.
    Pinned,
    /// `profile_too_long`: over [`PROFILE_CHARS`].
    TooLong,
    /// `profile_unknown_link`: a linked entry id that does not exist.
    UnknownLink,
    /// `profile_sensitive`: a credential (the redactor changes it), a
    /// finance word or a sensitive event outside Pinned.
    Sensitive,
}

impl ProfileRefusal {
    /// The stable code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Shape => "profile_shape",
            Self::Pinned => "profile_pinned",
            Self::TooLong => "profile_too_long",
            Self::UnknownLink => "profile_unknown_link",
            Self::Sensitive => "profile_sensitive",
        }
    }
}

/// The profile of a store with none yet: the seven headings, empty.
#[must_use]
pub fn template() -> String {
    let mut out = String::new();
    for heading in HEADINGS {
        out.push_str("## ");
        out.push_str(heading);
        out.push_str("\n\n");
    }
    out
}

/// The profile's sections as (heading, body), when it holds exactly the
/// seven headings in order and nothing before the first; the body is the
/// text after its heading line up to the next heading.
#[must_use]
pub fn sections(text: &str) -> Option<Vec<(&str, &str)>> {
    let mut out: Vec<(&str, &str)> = Vec::new();
    let mut head: Option<&str> = None;
    let mut body_start = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if let Some(heading) = bare.strip_prefix("## ") {
            match head {
                Some(heading) => out.push((heading, &text[body_start..offset])),
                None => {
                    if !text[..offset].trim().is_empty() {
                        return None;
                    }
                }
            }
            head = Some(heading.trim_end());
            body_start = offset + line.len();
        }
        offset += line.len();
    }
    out.push((head?, &text[body_start..]));
    let names: Vec<&str> = out.iter().map(|(heading, _)| *heading).collect();
    (names == HEADINGS).then_some(out)
}

/// The Pinned section's body with its trailing blank lines removed, when the
/// profile has the fixed shape.
#[must_use]
pub fn pinned(text: &str) -> Option<&str> {
    sections(text)?
        .into_iter()
        .find(|(heading, _)| *heading == PINNED)
        .map(|(_, body)| body.trim_end_matches(['\n', '\r', ' ', '\t']))
}

/// `text` with its Pinned body set back to `pinned_before` when the body is
/// exactly `pinned_before` as `mask` (the redactor) rewrites it: `prepare`
/// sends the profile masked, so a faithful copy of a Pinned that holds a
/// configured secret or credential shape comes back masked, and the user's
/// own Pinned is what the rebuild keeps (§15.6). Any other `text`, including
/// one whose Pinned the redactor leaves alone, is returned unchanged.
#[must_use]
pub fn unmask_pinned(text: &str, pinned_before: &str, mask: &dyn Fn(&str) -> String) -> String {
    let before = pinned_before.trim_end_matches(['\n', '\r', ' ', '\t']);
    let masked = mask(before);
    let Some(parts) = sections(text) else {
        return text.to_owned();
    };
    // Pinned is the last of the fixed headings, so its body ends the text.
    let Some((_, body)) = parts.last().filter(|(heading, _)| *heading == PINNED) else {
        return text.to_owned();
    };
    let now = body.trim_end_matches(['\n', '\r', ' ', '\t']);
    if masked == before || now != masked {
        return text.to_owned();
    }
    let head = &text[..text.len() - body.len()];
    let tail = &body[now.len()..];
    format!("{head}{before}{tail}")
}

/// Check a rebuilt profile (§15.6): the seven headings in order; Pinned
/// equal to `pinned_before` (trailing blank lines aside); at most
/// [`PROFILE_CHARS`]; every `<tag>-<n>` it names, for a tag in `tags`, in
/// `known`; and outside Pinned, text the redactor leaves alone with no
/// finance or sensitive-event word. Pinned is the user's own text and is
/// not gated.
///
/// # Errors
///
/// The first check that fails.
pub fn check(
    text: &str,
    pinned_before: &str,
    tags: &[String],
    known: &BTreeSet<String>,
    masks: &dyn Fn(&str) -> bool,
) -> Result<(), ProfileRefusal> {
    let parts = sections(text).ok_or(ProfileRefusal::Shape)?;
    let pinned_now = pinned(text).unwrap_or_default();
    if pinned_now != pinned_before.trim_end_matches(['\n', '\r', ' ', '\t']) {
        return Err(ProfileRefusal::Pinned);
    }
    if text.chars().count() > PROFILE_CHARS {
        return Err(ProfileRefusal::TooLong);
    }
    let generated: String = parts
        .iter()
        .filter(|(heading, _)| *heading != PINNED)
        .map(|(heading, body)| format!("## {heading}\n{body}"))
        .collect();
    if links(&generated, tags).iter().any(|id| !known.contains(id)) {
        return Err(ProfileRefusal::UnknownLink);
    }
    if masks(&generated) || finance_word(&generated) || sensitive_word(&generated).is_some() {
        return Err(ProfileRefusal::Sensitive);
    }
    Ok(())
}

/// Whether the generated sections of `text` (every section but Pinned) hold
/// a known user name (`profile_named`, §15.6). Pinned is the user's own
/// text and is not read. A profile without the fixed shape holds none: its
/// shape is refused first.
#[must_use]
pub fn names_generated(text: &str, guard: &super::Guard) -> bool {
    sections(text).is_some_and(|parts| {
        parts
            .iter()
            .filter(|(heading, _)| *heading != PINNED)
            .any(|(heading, body)| super::names_in(heading, guard) || super::names_in(body, guard))
    })
}

/// The entry ids `text` names: a word `<tag>-<n>` for a tag in `tags`.
#[must_use]
pub fn links(text: &str, tags: &[String]) -> Vec<String> {
    text.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'))
        .filter(|word| {
            word.rsplit_once('-').is_some_and(|(tag, name)| {
                !name.is_empty()
                    && name.bytes().all(|byte| byte.is_ascii_digit())
                    && tags.iter().any(|token| token == tag)
            })
        })
        .map(str::to_owned)
        .collect()
}

/// A line diff from `old` to `new`: each removed line as `- `, each added as
/// `+ `, unchanged lines left out; cut at [`DIFF_CHARS`] on a line with
/// `…`. Empty when they are equal.
#[must_use]
pub fn diff(old: &str, new: &str) -> String {
    let other_items: Vec<&str> = old.lines().collect();
    let items: Vec<&str> = new.lines().collect();
    // Longest common subsequence table, from the end.
    let mut table = vec![vec![0_u32; items.len() + 1]; other_items.len() + 1];
    for other_index in (0..other_items.len()).rev() {
        for inner_index in (0..items.len()).rev() {
            table[other_index][inner_index] = if other_items[other_index] == items[inner_index] {
                table[other_index + 1][inner_index + 1].saturating_add(1)
            } else {
                table[other_index + 1][inner_index].max(table[other_index][inner_index + 1])
            };
        }
    }
    let mut lines: Vec<String> = Vec::new();
    let (mut index, mut inner_index) = (0, 0);
    while index < other_items.len() || inner_index < items.len() {
        if index < other_items.len()
            && inner_index < items.len()
            && other_items[index] == items[inner_index]
        {
            index += 1;
            inner_index += 1;
        } else if inner_index < items.len()
            && (index == other_items.len()
                || table[index][inner_index + 1] >= table[index + 1][inner_index])
        {
            lines.push(format!("+ {}", items[inner_index]));
            inner_index += 1;
        } else {
            lines.push(format!("- {}", other_items[index]));
            index += 1;
        }
    }
    let mut out = String::new();
    for line in lines {
        if out.chars().count() + line.chars().count() + 1 > DIFF_CHARS {
            out.push('…');
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}
