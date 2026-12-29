use cw_cli::Mode;
use scribe_core::ShortIds;
use scribe_core::app::message::Holders;
use time::macros::datetime;

use super::fixture::{
    HEART, NOW, PROSE, SESSION_A, at_width, columns_of, entries, entry, fits, group, headers,
    instructed_candidate, left_out, proposal, render_list, render_show, render_show_at,
    session_payload, sink_at, transcript, written,
};
use crate::output::common::record::{AuthorPayload, WarningPayload};
use crate::output::common::table::short_time;
use crate::output::search::{self, Page};
use crate::output::session::{HandoffPayload, SessionHandoffsPayload};
use crate::output::tag::TagPayload;
use crate::output::{HitPayload, Record, Records, list, show};

#[test]
fn the_short_time_is_the_clock_for_today_and_the_day_and_clock_for_an_earlier_day() {
    // STD-01 R38: one short UTC form across every human view.
    let now = datetime!(2026-11-23 12:00:00 UTC);
    assert_eq!(short_time(datetime!(2026-11-23 09:05:59 UTC), now), "09:05");
    assert_eq!(short_time(datetime!(2026-11-23 00:00:00 UTC), now), "00:00");
    assert_eq!(short_time(datetime!(2026-11-23 23:59:00 UTC), now), "23:59");
    assert_eq!(
        short_time(datetime!(2026-11-22 23:59:00 UTC), now),
        "11-22 23:59"
    );
    assert_eq!(
        short_time(datetime!(2026-01-02 03:04:05 UTC), now),
        "01-02 03:04"
    );
    // A later day is not today either.
    assert_eq!(
        short_time(datetime!(2026-11-24 00:00:00 UTC), now),
        "11-24 00:00"
    );
}

#[test]
fn the_short_time_reads_both_instants_in_utc() {
    // 23:30 on the 22nd at UTC-5 is 04:30 on the 23rd in UTC: today.
    let now = datetime!(2026-11-23 12:00:00 UTC);
    assert_eq!(short_time(datetime!(2026-11-22 23:30:00 -5), now), "04:30");
    // `now` at 01:00 on the 23rd at UTC+2 is 23:00 on the 22nd in UTC.
    let now = datetime!(2026-11-23 01:00:00 +2);
    assert_eq!(short_time(datetime!(2026-11-22 22:00:00 UTC), now), "22:00");
    assert_eq!(
        short_time(datetime!(2026-11-23 01:00:00 UTC), now),
        "11-23 01:00"
    );
}

#[test]
fn a_short_time_whose_utc_time_leaves_the_supported_range_is_a_dash() {
    // ORB-27257: a record keeps the offset it was written with, so its local
    // time can sit at the supported bound while its UTC time does not.
    let now = datetime!(2026-11-23 12:00:00 UTC);
    // 9999-12-30 23:00 at UTC-1 is 9999-12-31 00:00 UTC.
    assert_eq!(
        short_time(datetime!(9999-12-30 23:00:00 -1), now),
        "12-31 00:00"
    );
    // 9999-12-31 23:00 at UTC-1 is 10000-01-01 00:00 UTC: out of range.
    assert_eq!(short_time(datetime!(9999-12-31 23:00:00 -1), now), "-");
    // The lower bound: -9999-01-01 00:30 at UTC+1 is in year -10000 UTC.
    assert_eq!(short_time(datetime!(-9999-01-01 00:30:00 +1), now), "-");
}

#[test]
fn a_table_list_prints_today_as_a_clock_and_an_earlier_day_with_its_date() {
    // The table is the human view; plain keeps the full instant (STD-01 R9).
    let mut today = entry("today-1", "Written today");
    today.created = datetime!(2026-11-23 09:05:00 UTC);
    let earlier = entry("earlier-1", "Written on an earlier day");
    let records = entries(vec![today, earlier]);
    let table = render_list(Mode::Table, &records, 2, &[]);
    let created: Vec<&str> = table.lines().skip(1).collect();
    assert!(
        created[0].contains(" 09:05 ") && !created[0].contains("11-23"),
        "{table}"
    );
    assert!(created[1].contains(" 01-02 03:04 "), "{table}");
    let plain = render_list(Mode::Plain, &records, 2, &[]);
    assert!(plain.contains("2026-11-23T09:05:00Z"), "{plain}");
    assert!(plain.contains("2026-01-02T03:04:05Z"), "{plain}");
}

#[test]
fn a_table_show_prints_the_short_time_and_plain_and_json_keep_the_full_instant() {
    let mut today = entry("today-1", "Written today");
    today.created = datetime!(2026-11-23 09:05:00 UTC);
    let record = Record::Entry(Box::new(today));
    let table = render_show(Mode::Table, &record);
    let field = |label: &str| {
        table
            .lines()
            .find(|line| line.starts_with(label))
            .map(|line| line[label.len()..].trim().to_owned())
    };
    assert_eq!(field("created").as_deref(), Some("09:05"), "{table}");
    assert_eq!(field("updated").as_deref(), Some("01-02 03:04"), "{table}");
    let plain = render_show(Mode::Plain, &record);
    assert!(plain.contains("2026-11-23T09:05:00Z"), "{plain}");
    let json = render_show(Mode::Json, &record);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["created"], "2026-11-23T09:05:00Z");
    assert_eq!(value["updated"], "2026-01-02T03:04:05Z");
}

#[test]
fn handoff_only_session_renders_switch_state_in_every_mode() {
    let at = datetime!(2026-11-22 10:00:00 UTC);
    let mut payload = SessionHandoffsPayload {
        id: String::from("s-on"),
        has_record: false,
        project: String::from("scribe"),
        on: true,
        due: true,
        summary: String::new(),
        goals: String::new(),
        next: String::new(),
        handoffs: vec![HandoffPayload {
            id: String::from("handoff-1"),
            author: AuthorPayload {
                kind: "agent",
                name: String::from("opus"),
            },
            created: at,
            project: String::from("scribe"),
            quote: Some(String::from("write a handoff")),
            content: String::from("## State\nReady."),
            handoff_mode: None,
        }],
    };

    let handoffs = Record::SessionHandoffs(Box::new(payload.clone()));
    let json: serde_json::Value =
        serde_json::from_str(&render_show(Mode::Json, &handoffs)).unwrap();
    assert_eq!(json["has_record"], false);
    assert_eq!(json["on"], true);
    assert_eq!(json["due"], true);

    let plain = render_show(Mode::Plain, &handoffs);
    assert!(
        plain.starts_with("s-on\thandoff-only\tyes\tscribe\t-\t2026-11-22T10:00:00Z\t"),
        "{plain}"
    );

    let table = render_show(Mode::Table, &handoffs);
    assert!(table.contains("no catalog record yet"), "{table}");
    assert!(
        table
            .lines()
            .any(|line| line.starts_with("on ") && line.contains("yes")),
        "{table}"
    );
    assert!(
        table
            .lines()
            .any(|line| line.starts_with("due ") && line.contains("yes")),
        "{table}"
    );

    payload.on = false;
    payload.due = false;
    let off_table = render_show(Mode::Table, &Record::SessionHandoffs(Box::new(payload)));
    assert!(
        off_table.contains("session was not switched on"),
        "{off_table}"
    );
}

// The group list table holds short values: a seat count, no seat chains,
// opener or summary (STD-01 R15); an absent value is `-` (R14).
#[test]
fn the_group_list_table_holds_short_values_and_counts_seats() {
    let mut closed = group("g-1", Some("Review complete."));
    closed.opened = String::from("2026-11-22T23:30:00-05:00");
    closed.closed = Some(String::from("2026-11-24T00:30:00+02:00"));
    let records = Records::Groups(vec![closed, group("g-2", None)]);
    let text = render_list(Mode::Table, &records, 2, &[]);
    assert_eq!(
        text,
        "ID   TITLE           KIND    PROJECT  OPENED       CLOSED  SEATS\n\
         g-1  Release review  review  scribe   04:30        22:30       2\n\
         g-2  Release review  review  scribe   11-22 09:00  -           2\n"
    );
}

#[test]
fn only_the_group_title_truncates_on_a_narrow_terminal() {
    let mut long = group("g-1", None);
    long.title = "A title that is far too long to fit on a narrow terminal".into();
    let mut narrow = sink_at(Mode::Table, Some(80));
    list(
        &mut narrow,
        &ShortIds::default(),
        NOW,
        &Records::Groups(vec![long]),
        1,
        &[],
        None,
    )
    .unwrap();
    let text = written(narrow);
    for line in text.lines() {
        assert!(line.chars().count() <= 80, "line too wide: {line:?}");
    }
    assert_eq!(text.matches('…').count(), 1, "{text}");
    assert!(text.lines().nth(1).unwrap().contains("g-1"), "{text}");
}

#[test]
fn the_group_plain_line_and_show_keep_every_field_and_dash_an_absent_one() {
    let records = Records::Groups(vec![group("g-2", None)]);
    let plain = render_list(Mode::Plain, &records, 1, &[]);
    let fields: Vec<&str> = plain.trim_end().split('\t').collect();
    assert_eq!(fields.len(), 11, "{plain:?}");
    assert!(
        fields[8].contains("first-session -> second-session"),
        "{plain:?}"
    );
    assert_eq!(fields[4], "2026-11-22T09:00:00Z");
    assert_eq!(fields[9..], ["-", "-"]);

    let mut shown_group = group("g-1", Some("Review complete."));
    shown_group.closed = Some(String::from("2026-11-22T10:00:00Z"));
    shown_group.formation_handoff = Some("g-1@7".parse().unwrap());
    let shown = render_show(Mode::Table, &Record::Group(Box::new(shown_group)));
    for label in ["opener", "related", "seats", "summary", "formation handoff"] {
        assert!(shown.lines().any(|line| line.starts_with(label)), "{shown}");
    }
    assert!(
        shown
            .lines()
            .any(|line| line.starts_with("opened") && line.ends_with("11-22 09:00")),
        "{shown}"
    );
    assert!(
        shown
            .lines()
            .any(|line| line.starts_with("closed") && line.ends_with("11-22 10:00")),
        "{shown}"
    );
    assert!(shown.contains("first-session -> second-session"), "{shown}");
}

#[test]
fn instruction_times_in_table_views_use_the_invocation_utc_day() {
    for (at, short, original_day) in [
        (datetime!(2026-11-22 23:30:00 -5), "04:30", "2026-11-22"),
        (
            datetime!(2026-11-23 01:15:00 +5),
            "11-22 20:15",
            "2026-11-23",
        ),
    ] {
        let mut proposal_payload = instructed_candidate("p-1");
        proposal_payload.instruction.as_mut().unwrap().at = at;
        let mut payload = entry("preferences-1", "content");
        payload.approved_by = proposal_payload.settled_author.clone();
        payload.instruction = proposal_payload.instruction.clone();
        let entry_record = Record::Entry(Box::new(payload));
        let proposal_record = Record::Proposal(Box::new(proposal_payload.clone()));
        let proposals = Records::Proposals(vec![proposal_payload]);
        for table in [
            render_show(Mode::Table, &entry_record),
            render_show(Mode::Table, &proposal_record),
            render_list(Mode::Table, &proposals, 1, &[]),
        ] {
            assert!(table.contains(&format!(", {short})")), "{table}");
        }
        for plain in [
            render_show(Mode::Plain, &entry_record),
            render_show(Mode::Plain, &proposal_record),
            render_list(Mode::Plain, &proposals, 1, &[]),
        ] {
            assert!(plain.contains(&format!(", {original_day})")), "{plain}");
        }
        for record in [&entry_record, &proposal_record] {
            let json: serde_json::Value =
                serde_json::from_str(&render_show(Mode::Json, record)).unwrap();
            assert!(
                json["instruction"]["at"]
                    .as_str()
                    .unwrap()
                    .starts_with(original_day)
            );
        }
    }
}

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

#[test]
fn the_plain_form_is_one_tab_separated_line_per_record_with_text_flattened() {
    // STD-01 R9: a line break in the content must not split the record.
    let records = entries(vec![
        entry("preferences-1", "one\ntwo\tthree"),
        entry("preferences-2", ""),
    ]);
    let text = render_list(Mode::Plain, &records, 2, &[]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines,
        [
            "preferences-1\tactive\tscribe\tci,release\t2026-01-02T03:04:05Z\tone two three\tuser\t-",
            "preferences-2\tactive\tscribe\tci,release\t2026-01-02T03:04:05Z\t-\tuser\t-",
        ]
    );
}

#[test]
fn entry_tables_fit_terminal_and_keep_content_readable() {
    use unicode_width::UnicodeWidthStr;

    let mut first = entry(
        "preferences-1",
        "Readable content with enough words to fill a terminal column",
    );
    first.project = "a-very-long-project-name-界".repeat(2);
    first.topics = vec!["wide-topic-界".repeat(5)];
    first.author.kind = "agent";
    first.author.name = "an-extremely-long-agent-name".repeat(2);
    first.state = Some("withdrawn");
    let mut second = entry("open-item-2", "Another readable entry with some text");
    second.topics.clear();
    second.state = Some("open");
    let records = entries(vec![first, second]);
    for width in [1, 10, 40, 80, 100, 120] {
        let mut sink = sink_at(Mode::Table, Some(width));
        list(&mut sink, &ShortIds::default(), NOW, &records, 2, &[], None).unwrap();
        let text = written(sink);
        assert_eq!(text.lines().count(), 3, "{text}");
        assert!(
            text.lines().all(|line| line.width() <= width),
            "width {width}: {text}"
        );
        if width >= 80 {
            assert!(text.contains("Readable content"), "width {width}: {text}");
            assert!(text.contains("withdrawn"), "{text}");
        }
    }
    let piped = render_list(Mode::Table, &records, 2, &[]);
    assert!(piped.contains("wide-topic-界"));
    assert!(piped.contains("an-extremely-long-agent-name"));
    assert!(piped.contains("Readable content with enough words to fill a terminal column"));
    let plain = render_list(Mode::Plain, &records, 2, &[]);
    assert!(plain.lines().all(|line| line.split('\t').count() == 9));
    let json = render_list(Mode::Json, &records, 2, &[]);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        value["entries"][0]["content"],
        "Readable content with enough words to fill a terminal column"
    );
    assert_eq!(value["entries"][0]["state"], "withdrawn");
}

#[test]
fn entry_terminal_table_omits_empty_optional_columns() {
    let mut item = entry("preferences-1", "Readable content");
    item.project.clear();
    item.topics.clear();
    let records = entries(vec![item]);
    let mut sink = sink_at(Mode::Table, Some(120));
    list(&mut sink, &ShortIds::default(), NOW, &records, 1, &[], None).unwrap();
    let text = written(sink);
    assert!(!text.contains("PROJECT"), "{text}");
    assert!(!text.contains("TOPICS"), "{text}");
    assert!(text.contains("AUTHOR"), "{text}");
    let piped = render_list(Mode::Table, &records, 1, &[]);
    assert!(
        piped.contains("PROJECT") && piped.contains("TOPICS"),
        "{piped}"
    );
}

#[test]
fn an_empty_list_is_empty_stdout_in_human_modes_and_an_empty_envelope_in_json() {
    // STD-01 R16 (and R7: JSON mode always emits one document).
    for (records, key) in [
        (entries(Vec::new()), "entries"),
        (
            Records::Sessions {
                items: Vec::new(),
                active_column: false,
            },
            "sessions",
        ),
        (Records::Proposals(Vec::new()), "proposals"),
        (Records::Tags(Vec::new()), "tags"),
        (Records::Transcripts(Vec::new()), "transcripts"),
    ] {
        assert_eq!(render_list(Mode::Plain, &records, 0, &[]), "");
        assert_eq!(render_list(Mode::Table, &records, 0, &[]), "");
        let json: serde_json::Value =
            serde_json::from_str(&render_list(Mode::Json, &records, 0, &[])).unwrap();
        assert_eq!(
            json,
            serde_json::json!({key: [], "total": 0, "truncated": false, "warnings": []})
        );
    }
}

#[test]
fn a_cut_list_and_its_skipped_files_show_in_the_json_envelope() {
    // STD-01 R34.
    let warning = WarningPayload {
        path: String::from("/s/entries/preferences/preferences-9.md"),
        code: "store_corrupt",
        error: String::from("bad"),
    };
    let records = entries(vec![entry("preferences-1", "x")]);
    let json: serde_json::Value =
        serde_json::from_str(&render_list(Mode::Json, &records, 4, &[warning])).unwrap();
    assert_eq!(json["total"], 4);
    assert_eq!(json["truncated"], true);
    assert_eq!(json["entries"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["warnings"][0]["code"], "store_corrupt");
}

#[test]
fn json_carries_null_for_absent_values_rather_than_omitting_them() {
    // STD-01 R11.
    let record = Record::Entry(Box::new(entry("preferences-1", "x")));
    let value: serde_json::Value = serde_json::from_str(&render_show(Mode::Json, &record)).unwrap();
    for key in ["superseded_by", "review_after"] {
        assert!(
            value.get(key).is_some_and(serde_json::Value::is_null),
            "{key}"
        );
    }
    assert!(value["content_from"]["role"].is_null());
    assert!(value["cite"]["message"].is_null());
    assert_eq!(value["related"], serde_json::json!([]));
    assert_eq!(value["created"], "2026-01-02T03:04:05Z");
}

#[test]
fn a_single_record_list_is_still_a_table_and_counts_align_right() {
    // STD-01 R16: the shape does not depend on the record count.
    let tag = TagPayload {
        author: None,
        source: Some("config"),
        name: String::from("preferences"),
        aliases: vec![String::from("dec")],
        description: None,
        stale_after_days: None,
        configured: true,
        entries: 7,
        action: None,
        route: None,
    };
    let text = render_list(Mode::Table, &Records::Tags(vec![tag]), 1, &[]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("NAME"));
    let entries_col = lines[0].find("ENTRIES").unwrap() + "ENTRIES".len();
    assert_eq!(&lines[1][entries_col - 1..entries_col], "7", "{text}");
}

#[test]
fn every_list_prints_one_line_per_record_and_fits_the_terminal() {
    use unicode_width::UnicodeWidthStr;

    for fit in fits() {
        for width in [80, 90, 110, 140] {
            let (out, err) = at_width(width, &fit.records, &fit.shorts);
            let name = fit.name;
            assert_eq!(out.lines().count(), fit.lines, "{name} at {width}:\n{out}");
            for line in out.lines() {
                assert!(line.width() <= width, "{name} at {width}: {line:?}");
            }
            // Every column the notice names is gone from the header.
            let shown = headers(&out);
            for column in left_out(&err) {
                assert!(!shown.contains(&column), "{name} at {width}: {column}");
            }
        }
    }
}

#[test]
fn every_list_leaves_out_its_optional_columns_in_the_stated_order() {
    for fit in fits() {
        let name = fit.name;
        // The widest terminal at which each column is left out.
        let mut first_gone: Vec<(String, usize)> = Vec::new();
        for width in (1..=240).rev() {
            let (out, err) = at_width(width, &fit.records, &fit.shorts);
            assert!(
                !left_out(&err)
                    .iter()
                    .any(|code| headers(&out).contains(code)),
                "{name} at {width}"
            );
            for column in left_out(&err) {
                if !first_gone.iter().any(|(code, _)| *code == column) {
                    first_gone.push((column, width));
                }
            }
        }
        let gone_at = |column: &str| {
            first_gone
                .iter()
                .find(|(code, _)| code == column)
                .map(|&(_, width)| width)
        };
        // Each optional column goes, and no later than the one before it.
        let widths: Vec<usize> = fit
            .optional
            .iter()
            .map(|code| gone_at(code).unwrap_or_else(|| panic!("{name}: {code} never left out")))
            .collect();
        assert!(
            widths.windows(2).all(|width| width[0] >= width[1]),
            "{name}: {first_gone:?}"
        );
        // A fixed column goes only once every optional one is gone.
        let last_optional = widths.last().copied().unwrap_or(usize::MAX);
        for (column, width) in &first_gone {
            if !fit.optional.contains(&column.as_str()) {
                assert!(*width <= last_optional, "{name}: {column} at {width}");
            }
        }
        // The first column is never left out.
        let (wide, _) = at_width(240, &fit.records, &fit.shorts);
        let first = headers(&wide).remove(0);
        assert!(gone_at(&first).is_none(), "{name}: {first} left out");
    }
}

#[test]
fn entry_list_leaves_out_topics_then_project_then_author_at_every_width() {
    use unicode_width::UnicodeWidthStr;

    let fit = fits().remove(0);
    let mut seen: Vec<Vec<String>> = Vec::new();
    for width in 1..=200 {
        let (out, err) = at_width(width, &fit.records, &fit.shorts);
        assert_eq!(out.lines().count(), 3, "{width}: {out}");
        assert!(
            out.lines().all(|line| line.width() <= width),
            "{width}: {out}"
        );
        let gone: Vec<String> = left_out(&err)
            .into_iter()
            .filter(|code| fit.optional.contains(&code.as_str()))
            .collect();
        if !seen.contains(&gone) {
            seen.push(gone);
        }
    }
    let sets: Vec<Vec<&str>> = seen
        .iter()
        .map(|set| set.iter().map(String::as_str).collect())
        .collect();
    assert_eq!(
        sets,
        [
            vec!["PROJECT", "TOPICS", "AUTHOR"],
            vec!["PROJECT", "TOPICS"],
            vec!["TOPICS"],
            vec![],
        ],
        "narrowest first"
    );
}

#[test]
fn session_list_shares_the_width_between_topics_and_title() {
    let topics = [
        "task-pilot",
        "orbit-orchestrate",
        "agent-handoff",
        "crew-routing",
        "design-docs",
    ];
    let mut wide = session_payload(
        "36aab0b9-0000-4000-8000-000000000000",
        "Formation g-7 chief session: routing live, handing off the crew and the drain",
        &topics,
    );
    wide.project = String::from("constellation");
    let records = Records::Sessions {
        items: vec![wide],
        active_column: false,
    };
    let shorts = ShortIds::default();
    let (out, err) = at_width(140, &records, &shorts);
    assert!(err.is_empty(), "{err}");
    let header = out.lines().next().unwrap();
    let row = out.lines().nth(1).unwrap();
    let topics_at = header.find("TOPICS").unwrap();
    let updated_at = header.find("UPDATED").unwrap();
    let title_at = header.find("TITLE").unwrap();
    let topics_cell = columns_of(row, topics_at, updated_at);
    let title_cell = columns_of(row, title_at, usize::MAX);
    assert!(topics_cell.ends_with('…'), "{out}");
    assert!(title_cell.ends_with('…'), "{out}");
    // Both are cut to the shared cap: the column TOPICS takes is its cell.
    assert_eq!(
        topics_cell.chars().count(),
        title_cell.chars().count(),
        "{out}"
    );
    assert_eq!(
        updated_at - topics_at,
        topics_cell.chars().count() + 2,
        "{out}"
    );
    let (narrow, err) = at_width(80, &records, &shorts);
    assert!(
        !headers(&narrow).contains(&String::from("TOPICS")),
        "{narrow}"
    );
    assert!(left_out(&err).contains(&String::from("TOPICS")), "{err}");
}

#[test]
fn proposal_list_shares_reason_and_admitted_and_keeps_its_continuation_rows() {
    use unicode_width::UnicodeWidthStr;

    let records = Records::Proposals(vec![instructed_candidate("p-6")]);
    let shorts = ShortIds::default();
    let (out, _) = at_width(200, &records, &shorts);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 4, "{out}");
    assert!(
        lines[2].trim_start().starts_with("The user's words:"),
        "{out}"
    );
    assert!(
        lines[3].trim_start().starts_with("rejected by opus"),
        "{out}"
    );
    // REASON and ADMITTED are cut to one width.
    let header = lines[0];
    let reason_at = header.find("REASON").unwrap();
    let admitted_at = header.find("ADMITTED").unwrap();
    let closed_at = header.find("CLOSED REASON").unwrap();
    let reason = columns_of(lines[1], reason_at, admitted_at);
    let admitted = columns_of(lines[1], admitted_at, closed_at);
    assert!(reason.ends_with('…') && admitted.ends_with('…'), "{out}");
    assert_eq!(reason.width(), admitted.width(), "{out}");
    // NEWER is `-` in every row: it is left out with no notice.
    assert!(!header.contains("NEWER"), "{out}");
    // The continuation rows still print at 80 columns.
    let (narrow, _) = at_width(80, &records, &shorts);
    assert_eq!(narrow.lines().count(), 4, "{narrow}");
    // Piped, nothing is left out.
    let piped = render_list(Mode::Table, &records, 1, &[]);
    assert!(
        piped.starts_with("ID   KIND       STATE     OLDER          NEWER  OPENED"),
        "{piped}"
    );
    assert!(
        piped.lines().next().unwrap().ends_with("CLOSED REASON"),
        "{piped}"
    );
}

/// `memory rules` as a terminal `width` columns wide draws it: stdout and
/// stderr.
fn rules_at(width: usize) -> (String, String) {
    let record = Record::MemoryRules(Box::new(crate::output::MemoryRulesPayload::new()));
    let mut sink = sink_at(Mode::Table, Some(width));
    show(&mut sink, &ShortIds::default(), NOW, &record).unwrap();
    sink.finish().unwrap();
    let (out, err) = sink.into_parts();
    (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn memory_rules_fits_80_columns_cutting_value_and_meaning_and_leaving_out_meaning_then_origin() {
    use unicode_width::UnicodeWidthStr;

    for width in [80, 90, 110, 140] {
        let (out, _) = rules_at(width);
        assert_eq!(out.lines().count(), 8, "{width}:\n{out}");
        for line in out.lines() {
            assert!(line.width() <= width, "{width}: {line:?}");
        }
        let shown = headers(&out);
        assert!(shown.starts_with(&[String::from("RULE"), String::from("VALUE")]));
    }

    // origin are the columns the notice names.
    // At 80 columns every column stays, with `VALUE` and `MEANING` cut to one
    // width; the longest value is cut, not left out.
    let (out, err) = rules_at(80);
    assert_eq!(
        headers(&out),
        ["RULE", "VALUE", "ORIGIN", "MEANING"],
        "{out}"
    );
    assert!(out.contains("user_says"), "{out}");
    assert!(out.contains('…'), "{out}");
    assert!(left_out(&err).is_empty(), "{err}");
    // Narrower, `MEANING` goes first, then `ORIGIN`; `RULE` and `VALUE` stay.
    let (out, err) = rules_at(50);
    assert_eq!(headers(&out), ["RULE", "VALUE", "ORIGIN"], "{out}");
    assert_eq!(left_out(&err), ["MEANING"], "{err}");
    let (out, err) = rules_at(30);
    assert_eq!(headers(&out), ["RULE", "VALUE"], "{out}");
    assert_eq!(left_out(&err), ["ORIGIN", "MEANING"], "{err}");
    // Piped, nothing is left out or cut.
    let piped = render_show(
        Mode::Table,
        &Record::MemoryRules(Box::new(crate::output::MemoryRulesPayload::new())),
    );
    assert_eq!(headers(&piped), ["RULE", "VALUE", "ORIGIN", "MEANING"]);
    assert!(!piped.contains('…'), "{piped}");
}

/// A message hit as `search` reads it: the message's provider id, at turn 3
/// of session `s-1`.
fn message_hit(message: &str) -> HitPayload {
    HitPayload {
        kind: "message",
        cite: String::from("session:s-1#3"),
        id: String::from("s-1"),
        segment: Some(3),
        message: Some(message.to_owned()),
        other_matching_segments: 0,
        score: serde_json::Number::from_f64(1.5).unwrap(),
        term_coverage: serde_json::Number::from_f64(1.0).unwrap(),
        title: String::from("Deploy rollback notes for the release"),
        snippet: String::from("roll back the deploy before the release freeze"),
        project: String::from("scribe"),
        topics: Vec::new(),
        author: None,
        active: Some(true),
        updated: datetime!(2026-11-23 09:00:00 UTC),
        status: "open",
        evidence: None,
        as_of: None,
    }
}

/// What `search` prints for `hits` as a table at terminal `width` columns.
fn hits_at(width: usize, hits: &[HitPayload]) -> String {
    let holders = Holders::default();
    let page = Page {
        items: hits,
        total: hits.len(),
        warnings: &[],
        message_matches: None,
        program: "scribe",
        holders: &holders,
    };
    let mut sink = sink_at(Mode::Table, Some(width));
    search::list(&mut sink, &ShortIds::default(), NOW, &page).unwrap();
    written(sink)
}

#[test]
fn a_search_hit_whose_id_is_wider_than_the_line_prints_it_whole_and_once() {
    use unicode_width::UnicodeWidthStr;

    // A 40-column message id, as the provider writes them.
    const MESSAGE: &str = "msg_01a20619-edac-7031-8415-ab9bca9bc4f8";
    let hit = message_hit(MESSAGE);
    // At 36 and 40 columns the id is wider than the line. At 41 it fits the
    // width but not the two columns the heading's indent takes.
    for width in [36, 40, 41] {
        let out = hits_at(width, std::slice::from_ref(&hit));
        assert_eq!(out.matches(MESSAGE).count(), 1, "{width}:\n{out}");
        assert_eq!(out.lines().next(), Some(MESSAGE), "{width}:\n{out}");
        // The day, cite and title follow under the id, whole and in order.
        let words: Vec<&str> = out
            .lines()
            .skip(1)
            .flat_map(str::split_whitespace)
            .collect();
        assert!(
            words
                .join(" ")
                .starts_with("23 Nov 2026 session:s-1#3 Deploy rollback notes for the release"),
            "{width}:\n{out}"
        );
        for line in out.lines().skip(1) {
            assert!(line.width() <= width, "{width}: {line:?}");
        }
    }
    // An id that fits keeps the day on its line, as it does with no width.
    let out = hits_at(60, std::slice::from_ref(&hit));
    assert!(
        out.lines()
            .next()
            .unwrap()
            .starts_with(&format!("{MESSAGE}  23 Nov 2026")),
        "{out}"
    );
}

#[test]
fn a_workers_report_is_printed_as_text_for_a_reader() {
    // `summary run` prints this without `--json`. Its worker needs the
    // real provider and a sandbox, so the text is checked here.
    let mut report = scribe_core::app::work::Report {
        provider: "claude-code",
        status: "done",
        code: Some("daily_limit"),
        windows: 3,
        written: 2,
        failed: 1,
        calls: 4,
        calls_today: 9,
        waiting: 5,
        caught_up: Some(Default::default()),
        profile: Some("nothing_new"),
        ..Default::default()
    };
    let looked = report.caught_up.as_mut().unwrap();
    (looked.chats, looked.messages, looked.failed) = (6, 7, 1);
    let printed = |report: &scribe_core::app::work::Report| {
        render_show(Mode::Plain, &Record::Worked(Box::new(report.clone())))
    };

    assert_eq!(
        printed(&report),
        "provider:     claude-code\n\
         status:       done\n\
         windows:      2 written, 1 failed\n\
         calls:        4 (9 today)\n\
         waiting:      5\n\
         caught up:    7 typed messages saved, 1 of 7 chats not read\n\
         profile:      nothing new\n\
         stopped:      daily_limit\n"
    );

    // A worker that did not run says only that, and why.
    let report = scribe_core::app::work::Report {
        provider: "claude-code",
        status: "never_set",
        detail: Some(String::from("nobody has set the summaries")),
        ..Default::default()
    };
    assert_eq!(
        printed(&report),
        "provider:     claude-code\n\
         status:       never set · nobody has set the summaries\n"
    );
}
