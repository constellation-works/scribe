//! `activity`: the `manual`, `age` and `removed` routes of a session's
//! `active` flag (2_design.md §5.7, S10).

use scribe_store::fixture::{T0, session};
use time::Duration;

use crate::activity::{ActiveOutcome, ActiveRoute, SetActive, set_active};
use crate::record::Author;

fn agent() -> Author {
    Author::agent("opus".parse().unwrap())
}

fn manual_off(reason: &str) -> SetActive {
    SetActive::Deactivate {
        by: agent(),
        route: ActiveRoute::Manual,
        reason: reason.to_owned(),
        cite: Some(String::from("preferences-3")),
    }
}

#[test]
fn a_manual_deactivation_records_the_change_and_a_repeat_changes_nothing() {
    let mut record = session("s-1", T0);
    let before = record.clone();
    let now = T0 + Duration::days(3);

    let outcome = set_active(&mut record, &manual_off("  the feature was removed  "), now);

    assert_eq!(outcome, ActiveOutcome::Changed { unpinned: false });
    assert!(!record.active);
    let change = record.active_change.clone().unwrap();
    assert_eq!(change.at, now);
    assert_eq!(change.by, agent());
    assert_eq!(change.route, ActiveRoute::Manual);
    assert_eq!(change.reason, "the feature was removed");
    assert_eq!(change.cite.as_deref(), Some("preferences-3"));
    assert_eq!(record.updated, before.updated, "updated never moves");
    assert_eq!(record.log, before.log, "the text never changes");

    let again = record.clone();
    let outcome = set_active(&mut record, &manual_off("again"), now + Duration::days(1));
    assert_eq!(outcome, ActiveOutcome::Unchanged);
    assert_eq!(record, again, "a repeat changes nothing");
}

#[test]
fn deactivating_a_pinned_session_by_hand_unpins_it() {
    let mut record = session("s-1", T0);
    record.keep_active = true;

    let outcome = set_active(&mut record, &manual_off("gone"), T0);

    assert_eq!(outcome, ActiveOutcome::Changed { unpinned: true });
    assert!(!record.active && !record.keep_active);
}

#[test]
fn an_automatic_route_never_touches_a_pinned_session() {
    let mut record = session("s-1", T0);
    record.keep_active = true;
    let before = record.clone();
    for route in [ActiveRoute::Age, ActiveRoute::Removed] {
        let request = SetActive::Deactivate {
            by: Author::consistency(),
            route,
            reason: String::from("old"),
            cite: None,
        };
        assert_eq!(set_active(&mut record, &request, T0), ActiveOutcome::Pinned);
        assert_eq!(record, before);
    }
}

#[test]
fn activate_shows_pins_and_unpins_and_a_repeat_changes_nothing() {
    let mut record = session("s-1", T0);
    record.active = false;
    let activate = |pin| SetActive::Activate {
        by: agent(),
        reason: None,
        pin,
    };

    assert_eq!(
        set_active(&mut record, &activate(Some(true)), T0),
        ActiveOutcome::Changed { unpinned: false }
    );
    assert!(record.active && record.keep_active);
    let change = record.active_change.clone().unwrap();
    assert_eq!(change.route, ActiveRoute::Manual);
    assert_eq!(change.reason, "activated and pinned by hand");
    assert_eq!(change.cite, None);

    assert_eq!(
        set_active(&mut record, &activate(None), T0),
        ActiveOutcome::Unchanged,
        "already active, pin untouched"
    );
    assert_eq!(
        set_active(&mut record, &activate(Some(true)), T0),
        ActiveOutcome::Unchanged
    );

    let reasoned = SetActive::Activate {
        by: agent(),
        reason: Some(String::from("may drift now")),
        pin: Some(false),
    };
    assert!(set_active(&mut record, &reasoned, T0).changed());
    assert!(record.active && !record.keep_active);
    assert_eq!(record.active_change.unwrap().reason, "may drift now");
}

#[test]
fn a_reason_is_cut_to_three_hundred_characters() {
    let mut record = session("s-1", T0);
    set_active(&mut record, &manual_off(&"x".repeat(400)), T0);
    assert_eq!(record.active_change.unwrap().reason.chars().count(), 300);
}
