//! Unit tests for `command/mod.rs`: list notices.

use crate::command::ListNotice;

fn notice(criteria: &[&str]) -> ListNotice<'static> {
    ListNotice {
        noun: "entries",
        criteria: criteria.iter().map(|code| (*code).to_owned()).collect(),
        empty: "no entries in the store",
    }
}

#[test]
fn an_empty_store_says_where_records_come_from() {
    assert_eq!(
        notice(&[]).line(0, 0).as_deref(),
        Some("no entries in the store")
    );
}

#[test]
fn an_empty_filtered_list_names_the_filters() {
    // STD-01 R16.
    assert_eq!(
        notice(&["--tag preferences", "--topic ci"])
            .line(0, 0)
            .as_deref(),
        Some("no entries match --tag preferences --topic ci")
    );
}

#[test]
fn a_cut_list_says_how_many_matched_and_a_whole_one_says_nothing() {
    // STD-01 R34.
    assert_eq!(
        notice(&[]).line(2, 5).as_deref(),
        Some("showing 2 of 5 matching entries; raise or drop --limit to see the rest")
    );
    assert_eq!(notice(&["--tag preferences"]).line(3, 3), None);
}
