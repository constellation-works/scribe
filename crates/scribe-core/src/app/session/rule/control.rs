//! The `/scribe on|off|status|link|catalog` switch transitions
//! (docs/design/0-scribe/2_design.md §5.1, §5.2, §5.4, §5.8): they change a
//! [`ControlState`] in memory ([`switch`], [`mark_due`], [`mark_final`],
//! [`settle`]); the store persists the result under its lock and the hook
//! words the reply. The domain's `control` recognises the line
//! ([`scribe_tools::marker::control::parse`]).
//!
//! Every session starts off. Restoring a handoff can leave an off switch
//! holding a pending link. Only an on switch schedules a pass.

use scribe_tools::marker::control::Switch;
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

use super::activity::CatalogedBy;
use super::session::check_link;
use crate::Author;
use crate::session::Unread;
use crate::{Cadence, ControlState, LinkError, SessionControl, SessionId, SessionLink};

/// How long after the first pass that found an ended session unread a pass
/// that still finds it so ends its wait ([`unread_look`]). The promise is
/// two looks at least this far apart, the second at the moment it ends,
/// and not a number of looks: a machine that slept for eight days looks
/// twice. It is the seven days for which `scribe status` then says so, and
/// far above [`WAIT_MAX`], so a transcript that is only late is read first.
pub const UNREAD_END: time::Duration = time::Duration::days(7);

/// The longest a due session with nothing to read waits for its next
/// automatic look, and the wait of one whose switch has no time.
const WAIT_MAX: time::Duration = time::Duration::hours(24);

/// The shortest such wait.
const WAIT_MIN: time::Duration = time::Duration::minutes(5);

/// What [`switch`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The session was off (or never on) and is now on, with a pass due.
    SwitchedOn,
    /// The session was already on: nothing changed.
    AlreadyOn(SessionControl),
    /// The session was on and is now off; no further pass runs.
    SwitchedOff,
    /// The session was not on: nothing changed.
    AlreadyOff,
    /// A status request: nothing changed.
    Status(Option<SessionControl>),
    /// An argument that is not `on`, `off` or `status`: nothing changed.
    Unknown(String),
}

impl Change {
    /// Whether the state was changed and must be written.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn changed(&self) -> bool {
        match self {
            Self::SwitchedOn | Self::SwitchedOff => true,
            Self::AlreadyOn(_) | Self::AlreadyOff | Self::Status(_) | Self::Unknown(_) => false,
        }
    }
}

/// What adding a link ([`apply_link`]) did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    /// Whether the link is new; `false` when the session already had it.
    pub added: bool,
    /// Whether `/scribe on --from` switched the session on too.
    pub switched_on: bool,
    /// Whether the caller must add the link to the session's existing
    /// record. When the session has no record yet, a new link goes to its
    /// switch's `pending_links` in `state` instead, and this is `false`.
    pub write_record: bool,
}

/// When the `Stop` hook looks at a session: when its last pass ran (the
/// record's `updated`, else when it was switched on) and how many of
/// the user's turns arrived since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Since {
    /// When the last pass ran.
    pub last_pass: OffsetDateTime,
    /// User turns since then.
    pub turns: u32,
}

/// Whether `session catalog` may start or resume `session`.
///
/// A switch `catalog` wrote (`cataloged_by` set) that is still on and due
/// resumes, even when a partial record exists. Any other switch, or a
/// record with no such switch, is refused (`session_cataloged`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogGate {
    /// No record and no switch: write one and catalog.
    Start,
    /// A catalog switch is still due. Keep `since` and `cataloged_by`.
    Resume(SessionControl),
    /// A record or a non-catalog switch already exists.
    Refused,
}

/// How to set the child's switch when adding a session link.
#[derive(Clone, Copy)]
pub enum LinkSwitch {
    /// Set the switch as the link says.
    Manual {
        /// Whether the child is switched on.
        on: bool,
    },
    /// The verified handoff identifies a parent even if it was never on.
    Inherit,
}

/// What a pass does about the end of an ended session it found unread
/// ([`unread_look`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnreadLook {
    /// It waits. The store keeps this time as the first such look, or no
    /// time where the look does not count.
    Wait(Option<OffsetDateTime>),
    /// It stops waiting: the first such look, kept, is [`UNREAD_END`] or
    /// more ago.
    End(Unread),
}

/// Add `link` to `session` at `now`, switching it on first when `on`.
/// `records` holds every session record's links, by id (a session with a
/// record has a key, even with no links). The target must be known (a
/// record or a switch), not `session` itself, and not lead back to it
/// ([`check_link`]); a session that is neither recorded nor switched on is
/// refused unless `on`. Nothing in `state` changes when it is refused.
///
/// # Errors
///
/// The [`LinkError`] that refused it.
#[cfg(any(test, feature = "test-support"))]
pub fn link(
    state: &mut ControlState,
    records: &BTreeMap<SessionId, Vec<SessionLink>>,
    session: &SessionId,
    link: &SessionLink,
    on: bool,
    now: OffsetDateTime,
) -> Result<Linked, LinkError> {
    apply_link(
        state,
        records,
        session,
        link,
        LinkSwitch::Manual { on },
        now,
    )
}

/// Apply `link` from `session` to the switch state, as [`LinkSwitch`] says.
pub fn apply_link(
    state: &mut ControlState,
    records: &BTreeMap<SessionId, Vec<SessionLink>>,
    session: &SessionId,
    link: &SessionLink,
    mode: LinkSwitch,
    now: OffsetDateTime,
) -> Result<Linked, LinkError> {
    let has_record = records.contains_key(session);
    if matches!(mode, LinkSwitch::Manual { on: false })
        && !has_record
        && !state.sessions.contains_key(session)
    {
        return Err(LinkError::NotCataloged);
    }
    let mut known: BTreeSet<SessionId> = records.keys().cloned().collect();
    known.extend(state.sessions.keys().cloned());
    if matches!(mode, LinkSwitch::Inherit) {
        known.insert(link.session.clone());
    }
    let mut graph = records.clone();
    for (id, control) in &state.sessions {
        graph
            .entry(id.clone())
            .or_default()
            .extend(control.pending_links.iter().cloned());
    }
    let added = check_link(session, link, &known, &graph)?;
    let switched_on = match mode {
        LinkSwitch::Manual { on } => {
            on && switch(state, session, &Switch::On, now) == Change::SwitchedOn
        }
        // Preserve an explicit or later child switch.
        LinkSwitch::Inherit if !added || state.sessions.contains_key(session) => false,
        LinkSwitch::Inherit if state.get(&link.session).is_some_and(|session| session.on) => {
            switch(state, session, &Switch::On, now) == Change::SwitchedOn
        }
        LinkSwitch::Inherit => {
            switch(state, session, &Switch::Off, now);
            if !has_record {
                state.sessions.entry(session.clone()).or_default();
            }
            false
        }
    };
    let mut write_record = false;
    if added {
        if has_record {
            write_record = true;
        } else if let Some(control) = state.sessions.get_mut(session) {
            control.pending_links.push(link.clone());
        }
    }
    Ok(Linked {
        added,
        switched_on,
        write_record,
    })
}

/// Decide [`CatalogGate`] without changing `state`. `has_record` is true
/// when a session file for `session` exists, including one that did not parse.
#[must_use]
pub fn catalog_gate(state: &ControlState, session: &SessionId, has_record: bool) -> CatalogGate {
    if let Some(control) = state.get(session) {
        if control.cataloged_by.is_some() && control.on && control.due {
            return CatalogGate::Resume(control.clone());
        }
        return CatalogGate::Refused;
    }
    if has_record {
        CatalogGate::Refused
    } else {
        CatalogGate::Start
    }
}

/// Switch `session` on as a cataloged-by-name session. The caller has
/// already decided [`CatalogGate::Start`]. `since` and `cataloged_by.at`
/// are both `now`.
pub fn catalog_on(state: &mut ControlState, session: &SessionId, by: Author, now: OffsetDateTime) {
    state.sessions.insert(
        session.clone(),
        SessionControl {
            provider: crate::Provider::ClaudeCode,
            on: true,
            since: Some(now),
            due: true,
            final_pass: false,
            consecutive_failures: 0,
            retry_after: None,
            pending_links: Vec::new(),
            cataloged_by: Some(CatalogedBy { at: now, by }),
            catalog_project: None,
        },
    );
}

/// Switch and stamp provider in the same control-state transaction.
pub fn switch_for_provider(
    state: &mut ControlState,
    session: &SessionId,
    request: &Switch,
    now: OffsetDateTime,
    provider: crate::Provider,
) -> Change {
    let change = switch(state, session, request, now);
    if let Some(control) = state.sessions.get_mut(session) {
        control.provider = provider;
    }
    change
}

/// Apply `request` to `session`'s switch at `now`.
///
/// `on` records `since` and marks a pass due, so the first record is written
/// at the next pass; `on` again is a no-op. `off` clears `due` and `final`
/// too, so no pass runs for it any more; the record stays. `off`, `status`
/// and an unknown argument never create a switch for a session that has
/// none.
pub fn switch(
    state: &mut ControlState,
    session: &SessionId,
    request: &Switch,
    now: OffsetDateTime,
) -> Change {
    let current = state.sessions.get(session).cloned();
    match request {
        Switch::On => match current {
            Some(control) if control.on => Change::AlreadyOn(control),
            Some(_) | None => {
                let (pending_links, cataloged_by, catalog_project) = current
                    .map(|control| {
                        (
                            control.pending_links,
                            control.cataloged_by,
                            control.catalog_project,
                        )
                    })
                    .unwrap_or_default();
                state.sessions.insert(
                    session.clone(),
                    SessionControl {
                        on: true,
                        since: Some(now),
                        due: true,
                        pending_links,
                        cataloged_by,
                        catalog_project,
                        ..SessionControl::default()
                    },
                );
                Change::SwitchedOn
            }
        },
        Switch::Off => match state.sessions.get_mut(session) {
            Some(control) if control.on => {
                control.on = false;
                control.due = false;
                control.final_pass = false;
                control.consecutive_failures = 0;
                control.retry_after = None;
                Change::SwitchedOff
            }
            Some(_) | None => Change::AlreadyOff,
        },
        Switch::Status => Change::Status(current),
        // A link is applied by the store's link call, and a catalog by
        // `catalog_gate` and `catalog_on`, not here.
        Switch::Link { .. }
        | Switch::Catalog(_)
        | Switch::Continue(_)
        | Switch::Group(_)
        | Switch::GroupAdd { .. }
        | Switch::GroupMove { .. }
        | Switch::GroupRemove(_)
        | Switch::SessionUpdate { .. } => Change::Status(current),
        Switch::Unknown(arg) => Change::Unknown(arg.clone()),
    }
}

/// Mark `session` due when it is on and the cadence says so (see
/// [`Cadence::pass_due`]). Returns whether the state changed: a session that
/// is off, unknown or already due is left as it is.
pub fn mark_due(
    state: &mut ControlState,
    session: &SessionId,
    cadence: &Cadence,
    since: Since,
    now: OffsetDateTime,
) -> bool {
    let Some(control) = state.sessions.get_mut(session) else {
        return false;
    };
    if !control.on || control.due {
        return false;
    }
    if cadence.pass_due(control, since.last_pass, now, since.turns) {
        control.due = true;
        return true;
    }
    false
}

/// Whether the `Stop` hook needs [`Since`] for `session` at all: only a
/// session that is on and not yet due. Lets the hook skip reading the
/// record and the transcript for every other session.
#[must_use]
pub fn needs_cadence(state: &ControlState, session: &SessionId) -> bool {
    state
        .get(session)
        .is_some_and(|control| control.on && !control.due)
}

/// The session ended: mark its last pass due and final. Only a session that
/// is on; returns whether the state changed.
pub fn mark_final(state: &mut ControlState, session: &SessionId) -> bool {
    let Some(control) = state.sessions.get_mut(session) else {
        return false;
    };
    if !control.on || (control.due && control.final_pass) {
        return false;
    }
    control.due = true;
    control.final_pass = true;
    true
}

/// A pass for `session` is settled: it ran (`ran_final` says whether it was
/// the final one). `due` is cleared, unless
/// the session ended while a non-final pass was running, in which case the
/// final pass is still owed. Returns whether the state changed.
pub fn settle(state: &mut ControlState, session: &SessionId, ran_final: bool) -> bool {
    let Some(control) = state.sessions.get_mut(session) else {
        return false;
    };
    let before = control.clone();
    control.consecutive_failures = 0;
    control.retry_after = None;
    if ran_final || !control.final_pass {
        control.due = false;
        control.final_pass = false;
    }
    *control != before
}

/// A failed pass stays due, with automatic retries after 5, 10, 20, 40,
/// then at most 60 minutes. Partial progress does not reset this counter.
pub fn fail(state: &mut ControlState, session: &SessionId, now: OffsetDateTime) {
    if let Some(control) = state.sessions.get_mut(session).filter(|control| control.on) {
        control.due = true;
        back_off(control, now);
    }
}

/// A due session with no transcript, or none with a message yet: it stays
/// due, and the next automatic look waits until `until` ([`wait_until`]), so
/// it does not keep its place in front of the sessions that can be read. No
/// failure is counted, a failure's count stays, and a later time that a
/// failure set is never shortened. Returns whether the state changed.
pub fn wait(state: &mut ControlState, session: &SessionId, until: OffsetDateTime) -> bool {
    let Some(control) = state.sessions.get_mut(session).filter(|control| control.on) else {
        return false;
    };
    if control.retry_after.is_some_and(|at| at >= until) {
        return false;
    }
    control.retry_after = Some(until);
    true
}

/// When a due session with nothing to read is next looked at by an automatic
/// selection: after as long again as it has been switched on, but at least 5
/// minutes and at most 24 hours, and 24 hours where the switch has no time.
/// `/scribe on` marks a chat due at once, so a pass can meet it before its
/// first message, and looks again soon; a chat whose transcript is gone is
/// looked at once a day.
#[must_use]
pub fn wait_until(control: &SessionControl, now: OffsetDateTime) -> OffsetDateTime {
    let wait = control
        .since
        .map_or(WAIT_MAX, |since| (now - since).clamp(WAIT_MIN, WAIT_MAX));
    now.saturating_add(wait)
}

/// What a pass at `now` does about the end of the ended session of
/// `control`, which it found unread. `kept` is what the store holds of
/// earlier looks. `counts` says whether the look may count: the provider's
/// transcripts as a whole were found, and nothing named for this session
/// is there that cannot be read. A look that does not count clears the
/// time, so [`UNREAD_END`] starts again with the next one that does. An
/// earlier look counts only from after the switch was last turned on, and
/// not once it has ended a wait: a session that a hook made due again
/// starts anew.
#[must_use]
pub fn unread_look(
    control: &SessionControl,
    kept: Option<Unread>,
    counts: bool,
    now: OffsetDateTime,
) -> UnreadLook {
    if !counts {
        return UnreadLook::Wait(None);
    }
    let first = kept
        .filter(|kept| kept.ended.is_none())
        .map(|kept| kept.since)
        .filter(|first| control.since.is_none_or(|on| *first >= on));
    match first {
        Some(since) if now - since >= UNREAD_END => UnreadLook::End(Unread {
            since,
            ended: Some(now),
        }),
        Some(since) => UnreadLook::Wait(Some(since)),
        None => UnreadLook::Wait(Some(now)),
    }
}

/// When the session of `control` stopped waiting for its transcript, where
/// that end still stands: like a look, an end counts only from after the
/// switch was last turned on.
#[must_use]
pub fn unread_end(control: &SessionControl, kept: &Unread) -> Option<OffsetDateTime> {
    kept.ended
        .filter(|ended| control.since.is_none_or(|on| *ended >= on))
}

/// Whether the session waits for something to read, and not after a failure.
#[must_use]
pub fn waits(control: &SessionControl, now: OffsetDateTime) -> bool {
    control.on
        && control.consecutive_failures == 0
        && control.retry_after.is_some_and(|at| now < at)
}

/// Delay another automatic attempt without changing how the session is due.
pub(crate) fn back_off(control: &mut SessionControl, now: OffsetDateTime) {
    control.consecutive_failures = control.consecutive_failures.saturating_add(1);
    let shift = control.consecutive_failures.saturating_sub(1).min(4);
    let minutes = (5i64 << shift).min(60);
    control.retry_after = Some(now.saturating_add(time::Duration::minutes(minutes)));
}

/// The sessions a pass should run for, oldest id first: on and due. A
/// session that is off is never passed, whatever its flags say.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn due(state: &ControlState) -> Vec<(SessionId, SessionControl)> {
    state
        .sessions
        .iter()
        .filter(|(_, control)| control.on && control.due)
        .map(|(id, control)| (id.clone(), control.clone()))
        .collect()
}

/// The sessions `ids` names, for a pass the user asks for by id, oldest id
/// first and each once, whether or not `due` is set: a pass whose `due` was
/// cleared can be run again. A session that is off or has no switch is
/// never passed, so the first such id is the `Err`.
///
/// # Errors
///
/// The first id (in id order) whose session is not on.
pub fn chosen(
    state: &ControlState,
    ids: &[SessionId],
) -> Result<Vec<(SessionId, SessionControl)>, SessionId> {
    let ids: std::collections::BTreeSet<&SessionId> = ids.iter().collect();
    ids.into_iter()
        .map(|id| match state.sessions.get(id) {
            Some(control) if control.on => Ok((id.clone(), control.clone())),
            Some(_) | None => Err(id.clone()),
        })
        .collect()
}
