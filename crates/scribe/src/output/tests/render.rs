use cw_cli::Mode;
use scribe_core::ShortIds;
use time::macros::datetime;

use super::render_fixture::{
    NOW, entries, entry, group, instructed_candidate, render_list, render_show, sink_at, written,
};
use crate::output::common::record::AuthorPayload;
use crate::output::common::table::short_time;
use crate::output::session::{HandoffPayload, SessionHandoffsPayload};
use crate::output::{Record, Records, list};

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
fn the_group_plain_line_and_show_keep_every_field_and_dash_an_absent_summary() {
    let records = Records::Groups(vec![group("g-2", None)]);
    let plain = render_list(Mode::Plain, &records, 1, &[]);
    let fields: Vec<&str> = plain.trim_end().split('\t').collect();
    assert_eq!(fields.len(), 10, "{plain:?}");
    assert!(
        fields[8].contains("first-session -> second-session"),
        "{plain:?}"
    );
    assert_eq!(fields[4], "2026-11-22T09:00:00Z");
    assert_eq!(fields[9], "-");

    let mut shown_group = group("g-1", Some("Review complete."));
    shown_group.closed = Some(String::from("2026-11-22T10:00:00Z"));
    let shown = render_show(Mode::Table, &Record::Group(Box::new(shown_group)));
    for label in ["opener", "related", "seats", "summary"] {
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
