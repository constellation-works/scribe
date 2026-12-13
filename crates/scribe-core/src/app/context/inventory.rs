//! Gate 0 is an explicit, reproducible lexical estimate, never a claim extractor.

use scribe_store::MessageRecord;
use serde::Serialize;
use std::collections::BTreeMap;

/// Counts and fraction over retained turns, with no records or excerpts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Denominator.
    pub total: usize,
    /// Turns with explicit assertion or correction language and a referent.
    pub self_contained: usize,
    /// Numerator divided by denominator, undefined for an empty sample.
    pub share: Option<serde_json::Number>,
}

impl Counts {
    fn add(&mut self, supported: bool) {
        self.total += 1;
        self.self_contained += usize::from(supported);
        self.share = serde_json::Number::from_f64(self.self_contained as f64 / self.total as f64);
    }
}

/// Dry inventory, broken down by kind and speaker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Inventory {
    /// Availability of the database.
    pub available: bool,
    /// Measurement method.
    pub method: &'static str,
    /// Retained sample.
    #[serde(flatten)]
    pub counts: Counts,
    /// Kinds are mutually exclusive.
    pub by_kind: BTreeMap<&'static str, Counts>,
    /// Cited assistant words are a separate population.
    pub by_speaker: BTreeMap<&'static str, Counts>,
    /// Never assume the missing side is present.
    pub assistant_coverage: &'static str,
}

pub(super) fn measure(records: &[MessageRecord], available: bool) -> Inventory {
    let mut report = Inventory {
        available,
        method: "english_lexical_v1",
        counts: Counts::default(),
        by_kind: BTreeMap::new(),
        by_speaker: BTreeMap::new(),
        assistant_coverage: "cited_only",
    };
    for record in records {
        let (kind, supported) = classify(&record.text);
        report.counts.add(supported);
        report.by_kind.entry(kind).or_default().add(supported);
        report
            .by_speaker
            .entry(record.role.as_str())
            .or_default()
            .add(supported);
    }
    report
}

fn classify(text: &str) -> (&'static str, bool) {
    let text = text.trim().to_lowercase();
    let words: Vec<_> = text
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let has = |choices: &[&str]| words.iter().any(|word| choices.contains(word));
    if text.ends_with('?') {
        return ("question", false);
    }
    if has(&[
        "it", "this", "that", "those", "these", "above", "latter", "former", "same", "instead",
    ]) || text.contains("go with the ")
        || matches!(
            text.trim_end_matches(['.', '!']),
            "yes" | "no" | "ok" | "okay" | "sure" | "do it" | "agreed"
        )
    {
        return ("dependent_reply", false);
    }
    if words.len() >= 4
        && has(&[
            "correction",
            "actually",
            "incorrect",
            "wrong",
            "replace",
            "not",
            "never",
        ])
    {
        return (
            "correction",
            has(&[
                "is", "are", "must", "should", "use", "replace", "was", "were", "has", "needs",
                "owns", "handles", "requires",
            ]),
        );
    }
    if words.len() >= 3
        && has(&[
            "is", "are", "was", "were", "must", "should", "owns", "requires", "prefer", "handles",
            "uses", "has", "needs", "belongs", "always",
        ])
    {
        return ("assertion", true);
    }
    if has(&["please", "use", "add", "fix", "run", "update", "scribe"]) {
        return ("instruction", false);
    }
    ("other", false)
}

#[cfg(test)]
mod tests {
    use super::classify;

    #[test]
    fn missing_referent_is_not_an_assertion() {
        assert_eq!(
            classify("go with the second one"),
            ("dependent_reply", false)
        );
        assert_eq!(
            classify("It is always required."),
            ("dependent_reply", false)
        );
        assert_eq!(classify("Council owns cancellations."), ("assertion", true));
        assert_eq!(
            classify("Correction: council owns bookings, not refunds."),
            ("correction", true)
        );
        assert_eq!(classify("Who owns bookings?"), ("question", false));
    }
}
