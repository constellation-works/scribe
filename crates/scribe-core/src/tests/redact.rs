//! The redactor built from a `Config` (`Config::redactor`), whose
//! config left the store with `config` (ORB-27921 PR 5-13).

use scribe_store::fixture::{T0, entry};
use scribe_store::testing::redact::{
    SECRET, entry_fields, entry_records, outcome, proposal, proposal_fields, session_fields,
    session_with_term,
};

use crate::config::Config;
use crate::{MIN_SECRET_CHARS, Redactor};

#[test]
fn a_configured_secret_is_masked_in_every_covered_field() {
    let config = Config::parse("[redact]\nenv = [\"GITHUB_TOKEN\"]\n").unwrap();
    let redactor = config.redactor(|name| (name == "GITHUB_TOKEN").then(|| SECRET.to_owned()));
    let leak = format!("the token is {SECRET}, keep it");
    let masked = "the token is [redacted:GITHUB_TOKEN], keep it";

    let mut other_entry = entry("preferences-1", T0);
    other_entry.retirement_reason = Some(String::new());
    other_entry.quote = Some(String::new());
    other_entry.evidence = Some(String::new());
    other_entry.instruction = Some(crate::Instruction {
        session: "s-1".parse().unwrap(),
        message: String::from("m-1"),
        at: T0,
        quote: Some(String::new()),
    });
    other_entry.outcome = Some(outcome());
    entry_records(&mut other_entry);
    for (_, text) in entry_fields(&mut other_entry) {
        *text = leak.clone();
    }
    redactor.entry(&mut other_entry);
    for (name, text) in entry_fields(&mut other_entry) {
        assert_eq!(text, masked, "{name}");
    }

    let mut record = session_with_term();
    for (_, text) in session_fields(&mut record) {
        *text = leak.clone();
    }
    redactor.session(&mut record);
    for (name, text) in session_fields(&mut record) {
        assert_eq!(text, masked, "{name}");
    }

    let mut other_proposal = proposal();
    for (_, text) in proposal_fields(&mut other_proposal) {
        *text = leak.clone();
    }
    redactor.proposal(&mut other_proposal);
    for (name, text) in proposal_fields(&mut other_proposal) {
        assert_eq!(text, masked, "{name}");
    }
}

#[test]
fn short_unset_and_overlapping_values_are_handled() {
    let short = "x".repeat(MIN_SECRET_CHARS - 1);
    let config = Config::parse("[redact]\nenv = [\"SHORT\", \"MISSING\"]\n").unwrap();
    let configured = config.redactor(|name| (name == "SHORT").then(|| short.clone()));
    assert_eq!(
        configured.mask(&short),
        short,
        "configured value is too short"
    );
    assert_eq!(
        configured.mask("ordinary text"),
        "ordinary text",
        "missing value"
    );
    let redactor = Redactor::new([
        (String::from("SHORT"), short.clone()),
        (String::from("INNER"), String::from("abcdefgh")),
        (String::from("OUTER"), String::from("abcdefgh-ijkl")),
    ]);
    assert_eq!(redactor.mask(&short), short, "too short to mask");
    assert_eq!(
        redactor.mask("abcdefgh-ijkl"),
        "[redacted:OUTER]",
        "longest first"
    );
    assert_eq!(redactor.mask("abcdefgh"), "[redacted:INNER]");
    let unset = Config::default().redactor(|_| None);
    assert_eq!(
        unset.mask("ordinary stored text"),
        "ordinary stored text",
        "an unset redactor masks no configured value"
    );
    assert!(
        !unset.mask(SECRET).contains(SECRET),
        "a credential shape is masked even with no configured value"
    );
    let debug = format!("{redactor:?}");
    assert!(
        !debug.contains("abcdefgh"),
        "Debug never shows a value: {debug}"
    );
}
