use std::num::NonZeroU32;
use time::macros::date;

use crate::entry::TagName;
use crate::tag::{TagDef, TagError, TagTable};

fn name(text: &str) -> TagName {
    text.parse().unwrap()
}

#[test]
fn the_defaults_include_the_agent_written_records() {
    let table = TagTable::defaults();
    let names: Vec<&str> = table.tags().iter().map(|def| def.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "decision",
            "handoff",
            "open-item",
            "preferences",
            "rule",
            "standard"
        ]
    );
    assert!(table.action(&name("preferences")).is_none());
    assert!(table.action(&name("handoff")).is_none());
    assert!(table.resolve("handoff").unwrap().requires_quote());
    let standard = table.action(&name("standard")).unwrap();
    assert!(standard.require_quote && !standard.ask_first);
    assert!(
        table.action(&name("idea")).is_none(),
        "idea is a config example"
    );
    assert!(table.action(&name("task")).is_none());
    assert!(table.action(&name("friction")).is_none());
    for (tag, aliases) in [
        ("decision", ["decisions", "dec"]),
        ("open-item", ["open-items", "item"]),
    ] {
        let def = table.get(&name(tag)).unwrap();
        assert!(def.action.is_none());
        assert_eq!(def.capture, crate::tag::CaptureRules::default());
        for alias in aliases {
            assert_eq!(table.resolve(alias), Some(def));
        }
    }
    for word in ["ask", "remind", "finding"] {
        assert!(table.resolve(word).is_none(), "{word} is no longer shipped");
    }
    assert_eq!(table.resolve("pref").unwrap().name.as_str(), "preferences");
    assert_eq!(
        table.resolve(" PREFERENCES ").unwrap().name.as_str(),
        "preferences"
    );
    assert!(table.resolve("rituals").is_none());
}

#[test]
fn a_word_claimed_by_two_tags_is_refused() {
    let tag = |other_name: &str, aliases: &[&str]| TagDef {
        name: name(other_name),
        aliases: aliases.iter().map(|alias| name(alias)).collect(),
        description: None,
        stale_after_days: None,
        action: None,
        require_quote: false,
        require_evidence: false,
        capture: crate::tag::CaptureRules::default(),
    };
    let err =
        TagTable::new(vec![tag("decisions", &["dec"]), tag("declines", &["dec"])]).unwrap_err();
    assert!(
        matches!(err, TagError::Ambiguous { ref word, .. } if word == "dec"),
        "{err:?}"
    );
    let err = TagTable::new(vec![tag("a", &["b"]), tag("b", &[])]).unwrap_err();
    assert!(
        matches!(err, TagError::Ambiguous { .. }),
        "a name and an alias collide"
    );
}

#[test]
fn review_after_counts_the_stale_days_from_creation() {
    let def = TagDef {
        name: name("preferences"),
        aliases: Vec::new(),
        description: None,
        stale_after_days: NonZeroU32::new(180),
        action: None,
        require_quote: false,
        require_evidence: false,
        capture: crate::tag::CaptureRules::default(),
    };
    assert_eq!(
        def.review_after(date!(2026 - 11 - 02)),
        Some(date!(2027 - 05 - 01))
    );
    let never = TagDef {
        stale_after_days: None,
        ..def
    };
    assert_eq!(never.review_after(date!(2026 - 11 - 02)), None);
}

#[test]
fn the_shipped_catchers_are_exactly_preference_and_standard() {
    use crate::tag::{CaptureFrom, CaptureRoute, CaptureRules, DEFAULT_MAX_OPEN};
    let table = TagTable::defaults();
    let names: Vec<&str> = table.tags().iter().map(|def| def.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "decision",
            "handoff",
            "open-item",
            "preferences",
            "rule",
            "standard"
        ]
    );
    assert_eq!(
        CaptureRules::shipped("handoff"),
        CaptureRules::default(),
        "handoff has no pass capture rules"
    );
    assert_eq!(
        table.resolve("preference").map(|def| def.name.as_str()),
        Some("preferences")
    );
    for tag in ["preferences", "standard", "rule"] {
        let rules = CaptureRules::shipped(tag);
        assert_eq!(rules.from(), Some(CaptureFrom::User), "{tag}");
        assert_eq!(rules.route(), Some(CaptureRoute::Propose), "{tag}");
        assert!(!rules.writes(), "{tag}");
        assert!(
            rules.pass_triggers().is_some_and(|items| !items.is_empty()),
            "{tag}"
        );
        assert!(rules.criteria.is_some() && rules.not.is_some(), "{tag}");
        assert_eq!(rules.max_open(), DEFAULT_MAX_OPEN, "{tag}");
    }
    assert!(
        table
            .resolve("standard")
            .and_then(|def| def.action)
            .is_some_and(|action| action.require_quote),
        "standard keeps its window and quote check"
    );
    // `idea` and `issue` are config examples now (specs/catchers.md).
    for tag in ["idea", "issue", "remind", "finding"] {
        assert_eq!(CaptureRules::shipped(tag), CaptureRules::default(), "{tag}");
        assert!(table.resolve(tag).is_none(), "{tag}");
    }
}

/// The shipped preference admission text, word for word as
/// specs/preference-claim-review.md approves it.
#[test]
fn the_shipped_preference_admission_matches_the_approved_design() {
    use crate::tag::{CAPTURE_TEXT_CHARS, CaptureRules};
    let rules = CaptureRules::shipped("preferences");
    let criteria = &rules.criteria.as_ref().unwrap().value;
    let not = &rules.not.as_ref().unwrap().value;
    assert_eq!(
        criteria,
        "Name the situation, future choice, and what is new in the supplied evidence. Retain a \
         plausible preference of unclear scope and explicitly say whether its reach beyond \
         this task or shift is uncertain. A changed default or narrower exception can \
         qualify."
    );
    assert_eq!(
        not,
        "Exclude acknowledgements, no-choice remarks (like cleaner) and guidance explicitly \
         limited to a task, shift or component. A shift alone is no limit; keep uncertain \
         reach. Omit equivalents shown in evidence; bare references prove nothing. One duty's \
         time bound does not limit another unless linked."
    );
    for text in [criteria, not] {
        assert!(text.chars().count() <= CAPTURE_TEXT_CHARS, "{text}");
        assert!(!text.chars().any(char::is_control), "{text}");
    }
}

#[test]
fn both_routes_give_the_pass_triggers_and_only_write_collects() {
    use crate::tag::{CaptureRoute, CaptureRules, Rule, RuleOrigin};
    let mut rules = CaptureRules::shipped("preferences");
    for (route, writes) in [(CaptureRoute::Propose, false), (CaptureRoute::Write, true)] {
        rules.route = Some(Rule {
            value: route,
            origin: RuleOrigin::Config { line: None },
        });
        assert!(rules.pass_triggers().is_some(), "{route:?}");
        assert_eq!(rules.writes(), writes, "{route:?}");
    }
}

#[test]
fn capture_from_and_route_accept_current_spellings_and_reject_retired_ones() {
    use crate::tag::{CaptureFrom, CaptureRoute};
    assert_eq!(CaptureFrom::parse("user"), Some(CaptureFrom::User));
    assert_eq!(
        CaptureFrom::parse("assistant"),
        Some(CaptureFrom::Assistant)
    );
    assert_eq!(CaptureFrom::parse("both"), Some(CaptureFrom::Both));
    assert_eq!(CaptureFrom::parse("daniel"), None);

    assert_eq!(CaptureRoute::parse("propose"), Some(CaptureRoute::Propose));
    assert_eq!(CaptureRoute::parse("write"), Some(CaptureRoute::Write));
    assert_eq!(CaptureRoute::parse("agent"), None);
}
