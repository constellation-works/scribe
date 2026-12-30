use scribe_store::fixture::T0;
use std::num::NonZeroU32;
use time::Duration;

use crate::control::{self, Change, Since, Switch};
use crate::session::{Cadence, ControlState, SessionControl, SessionId};

fn id(text: &str) -> SessionId {
    text.parse().unwrap()
}

#[test]
fn on_marks_a_pass_due_and_on_twice_changes_nothing() {
    let mut state = ControlState::default();
    let session_id = id("s-1");
    let change = control::switch(&mut state, &session_id, &Switch::On, T0);
    assert_eq!(change, Change::SwitchedOn);
    assert!(change.changed());
    let on = SessionControl {
        provider: crate::Provider::ClaudeCode,
        on: true,
        since: Some(T0),
        due: true,
        final_pass: false,
        consecutive_failures: 0,
        retry_after: None,
        pending_links: Vec::new(),
        cataloged_by: None,
        catalog_project: None,
    };
    assert_eq!(state.get(&session_id), Some(&on));

    let before = state.clone();
    let again = control::switch(
        &mut state,
        &session_id,
        &Switch::On,
        T0 + Duration::hours(1),
    );
    assert_eq!(again, Change::AlreadyOn(on));
    assert!(!again.changed());
    assert_eq!(state, before, "on twice is a no-op: since is not moved");
}

#[test]
fn off_stops_passes_and_never_creates_a_switch() {
    let mut state = ControlState::default();
    let session_id = id("s-1");
    assert_eq!(
        control::switch(&mut state, &session_id, &Switch::Off, T0),
        Change::AlreadyOff
    );
    assert_eq!(
        control::switch(&mut state, &session_id, &Switch::Status, T0),
        Change::Status(None)
    );
    assert!(state.sessions.is_empty(), "a never-on session stays absent");

    control::switch(&mut state, &session_id, &Switch::On, T0);
    assert!(control::mark_final(&mut state, &session_id));
    assert_eq!(
        control::switch(&mut state, &session_id, &Switch::Off, T0),
        Change::SwitchedOff
    );
    let off = state.get(&session_id).unwrap();
    assert!(!off.on && !off.due && !off.final_pass);
    assert_eq!(off.since, Some(T0), "when it was switched on is kept");
    assert!(control::due(&state).is_empty());

    // On again later restarts the clock and marks a pass due.
    let later = T0 + Duration::days(1);
    control::switch(&mut state, &session_id, &Switch::On, later);
    assert_eq!(state.get(&session_id).unwrap().since, Some(later));
    assert_eq!(control::due(&state).len(), 1);
}

#[test]
fn catalog_starts_only_a_session_with_no_record_and_no_switch() {
    use crate::control::CatalogGate;
    use crate::record::Author;
    let mut state = ControlState::default();
    let session_id = id("s-1");
    assert_eq!(
        control::catalog_gate(&state, &session_id, false),
        CatalogGate::Start
    );
    assert_eq!(
        control::catalog_gate(&state, &session_id, true),
        CatalogGate::Refused,
        "a record with no switch is refused"
    );
    control::switch(&mut state, &session_id, &Switch::On, T0);
    assert_eq!(
        control::catalog_gate(&state, &session_id, false),
        CatalogGate::Refused,
        "a /scribe on switch is refused"
    );

    let by = Author::user();
    control::catalog_on(&mut state, &session_id, by, T0);
    let switch = state.get(&session_id).unwrap().clone();
    assert_eq!(switch.since, Some(T0));
    assert_eq!(switch.cataloged_by.as_ref().unwrap().at, T0);
    assert!(switch.on && switch.due);
    assert_eq!(
        control::catalog_gate(&state, &session_id, true),
        CatalogGate::Resume(switch.clone())
    );
    // A later resume does not move since or who cataloged it.
    let again = state.clone();
    assert_eq!(state, again);
    control::fail(&mut state, &session_id, T0);
    assert!(state.get(&session_id).unwrap().retry_after.is_some());
    assert!(matches!(
        control::catalog_gate(&state, &session_id, false),
        CatalogGate::Resume(_)
    ));
    control::switch(&mut state, &session_id, &Switch::Off, T0);
    assert_eq!(
        control::catalog_gate(&state, &session_id, true),
        CatalogGate::Refused,
        "an ended catalog is not resumed"
    );
}

fn cadence() -> Cadence {
    Cadence {
        every_minutes: NonZeroU32::new(20).unwrap(),
        every_turns: NonZeroU32::new(3).unwrap(),
    }
}

fn settled_on(state: &mut ControlState, id: &SessionId) {
    control::switch(state, id, &Switch::On, T0);
    assert!(control::settle(state, id, false));
}

#[test]
fn retry_schedule_grows_to_one_hour_saturates_and_success_or_off_resets_it() {
    let session_id = id("s-1");
    let mut state = ControlState::default();
    control::fail(&mut state, &session_id, T0);
    assert!(
        state.sessions.is_empty(),
        "a failure cannot switch a session on"
    );
    control::switch(&mut state, &session_id, &Switch::On, T0);
    for (count, minutes) in [5, 10, 20, 40, 60, 60, 60].into_iter().enumerate() {
        control::fail(&mut state, &session_id, T0);
        let control = state.get(&session_id).unwrap();
        assert_eq!(
            control.consecutive_failures,
            u32::try_from(count + 1).unwrap()
        );
        assert_eq!(control.retry_after, Some(T0 + Duration::minutes(minutes)));
        assert!(control.due && control.on, "backoff never gives up");
    }
    state
        .sessions
        .get_mut(&session_id)
        .unwrap()
        .consecutive_failures = u32::MAX;
    control::fail(&mut state, &session_id, T0);
    assert_eq!(
        state.get(&session_id).unwrap().consecutive_failures,
        u32::MAX
    );
    assert_eq!(
        state.get(&session_id).unwrap().retry_after,
        Some(T0 + Duration::hours(1))
    );
    control::settle(&mut state, &session_id, false);
    assert_eq!(state.get(&session_id).unwrap().consecutive_failures, 0);
    assert_eq!(state.get(&session_id).unwrap().retry_after, None);
    control::fail(&mut state, &session_id, T0);
    control::switch(&mut state, &session_id, &Switch::Off, T0);
    assert_eq!(state.get(&session_id).unwrap().consecutive_failures, 0);
    assert_eq!(state.get(&session_id).unwrap().retry_after, None);
    control::fail(&mut state, &session_id, T0);
    assert!(
        !state.get(&session_id).unwrap().due,
        "an off session stays off"
    );
}

#[test]
fn stop_marks_due_by_minutes_or_turns_only_when_on() {
    let session_id = id("s-1");
    let mut state = ControlState::default();
    // The last pass at T0; `minutes` later, with `turns` turns since.
    let since = |minutes: i64, turns: u32| {
        (
            Since {
                last_pass: T0,
                turns,
            },
            T0 + Duration::minutes(minutes),
        )
    };

    // Never switched on: nothing, and no switch is created.
    let (since0, now0) = since(60, 10);
    assert!(!control::mark_due(
        &mut state,
        &session_id,
        &cadence(),
        since0,
        now0
    ));
    assert!(state.sessions.is_empty());

    settled_on(&mut state, &session_id);
    assert!(control::needs_cadence(&state, &session_id));
    let (quiet, now) = since(19, 2);
    assert!(!control::mark_due(
        &mut state,
        &session_id,
        &cadence(),
        quiet,
        now
    ));
    let (by_turns, now) = since(1, 3);
    assert!(control::mark_due(
        &mut state,
        &session_id,
        &cadence(),
        by_turns,
        now
    ));
    assert!(!control::needs_cadence(&state, &session_id), "already due");
    assert!(
        !control::mark_due(&mut state, &session_id, &cadence(), by_turns, now),
        "already due: unchanged"
    );

    control::settle(&mut state, &session_id, false);
    let (by_minutes, now) = since(20, 0);
    assert!(control::mark_due(
        &mut state,
        &session_id,
        &cadence(),
        by_minutes,
        now
    ));

    control::switch(&mut state, &session_id, &Switch::Off, now);
    let (late, now) = since(600, 100);
    assert!(!control::mark_due(
        &mut state,
        &session_id,
        &cadence(),
        late,
        now
    ));
}

#[test]
fn session_end_marks_final_and_a_final_pass_settles_it() {
    let session_id = id("s-1");
    let mut state = ControlState::default();
    assert!(!control::mark_final(&mut state, &session_id), "never on");
    settled_on(&mut state, &session_id);
    assert!(control::mark_final(&mut state, &session_id));
    assert!(
        !control::mark_final(&mut state, &session_id),
        "already final"
    );
    let session_control = state.get(&session_id).unwrap();
    assert!(session_control.due && session_control.final_pass);

    // A non-final pass that was running when the session ended leaves the
    // final pass owed.
    assert!(!control::settle(&mut state, &session_id, false));
    assert!(state.get(&session_id).unwrap().due);
    assert!(control::settle(&mut state, &session_id, true));
    let control = state.get(&session_id).unwrap();
    assert!(!control.due && !control.final_pass && control.on);
}

#[test]
fn chosen_takes_sessions_that_are_on_whether_or_not_due_and_refuses_the_rest() {
    let mut state = ControlState::default();
    let (left, right, off, never) = (id("s-a"), id("s-b"), id("s-off"), id("s-never"));
    settled_on(&mut state, &right);
    control::switch(&mut state, &left, &Switch::On, T0);
    control::switch(&mut state, &off, &Switch::On, T0);
    control::switch(&mut state, &off, &Switch::Off, T0);
    assert!(!state.get(&right).unwrap().due, "b's due was cleared");

    let picked = control::chosen(&state, &[right.clone(), left.clone(), right.clone()]).unwrap();
    let ids: Vec<&SessionId> = picked.iter().map(|(id, _)| id).collect();
    assert_eq!(ids, [&left, &right], "id order, each once, due or not");

    assert_eq!(
        control::chosen(&state, &[left.clone(), off.clone()]),
        Err(off)
    );
    assert_eq!(control::chosen(&state, &[never.clone(), left]), Err(never));
}

#[test]
fn catalog_parses_with_exactly_one_session_id() {
    assert_eq!(
        control::parse("/scribe catalog 0a1b2c3d"),
        Some(Switch::Catalog(id("0a1b2c3d")))
    );
    assert_eq!(
        control::parse("/scribe:scribe CATALOG s-1\nlater lines"),
        Some(Switch::Catalog(id("s-1")))
    );
    for bad in [
        "/scribe catalog",
        "/scribe catalog a/b",
        "/scribe catalog s-1 s-2",
    ] {
        assert!(
            matches!(control::parse(bad), Some(Switch::Unknown(_))),
            "{bad}"
        );
    }
    // A catalog is applied by the catalog gate, not by `switch`.
    let mut state = ControlState::default();
    let change = control::switch(&mut state, &id("s-1"), &Switch::Catalog(id("s-2")), T0);
    assert_eq!(change, Change::Status(None));
    assert!(state.sessions.is_empty());
}

#[test]
fn a_link_for_a_session_without_a_record_waits_on_its_switch() {
    use crate::control::{Switch, link, switch};
    use crate::session::{ControlState, LinkError, LinkType, SessionId, SessionLink};
    use std::collections::BTreeMap;
    let mut state = ControlState::default();
    let parent: SessionId = "p".parse().unwrap();
    let child: SessionId = "c".parse().unwrap();
    switch(&mut state, &parent, &Switch::On, T0);
    let to_parent = SessionLink {
        kind: LinkType::SpawnedFrom,
        session: parent.clone(),
    };
    let records = BTreeMap::new();
    // Not cataloged and not switching on: refused, nothing changed.
    let before = state.clone();
    assert_eq!(
        link(&mut state, &records, &child, &to_parent, false, T0),
        Err(LinkError::NotCataloged)
    );
    assert_eq!(state, before);
    let done = link(&mut state, &records, &child, &to_parent, true, T0).unwrap();
    assert!(done.added && done.switched_on && !done.write_record);
    assert_eq!(
        state.get(&child).unwrap().pending_links,
        vec![to_parent.clone()]
    );
    // The parent cannot now continue its child: a cycle through a pending link.
    let back = SessionLink {
        kind: LinkType::Continues,
        session: child.clone(),
    };
    assert!(matches!(
        link(&mut state, &records, &parent, &back, false, T0),
        Err(LinkError::Cycle(_))
    ));
    // With a record, the caller writes the link onto it.
    let records: BTreeMap<SessionId, Vec<SessionLink>> =
        [(child.clone(), Vec::new())].into_iter().collect();
    let mut fresh = ControlState::default();
    switch(&mut fresh, &parent, &Switch::On, T0);
    let done = link(&mut fresh, &records, &child, &to_parent, false, T0).unwrap();
    assert!(done.added && !done.switched_on && done.write_record);
    assert!(fresh.get(&child).is_none());
}

/// A wait is not a failure, and takes nothing from one: the count of
/// failures stays, a later time that a failure set is not shortened, and an
/// ended chat's final pass stays owed. The public tests show the lengths; a
/// later time on the switch and a chat ended meanwhile cannot be staged
/// there, since an automatic selection takes no chat that still waits (R23).
#[test]
fn a_wait_counts_no_failure_and_shortens_no_later_retry() {
    let session_id = id("s-1");
    let mut state = ControlState::default();
    assert!(!control::wait(&mut state, &session_id, T0));
    assert!(state.sessions.is_empty(), "a wait switches nothing on");
    control::switch(&mut state, &session_id, &Switch::On, T0);
    let later = T0 + Duration::hours(1);

    assert!(control::wait(&mut state, &session_id, later));
    let waiting = state.get(&session_id).unwrap().clone();
    assert_eq!(
        (
            waiting.retry_after,
            waiting.consecutive_failures,
            waiting.due
        ),
        (Some(later), 0, true)
    );
    assert!(control::waits(&waiting, T0));
    assert!(!control::waits(&waiting, later), "the wait is over");
    // The same time again, or an earlier one, changes nothing.
    assert!(!control::wait(&mut state, &session_id, later));
    assert!(!control::wait(&mut state, &session_id, T0));
    assert_eq!(state.get(&session_id), Some(&waiting));

    // After a failure the count stays, and the switch does not read as a
    // wait.
    control::settle(&mut state, &session_id, false);
    control::fail(&mut state, &session_id, T0);
    control::fail(&mut state, &session_id, T0);
    let failed = state.get(&session_id).unwrap().clone();
    assert_eq!(failed.retry_after, Some(T0 + Duration::minutes(10)));
    assert!(!control::wait(
        &mut state,
        &session_id,
        T0 + Duration::minutes(5)
    ));
    assert_eq!(state.get(&session_id), Some(&failed));
    assert!(control::wait(&mut state, &session_id, later));
    let both = state.get(&session_id).unwrap();
    assert_eq!(
        (both.retry_after, both.consecutive_failures),
        (Some(later), 2)
    );
    assert!(!control::waits(both, T0));

    // A chat that ended keeps its final pass owed.
    assert!(control::mark_final(&mut state, &session_id));
    control::wait(&mut state, &session_id, later + Duration::hours(1));
    let ended = state.get(&session_id).unwrap();
    assert!(ended.due && ended.final_pass);

    // Off: no wait is written.
    control::switch(&mut state, &session_id, &Switch::Off, T0);
    assert!(!control::wait(
        &mut state,
        &session_id,
        later + Duration::hours(2)
    ));
}
