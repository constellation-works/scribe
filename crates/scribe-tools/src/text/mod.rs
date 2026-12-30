//! Text primitives every layer may use: the ranking tokens search and the
//! consistency routine compare (§6.2), the sensitive and finance words the
//! memory rules and stored messages check (§13.8), and word splitting and
//! whole-word phrase matching. These pure functions and constants perform
//! no I/O (STD-02 R5). The SHA-256 hashes a cite and a transcript boundary
//! carry are the store's (`scribe_store::digest`).
//!
//! Beside them: the quote check ([`verbatim`]), the claim checks
//! ([`claim`]), the trigger phrases ([`trigger`]), the Markdown code fence
//! tracker ([`Fence`]) and POSIX shell-word quoting ([`shell_word`], and
//! [`replay_word`] for a printed command).

pub mod claim;
pub mod trigger;
pub mod verbatim;

use serde::{Deserialize, Serialize};
use std::fmt::{self, Write as _};

pub use scribe_store::output_escapes;

/// Words that carry no meaning for ranking.
const STOPWORDS: &[&str] = &[
    "about", "above", "after", "again", "all", "also", "and", "any", "are", "because", "been",
    "before", "being", "between", "both", "but", "can", "could", "did", "does", "doing", "done",
    "each", "for", "from", "had", "has", "have", "having", "her", "here", "him", "his", "how",
    "into", "its", "just", "let", "like", "made", "make", "may", "more", "most", "much", "must",
    "not", "now", "off", "once", "only", "other", "our", "out", "over", "own", "please", "same",
    "say", "said", "she", "should", "some", "such", "than", "that", "the", "their", "them", "then",
    "there", "these", "they", "this", "those", "through", "too", "under", "until", "very", "was",
    "way", "were", "what", "when", "where", "which", "while", "who", "whom", "why", "will", "with",
    "would", "yes", "you", "your", "yours",
];

/// Words that mark financial detail; an element holding one is refused
/// (§13.8). Matched on whole words, case aside.
pub const FINANCE_WORDS: &[&str] = &[
    "salary",
    "salaries",
    "paycheck",
    "wage",
    "wages",
    "income",
    "balance",
    "debt",
    "debts",
    "owe",
    "owes",
    "owed",
    "loan",
    "loans",
    "mortgage",
    "iban",
    "net worth",
    "bank account",
    "account number",
    "card number",
    "credit card",
    "routing number",
];

/// Words that mark a sensitive event, with its kind: when one matches, the
/// element is sensitive whatever the model said (§13.8).
pub const SENSITIVE_WORDS: &[(&str, SensitiveKind)] = &[
    ("died", SensitiveKind::Loss),
    ("passed away", SensitiveKind::Loss),
    ("funeral", SensitiveKind::Loss),
    ("death", SensitiveKind::Loss),
    ("miscarriage", SensitiveKind::Loss),
    ("hospital", SensitiveKind::Health),
    ("surgery", SensitiveKind::Health),
    ("diagnosed", SensitiveKind::Health),
    ("diagnosis", SensitiveKind::Health),
    ("cancer", SensitiveKind::Health),
    ("divorce", SensitiveKind::Relationship),
    ("divorced", SensitiveKind::Relationship),
    ("breakup", SensitiveKind::Relationship),
    ("separated", SensitiveKind::Relationship),
    ("pregnant", SensitiveKind::Family),
    ("pregnancy", SensitiveKind::Family),
];

/// What kind of sensitive event an item records (§13.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SensitiveKind {
    /// A death or a loss.
    Loss,
    /// A health event, never its detail.
    Health,
    /// A relationship event.
    Relationship,
    /// A family event.
    Family,
}

impl SensitiveKind {
    /// The kind's name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Loss => "loss",
            Self::Health => "health",
            Self::Relationship => "relationship",
            Self::Family => "family",
        }
    }
}

impl fmt::Display for SensitiveKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The Markdown code fence a reader of a text is in, if any. Three or more
/// backticks, with no further backtick on the line, or three or more tildes,
/// after any leading whitespace, open one. A line of the same mark, at least
/// as many of them and only whitespace after, closes it. An unclosed fence
/// runs to the end of the text.
#[derive(Debug, Default)]
pub struct Fence {
    /// The open fence's mark and how many of it opened the fence.
    open: Option<(char, usize)>,
}

impl Fence {
    /// Whether the lines read so far leave a fence open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Read the next line of the text: whether it is part of a fence, as the
    /// line that opens one, a line inside it or the line that closes it.
    pub fn holds(&mut self, line: &str) -> bool {
        let trimmed = line.trim_start();
        if let Some((mark, len)) = self.open {
            let after = trimmed.trim_start_matches(mark);
            // The marks are one byte each, so the byte difference counts them.
            if trimmed.len() - after.len() >= len && after.trim().is_empty() {
                self.open = None;
            }
            return true;
        }
        let Some(mark @ ('`' | '~')) = trimmed.chars().next() else {
            return false;
        };
        let len = trimmed.chars().take_while(|&ch| ch == mark).count();
        let has_further_backtick = mark == '`' && trimmed.chars().skip(len).any(|ch| ch == '`');
        if len >= 3 && !has_further_backtick {
            self.open = Some((mark, len));
        }
        self.is_open()
    }
}

/// The ranking tokens of `text` (§6.2): lowercase, split on anything not a
/// letter or digit, stopwords and tokens under three characters dropped,
/// and a light suffix strip (`-ing`, `-ed`, `-es`, `-s`, then a final `-e`,
/// so `merge`, `merges`, `merged` and `merging` are one token).
#[must_use]
pub fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3 && !STOPWORDS.contains(word))
        .map(stem)
        .collect()
}

fn stem(word: &str) -> String {
    let mut stem = word;
    for suffix in ["ing", "ed", "es", "s"] {
        if let Some(base) = stem.strip_suffix(suffix)
            && base.chars().count() >= 3
            && !(suffix == "s" && base.ends_with('s'))
        {
            stem = base;
            break;
        }
    }
    if stem.chars().count() > 3
        && let Some(base) = stem.strip_suffix('e')
    {
        stem = base;
    }
    stem.to_owned()
}

/// Lowercase `text`, then collect its nonempty runs of letters and digits.
#[must_use]
pub fn folded_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether `phrase` matches consecutive prepared `tokens` exactly. Each
/// literal space separates parts, including empty parts at adjacent spaces
/// or at the ends. Comparison preserves case and punctuation in both inputs.
#[must_use]
pub fn has_token_phrase(tokens: &[String], phrase: &str) -> bool {
    let wanted: Vec<&str> = phrase.split(' ').collect();
    tokens
        .windows(wanted.len())
        .any(|items| items.iter().zip(&wanted).all(|(left, right)| left == right))
}

/// Whether the lowercased words in `text` contain `phrase` as supplied.
#[must_use]
pub fn has_phrase(text: &str, phrase: &str) -> bool {
    has_token_phrase(&folded_words(text), phrase)
}

/// The kind of the first sensitive word in `text`, if any.
#[must_use]
pub fn sensitive_word(text: &str) -> Option<SensitiveKind> {
    SENSITIVE_WORDS
        .iter()
        .find(|(word, _)| has_phrase(text, word))
        .map(|(_, kind)| *kind)
}

/// Whether `text` holds a listed finance word.
#[must_use]
pub fn finance_word(text: &str) -> bool {
    FINANCE_WORDS.iter().any(|word| has_phrase(text, word))
}

/// `value` as one POSIX shell word that still names it once printed:
/// [`shell_word`], or, when it holds a character the output sink escapes
/// ([`output_escapes`]), its bytes rebuilt by [`printf_word`]. `None` when
/// such a value ends in a newline, which command substitution would strip.
#[must_use]
pub fn replay_word(value: &str) -> Option<String> {
    if !value.chars().any(output_escapes) {
        return Some(shell_word(value));
    }
    (!value.ends_with('\n')).then(|| printf_word(value.as_bytes(), ""))
}

/// One POSIX shell word that rebuilds `bytes` from `printf` octal escapes,
/// followed by the literal `suffix`, which must mean itself inside a single
/// quoted `printf` format. The shell strips newlines that end the result, so a
/// caller whose `bytes` may end in one passes a suffix or prints no command.
#[must_use]
pub fn printf_word(bytes: &[u8], suffix: &str) -> String {
    let mut octal = String::new();
    for byte in bytes {
        // Writing into a `String` cannot fail.
        let _ = write!(octal, "\\{byte:03o}");
    }
    format!("\"$(printf '{octal}{suffix}')\"")
}

/// `value` as one POSIX shell word: bare when it holds only characters a
/// shell reads as themselves, else single-quoted with each `'` closed,
/// escaped and reopened. An empty value is quoted, so it stays one word.
#[must_use]
pub fn shell_word(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_@%+=:,./-".contains(ch));
    if plain {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}
