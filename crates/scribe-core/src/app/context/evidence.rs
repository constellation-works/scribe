//! Public evidence shapes and exact UTF-8 excerpt bounds shared by discovery and expansion.

use scribe_store::catalog::AnchorKey;
use scribe_store::{MessageFidelity, MessageRecord, PassageSpan};
use serde::Serialize;
use std::collections::BTreeMap;

use crate::app::message::span;
use crate::{Project, Speaker};

pub(super) const WORD_BUDGET: usize = 1200;

/// One source, with each contributing route counted once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Dossier {
    /// Identity supported by visible evidence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject_id: Option<String>,
    /// Source date for the anchor passage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    /// Direct neighbors and declared slots.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory: Option<Directory>,
    /// Name-only pointer without inherited facts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tentative: Option<String>,
    /// Record family.
    pub kind: &'static str,
    /// Entry or session cite. Message identity is in the passage.
    pub cite: String,
    /// Known project, if any.
    pub project: Option<Project>,
    /// Exact retained slice or record navigation snippet.
    pub text: String,
    /// Source key and UTF-8 byte offsets for a message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passage: Option<PassageSpan>,
    /// Message author.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<Speaker>,
    /// Fidelity of the retained bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fidelity: Option<MessageFidelity>,
    /// One-based ranks explaining selection.
    pub routes: BTreeMap<&'static str, u32>,
    /// Sum of reciprocal ranks.
    pub score: serde_json::Number,
}

/// Catalog results contain no synthesized statements.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Discovery {
    /// Completeness within this index and range.
    pub status: &'static str,
    /// Active catalog layers.
    pub layers: Vec<&'static str>,
    /// In descending reciprocal rank order.
    pub dossiers: Vec<Dossier>,
    /// Whether the display limits omitted evidence.
    pub truncated: bool,
    /// Route failures.
    pub warnings: Vec<&'static str>,
    /// Returned evidence words.
    pub words: usize,
}

impl Discovery {
    pub(super) fn unavailable() -> Self {
        Self {
            status: "unavailable",
            layers: vec!["record"],
            dossiers: Vec::new(),
            truncated: false,
            warnings: Vec::new(),
            words: 0,
        }
    }
}

/// A page of direct evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Directory {
    /// Stable anchor and scope.
    pub subject: AnchorKey,
    /// Distinct authorized records backing this identity.
    pub source_count: usize,
    /// Up to three direct source references. Inspect the anchor for all turns.
    pub citations: Vec<String>,
    /// Path and revision of a declared identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manifest: Option<String>,
    /// Page size.
    pub shown: usize,
    /// Eligible lines for this slot selection.
    pub total: usize,
    /// Direct links and facts only.
    pub lines: Vec<Line>,
    /// Next position for this generation and selection.
    pub next_cursor: Option<String>,
    #[serde(skip)]
    pub(super) words: usize,
}

/// An explicit declaration or a directly co-occurring reference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    /// Exact slot.
    pub slot: String,
    /// Declared value or normalized reference. An oversized value continues
    /// on the page named by the directory cursor.
    pub value: String,
    /// Words of the declared value before this run, nonzero when resumed.
    #[serde(skip_serializing_if = "is_zero")]
    pub value_from: usize,
    /// More of the declared value follows through `next_cursor`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub value_truncated: bool,
    /// Origin, never a claim of currency.
    pub state: &'static str,
    /// Calendar date.
    pub as_of: String,
    /// Manifest revision or retained source.
    pub cite: String,
    /// Distinct sources.
    pub evidence_count: usize,
    /// Next caller-selectable subject.
    pub subject_id: Option<String>,
    /// Later evidence for a declared fact.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub later_mentions: Option<Mentions>,
}

/// A warning about subsequent evidence without interpreting it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mentions {
    /// Meaning of the count.
    pub label: &'static str,
    /// Matches inside the search window.
    pub count: usize,
    /// Nearest dated citations.
    pub citations: Vec<String>,
    /// More eligible passages existed beyond the window.
    pub truncated: bool,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

pub(super) fn word_end(text: &str, words: usize) -> usize {
    let mut inside = false;
    let mut count = 0;
    for (index, letter) in text.char_indices() {
        if !letter.is_whitespace() && !inside {
            if count == words {
                return index;
            }
            count += 1;
        }
        inside = !letter.is_whitespace();
    }
    text.len()
}

pub(super) fn excerpt(item: &MessageRecord, hit: usize, words: usize) -> PassageSpan {
    let start = item.text[..hit]
        .char_indices()
        .rev()
        .filter(|(_, letter)| letter.is_whitespace())
        .nth(20)
        .map_or(0, |(index, letter)| index + letter.len_utf8());
    span(item, start, start + word_end(&item.text[start..], words))
}
