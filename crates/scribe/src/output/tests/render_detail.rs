use cw_cli::Mode;
use time::macros::datetime;

use super::render_fixture::{
    HEART, PROSE, SESSION_A, entry, group, instructed_candidate, proposal, render_show,
    render_show_at, session_payload, transcript,
};
use crate::output::Record;
use crate::output::common::record::AuthorPayload;
use crate::output::session::HandoffPayload;

#[test]
fn the_detail_view_keeps_the_content_whole() {
    // STD-01 R15: show is where a cut table cell is read in full.
    let long = "word ".repeat(60);
    let record = Record::Entry(Box::new(entry(
        "preferences-1",
        &format!("{long}\nsecond line"),
    )));
    // A pipe has no width, so nothing wraps; on a terminal the value wraps
    // at its words and every word is still there.
    let text = render_show_at(Mode::Table, None, &record);
    assert!(text.contains(long.trim_end()), "{text}");
    assert!(text.contains("second line"), "{text}");
    let text = render_show_at(Mode::Table, Some(40), &record);
    assert_eq!(text.matches("word").count(), 60, "{text}");
    assert!(text.contains("second line"), "{text}");
}

/// A `show` at `width` columns in a table, and what the same view prints
/// with no width.
fn shown_at(width: usize, record: &Record) -> (String, String) {
    (
        render_show_at(Mode::Table, Some(width), record),
        render_show(Mode::Table, record),
    )
}

/// Every line fits `width`, and the words of `text` are whole: the lines
/// read back as `text` once the indent and the breaks are gone.
fn assert_wrapped(out: &str, width: usize, label: &str, text: &str) {
    use unicode_width::UnicodeWidthStr;

    assert!(out.lines().all(|line| line.width() <= width), "{out}");
    let indent = " ".repeat(12.max(label.len() + 1));
    let words: Vec<&str> = text.split_whitespace().collect();
    let line = out
        .lines()
        .position(|line| line.starts_with(label))
        .unwrap_or_else(|| panic!("no {label} in {out}"));
    let mut read = Vec::new();
    for (count, other_line) in out.lines().skip(line).enumerate() {
        let line = if count == 0 {
            other_line.strip_prefix(label).unwrap().trim()
        } else if let Some(rest) = other_line.strip_prefix(&indent) {
            rest.trim()
        } else {
            break;
        };
        read.extend(line.split_whitespace());
        if read.len() >= words.len() {
            break;
        }
    }
    assert_eq!(read, words, "{out}");
    let first = out.lines().nth(line).unwrap();
    assert!(
        out.lines()
            .skip(line + 1)
            .take(1)
            .all(|line| line.starts_with(&indent) && !line.starts_with(&format!("{indent} "))),
        "{first}\n{out}"
    );
}

#[test]
fn an_entry_show_wraps_its_content_under_the_value() {
    let record = Record::Entry(Box::new(entry("preferences-1", PROSE)));
    let (wrapped, whole) = shown_at(40, &record);
    assert_wrapped(&wrapped, 40, "content", PROSE);
    assert!(whole.contains(&format!("content     {PROSE}\n")), "{whole}");
}

#[test]
fn a_narrow_entry_show_places_values_below_labels() {
    use unicode_width::UnicodeWidthStr;

    let record = Record::Entry(Box::new(entry("preferences-1", PROSE)));
    for width in [18, 19] {
        let (out, _) = shown_at(width, &record);
        assert!(out.lines().all(|line| line.width() <= width), "{out}");
        let content = out.split_once("content\n").unwrap().1;
        let words: Vec<_> = content
            .split_whitespace()
            .take(PROSE.split_whitespace().count())
            .collect();
        assert_eq!(words, PROSE.split_whitespace().collect::<Vec<_>>(), "{out}");
    }
}

#[test]
fn an_entry_show_fits_wide_emoji_sequences_and_keeps_every_one() {
    use unicode_width::UnicodeWidthStr;

    const COUNT: usize = 40;
    let content = HEART.repeat(COUNT);
    let record = Record::Entry(Box::new(entry("preferences-1", &content)));
    for width in [18, 40] {
        let (out, whole) = shown_at(width, &record);
        assert!(out.lines().all(|line| line.width() <= width), "{out}");
        assert_eq!(out.matches(HEART).count(), COUNT, "{out}");
        assert_eq!(out.matches('\u{2764}').count(), COUNT, "{out}");
        assert_eq!(out.matches('\u{FE0F}').count(), COUNT, "{out}");
        assert!(
            whole.contains(&format!("content     {content}\n")),
            "{whole}"
        );
    }
}

#[test]
fn a_group_show_wraps_its_summary_and_prints_one_seat_per_line() {
    let record = Record::Group(Box::new(group("g-1", Some(PROSE))));
    let (wrapped, whole) = shown_at(40, &record);
    assert_wrapped(&wrapped, 40, "summary", PROSE);
    assert!(
        wrapped.contains("seats       editor (reviewer):"),
        "{wrapped}"
    );
    let seats: Vec<&str> = wrapped
        .lines()
        .skip_while(|line| !line.starts_with("seats"))
        .collect();
    assert!(
        seats
            .iter()
            .any(|line| line.starts_with("            checker (reviewer):")),
        "{wrapped}"
    );
    let (roomy, _) = shown_at(120, &record);
    assert!(
        roomy.contains(
            "seats       editor (reviewer): first-session -> second-session [handoff: -]\n            checker (reviewer): third-session [handoff: -]\n"
        ),
        "{roomy}"
    );
    assert!(
        whole.contains("[handoff: -]; checker (reviewer): third-session [handoff: -]"),
        "{whole}"
    );
}

#[test]
fn a_tag_show_wraps_its_description() {
    let tag: scribe_core::StoreTag = serde_json::from_value(serde_json::json!({
        "name": "preferences",
        "aliases": [],
        "description": PROSE,
        "stale_after_days": null,
        "author": {"kind": "agent", "name": "opus"},
        "updated_by": null,
        "created": "2026-11-15T10:00:00Z",
        "updated": "2026-11-15T10:00:00Z"
    }))
    .unwrap();
    let (wrapped, whole) = shown_at(40, &Record::Tag(Box::new(tag)));
    assert_wrapped(&wrapped, 40, "description", PROSE);
    assert!(whole.contains(&format!("description {PROSE}\n")), "{whole}");
}

#[test]
fn a_session_show_wraps_its_values_and_section_bodies() {
    let mut session = session_payload(SESSION_A, PROSE, &["ci"]);
    session.summary = PROSE.to_owned();
    session.goals = format!("{PROSE}\n{PROSE}");
    session.next = PROSE.to_owned();
    session.handoffs = Some(vec![HandoffPayload {
        id: String::from("handoffs-1"),
        author: AuthorPayload {
            kind: "agent",
            name: String::from("opus"),
        },
        created: datetime!(2026-11-02 19:40:00 UTC),
        project: String::from("scribe"),
        quote: None,
        content: PROSE.to_owned(),
        handoff_mode: None,
    }]);
    let record = Record::Session(Box::new(session));
    let (wrapped, whole) = shown_at(40, &record);
    assert_wrapped(&wrapped, 40, "title", PROSE);
    let body: Vec<&str> = wrapped
        .lines()
        .skip_while(|line| *line != "## Summary")
        .skip(1)
        .take_while(|line| !line.starts_with("## Goals"))
        .filter(|line| !line.is_empty())
        .collect();
    assert_eq!(
        body,
        [
            "alpha bravo charlie delta echo foxtrot",
            "golf hotel india juliet kilo lima mike"
        ]
    );
    assert!(whole.contains(&format!("## Summary\n{PROSE}\n")), "{whole}");
    assert!(whole.contains("handoffs-1"), "{whole}");
}

#[test]
fn a_failing_session_show_names_its_last_error_and_retry_time() {
    let mut session = session_payload(SESSION_A, "Widget plan", &["widgets"]);
    session.failures = 3;
    session.last_error = Some(String::from("model_timeout"));
    session.last_failed = Some(datetime!(2026-11-02 19:40:00 UTC));
    session.retry_after = Some(datetime!(2026-11-02 20:00:00 UTC));
    let (_, whole) = shown_at(100, &Record::Session(Box::new(session.clone())));
    let failures = whole
        .lines()
        .find(|line| line.starts_with("failures"))
        .unwrap_or_else(|| panic!("{whole}"));
    assert!(
        failures.ends_with("3, last model_timeout at 11-02 19:40"),
        "{failures}"
    );
    let retry = whole
        .lines()
        .find(|line| line.starts_with("retry after"))
        .unwrap_or_else(|| panic!("{whole}"));
    assert!(retry.ends_with("11-02 20:00"), "{retry}");
    session.failures = 0;
    session.last_error = None;
    session.last_failed = None;
    session.retry_after = None;
    let (_, passing) = shown_at(100, &Record::Session(Box::new(session)));
    assert!(!passing.contains("failures"), "{passing}");
    assert!(!passing.contains("retry after"), "{passing}");
}

#[test]
fn a_proposal_show_wraps_its_reason() {
    let record = Record::Proposal(Box::new(proposal("p-1", "stale", PROSE)));
    let (wrapped, whole) = shown_at(40, &record);
    assert_wrapped(&wrapped, 40, "reason", PROSE);
    assert!(whole.contains(&format!("reason      {PROSE}\n")), "{whole}");
    let candidate = Record::Proposal(Box::new(instructed_candidate("p-2")));
    let (wrapped, _) = shown_at(40, &candidate);
    assert!(
        wrapped.lines().all(|line| line.chars().count() <= 40),
        "{wrapped}"
    );
}

#[test]
fn a_transcript_show_wraps_its_first_prompt() {
    let record = Record::Transcript(Box::new(transcript(SESSION_A, PROSE)));
    let (wrapped, whole) = shown_at(40, &record);
    assert_wrapped(&wrapped, 40, "first_prompt", PROSE);
    assert!(
        whole.contains(&format!("first_prompt {PROSE}\n")),
        "{whole}"
    );
}
