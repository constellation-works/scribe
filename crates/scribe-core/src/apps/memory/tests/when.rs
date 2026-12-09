use time::macros::date;

use crate::apps::memory::rules::when;

#[test]
fn resolves_table() {
    let today = date!(2026 - 12 - 02);
    let cases = [
        ("2026-12-20", date!(2026 - 12 - 20), date!(2026 - 12 - 20)),
        ("12/20", date!(2026 - 12 - 20), date!(2026 - 12 - 20)),
        ("5/2/2026", date!(2026 - 05 - 02), date!(2026 - 05 - 02)),
        ("5/2", date!(2027 - 05 - 02), date!(2027 - 05 - 02)),
        (
            "20th December 2026",
            date!(2026 - 12 - 20),
            date!(2026 - 12 - 20),
        ),
        ("May 2", date!(2027 - 05 - 02), date!(2027 - 05 - 02)),
        ("May 2nd", date!(2027 - 05 - 02), date!(2027 - 05 - 02)),
        ("2 May", date!(2027 - 05 - 02), date!(2027 - 05 - 02)),
        ("2nd May", date!(2027 - 05 - 02), date!(2027 - 05 - 02)),
        (
            "May 2, please",
            date!(2027 - 05 - 02),
            date!(2027 - 05 - 02),
        ),
        ("May 2nd!", date!(2027 - 05 - 02), date!(2027 - 05 - 02)),
        ("2nd May.", date!(2027 - 05 - 02), date!(2027 - 05 - 02)),
        ("May 12th", date!(2027 - 05 - 12), date!(2027 - 05 - 12)),
        ("12th May", date!(2027 - 05 - 12), date!(2027 - 05 - 12)),
        (
            "December 20th",
            date!(2026 - 12 - 20),
            date!(2026 - 12 - 20),
        ),
        ("today", today, today),
        ("tonight", today, today),
        ("this morning", today, today),
        ("this afternoon", today, today),
        ("this evening", today, today),
        ("tomorrow", date!(2026 - 12 - 03), date!(2026 - 12 - 03)),
        (
            "the day after tomorrow",
            date!(2026 - 12 - 04),
            date!(2026 - 12 - 04),
        ),
        ("Friday", date!(2026 - 12 - 04), date!(2026 - 12 - 04)),
        ("next Friday", date!(2026 - 12 - 04), date!(2026 - 12 - 11)),
        (
            "next Wednesday",
            date!(2026 - 12 - 09),
            date!(2026 - 12 - 09),
        ),
        ("this week", today, date!(2026 - 12 - 06)),
        ("next week", date!(2026 - 12 - 07), date!(2026 - 12 - 13)),
        ("this weekend", date!(2026 - 12 - 05), date!(2026 - 12 - 06)),
        ("next weekend", date!(2026 - 12 - 12), date!(2026 - 12 - 13)),
        (
            "end of the month",
            date!(2026 - 12 - 29),
            date!(2026 - 12 - 31),
        ),
        ("end of month", date!(2026 - 12 - 29), date!(2026 - 12 - 31)),
        ("next month", date!(2027 - 01 - 01), date!(2027 - 01 - 31)),
        ("in 2 days", date!(2026 - 12 - 03), date!(2026 - 12 - 05)),
        ("in 2 weeks", date!(2026 - 12 - 13), date!(2026 - 12 - 19)),
    ];
    for (phrase, start, end) in cases {
        assert_eq!(when(phrase, today), Some((start, end)), "{phrase}");
    }
    assert_eq!(when("the deadline is due", today), None);
    for phrase in [
        "I may 2x my training",
        "I may 2× my training",
        "May 2×",
        "2× May",
        "May 2x",
        "2x May",
        "May 2th",
        "May 12st",
        "5/2nd",
        "5/2/2026th",
        "5/2/",
        "5/2/x",
        "5/2/26",
        "5/2/0",
        "5/2/026",
        "5/2/10000",
    ] {
        assert_eq!(when(phrase, today), None, "{phrase}");
    }
}

#[test]
fn relative_ranges_reject_day_counts_beyond_duration_seconds() {
    let today = date!(2026 - 12 - 02);
    let max_duration_days = i64::MAX / 86_400;
    let day_count = max_duration_days + 1;
    let week_count = max_duration_days / 7 + 1;

    for phrase in [
        format!("in {day_count} days"),
        format!("in {week_count} weeks"),
    ] {
        assert_eq!(when(&phrase, today), None, "{phrase}");
    }
}
