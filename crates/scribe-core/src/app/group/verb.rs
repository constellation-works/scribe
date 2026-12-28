//! Group verbs: opening a group, joining, adding and moving members,
//! leaving, a cleared session's seat, the deferred ancestry check, turn
//! capture, and the close (2_design.md §17). Every decision and
//! its write share one store write: the verbs read and write the rows through
//! [`Groups::rows`](scribe_store::repository::Groups::rows).

mod capture;
pub(super) mod close;

use time::OffsetDateTime;

#[cfg(any(test, feature = "test-support"))]
use super::rule::GroupCloser;
use super::rule::{
    Added, GroupAdded, GroupAddition, GroupConsent, JoinGroup, OpenedGroup, SeatStart,
    automatic_seat,
};
use super::rule::{check_additions, check_join, check_new_group, check_project_slug};
use crate::app::entry::ClaudeGroupTurns;
use crate::runtime::resolve::refuse_forgotten;
use crate::store::NewMessage;
use crate::store::refusal;
use crate::store::repository::{GroupRows, RowError};
use crate::store::{NewGroup, SeatHold};
use crate::{
    ClaudeCapturePosition, ClaudeGroupCapture, Project, Redactor, Result, SessionId, Store,
    WriteRefusal,
};

pub use capture::LostTurn;
pub use close::CloseEvidence;

#[cfg(any(test, feature = "test-support"))]
pub use close::CloseGroupOutcome;

/// The group membership verbs, implemented for [`Store`].
pub trait GroupVerbs {
    /// Open a group on verified consent. The opener joins a seat separately.
    /// `earlier_turns` are the opener's typed turns from the start of its own
    /// transcript. They are stored with the group in the same transaction, so
    /// the line that started the work is kept even though it was typed before
    /// the group existed. An opener that is already a member of a group, or has
    /// been forgotten, stores none: its own join decided what it keeps.
    fn open_group(
        &self,
        draft: NewGroup,
        consent: &GroupConsent,
        earlier_turns: &[NewMessage],
        now: OffsetDateTime,
        redactor: &Redactor,
    ) -> Result<OpenedGroup>;

    /// Create or join an open project group on a user-typed hook command.
    fn join_project_group(
        &self,
        slug: &str,
        project: &Project,
        session: &SessionId,
        now: OffsetDateTime,
        redactor: &Redactor,
    ) -> Result<String>;

    /// Add named past sessions to an open project group on a user-typed hook
    /// command, opening the group when absent. A session already in another
    /// group refuses the whole line, naming each such session and its group, so
    /// nothing changes. A session whose transcript was read has its typed turns
    /// stored, whatever their age, and its capture cursor set to the last of
    /// them; one without a transcript gets membership only. Backfilled turns
    /// must all be user turns belonging to their named session; otherwise the
    /// whole call is refused before it writes anything.
    fn add_project_group_sessions(
        &self,
        slug: &str,
        project: &Project,
        opener: &SessionId,
        additions: &[GroupAddition],
        now: OffsetDateTime,
        redactor: &Redactor,
    ) -> Result<GroupAdded>;

    /// Append a member, or return false on retry. An ended transcript is named
    /// explicitly so a stale liveness check cannot authorize a different replacement.
    /// An unnamed seat is chosen inside this write, so joins that run at once
    /// each get their own.
    fn join_group(&self, join: JoinGroup<'_>, redactor: &Redactor) -> Result<bool>;

    /// Remove only the caller from its chain and remove a seat left empty.
    fn leave_group(&self, session: &SessionId) -> Result<String>;

    /// Move a member atomically, retaining its stored turns and capture cursor.
    fn move_project_group(
        &self,
        session: &SessionId,
        slug: &str,
        project: &Project,
        now: OffsetDateTime,
        redactor: &Redactor,
    ) -> Result<String>;

    /// Record that a start could not inspect its transcript yet.
    fn defer_ancestry(&self, session: &SessionId) -> Result<bool>;

    /// Whether a deferred ancestry check is pending for `session`.
    fn has_deferred_ancestry(&self, session: &SessionId) -> Result<bool>;

    /// Consume a deferred check once, without writing on ordinary prompts.
    fn take_deferred_ancestry(&self, session: &SessionId) -> Result<bool>;

    /// Inherit the predecessor's open seat for a newly cleared session.
    /// An ordinary start takes no write lock; any candidate write rechecks
    /// seat ownership inside the transaction.
    fn inherit_seat(&self, child: &SessionId, predecessor: Option<&SessionId>)
    -> Result<SeatStart>;

    /// Whether an open group authorizes capture for this session. A missing,
    /// closed or forgotten membership takes no write lock in the hook.
    fn captures_group_turns(&self, session: &SessionId) -> Result<bool>;

    /// Store previously unprocessed turns from a verified transcript, in its
    /// order. The membership and cursor are rechecked inside the write.
    /// Returns how many new message rows were persisted.
    /// A cursor on one of `lost` resumes at that turn's place.
    fn capture_group_turns(
        &self,
        session: &SessionId,
        messages: &[NewMessage],
        lost: &[LostTurn],
        redactor: &Redactor,
    ) -> Result<usize>;

    /// Read the capture snapshot without locking or migrating the database.
    fn claude_group_capture(&self, session: &SessionId) -> Result<Option<ClaudeGroupCapture>>;

    /// Commit the verified batch, first-seen ids and byte position together.
    /// A stale snapshot returns `None` so the hook can retry from fresh progress.
    fn capture_claude_group_turns(
        &self,
        before: &ClaudeGroupCapture,
        resumed: bool,
        position: &ClaudeCapturePosition,
        batch: ClaudeGroupTurns,
        redactor: &Redactor,
    ) -> Result<Option<usize>>;

    /// Close a group and report a committed success audit even if cleanup
    /// failed. An outer error means this attempt did not commit a close.
    /// A retry after a successful close returns `AlreadyClosed` without
    /// calling the model again.
    ///
    /// Apply a fixed summary and optional digest with its success audit.
    #[cfg(any(test, feature = "test-support"))]
    fn close_group_with_outcome(
        &self,
        id: &str,
        closer: GroupCloser<'_>,
        now: OffsetDateTime,
        redactor: &Redactor,
        answer: Option<&str>,
        expected_and_audit: (Option<&str>, impl FnOnce(&str) -> Result<()>),
    ) -> Result<CloseGroupOutcome>;

    /// Prepare the digest for a close.
    #[cfg(any(test, feature = "test-support"))]
    fn close_evidence_digest(&self, id: &str, closer: GroupCloser<'_>) -> Result<Option<String>>;
}

impl GroupVerbs for Store {
    fn open_group(
        &self,
        mut draft: NewGroup,
        consent: &GroupConsent,
        earlier_turns: &[NewMessage],
        now: OffsetDateTime,
        redactor: &Redactor,
    ) -> Result<OpenedGroup> {
        check_new_group(&draft, consent, earlier_turns)?;
        redactor.group(&mut draft);
        self.write(|tx| {
            tx.groups().rows("open group in", |rows| {
                let still_open = rows.open_in_project(&draft.project)?;
                let count = rows.insert_group(&draft, consent.session(), now)?;
                let opener = consent.session();
                if !earlier_turns.is_empty()
                    && !rows.has_membership(opener)?
                    && !rows.session_forgotten(opener)?
                {
                    rows.store_turns(opener, earlier_turns, redactor)?;
                }
                Ok(OpenedGroup {
                    id: format!("g-{count}"),
                    still_open,
                })
            })
        })
    }

    fn join_project_group(
        &self,
        slug: &str,
        project: &Project,
        session: &SessionId,
        now: OffsetDateTime,
        redactor: &Redactor,
    ) -> Result<String> {
        check_project_slug(slug, redactor)?;
        self.write(|tx| {
            refuse_forgotten(self, session)?;
            tx.groups().rows("join project group in", |rows| {
                let held = rows.project_membership(session)?;
                if let Some((_, name)) = held {
                    return Err(refusal(
                        WriteRefusal::GroupMembership,
                        format!(
                            "session already belongs to group {}; leave it before joining",
                            redactor.mask(&name)
                        ),
                    ));
                }
                let existing = rows.open_project(slug)?;
                let other_count = match existing {
                    Some(count) => count,
                    None => rows.insert_project(slug, project, now, session)?,
                };
                seat_member(rows, other_count, session, now)?;
                Ok(format!("g-{other_count}"))
            })
        })
    }

    fn add_project_group_sessions(
        &self,
        slug: &str,
        project: &Project,
        opener: &SessionId,
        additions: &[GroupAddition],
        now: OffsetDateTime,
        redactor: &Redactor,
    ) -> Result<GroupAdded> {
        check_project_slug(slug, redactor)?;
        check_additions(additions)?;
        self.write(|tx| {
            for addition in additions {
                refuse_forgotten(self, &addition.session)?;
            }
            tx.groups().rows("add to project group in", |rows| {
                let existing = rows.open_project(slug)?;
                let mut elsewhere = Vec::new();
                let mut already = Vec::new();
                for addition in additions {
                    let held = rows.project_membership(&addition.session)?;
                    match held {
                        Some((group, _)) if Some(group) == existing => {
                            already.push(addition.session.as_str());
                        }
                        Some((_, name)) => elsewhere.push(format!(
                            "session {} already belongs to group {}",
                            addition.session,
                            redactor.mask(&name)
                        )),
                        None => {}
                    }
                }
                if !elsewhere.is_empty() {
                    return Err(refusal(
                        WriteRefusal::GroupMembership,
                        format!("{}; nothing changed", elsewhere.join("; ")),
                    ));
                }
                let (other_count, created) = match existing {
                    Some(count) => (count, false),
                    None => (rows.insert_project(slug, project, now, opener)?, true),
                };
                let mut sessions = Vec::new();
                for addition in additions {
                    if already.contains(&addition.session.as_str()) {
                        sessions.push((addition.session.clone(), Added::AlreadyMember));
                        continue;
                    }
                    seat_member(rows, other_count, &addition.session, now)?;
                    let stored = match &addition.turns {
                        None => None,
                        Some(turns) => {
                            let inserted = rows.store_turns(&addition.session, turns, redactor)?;
                            if let Some(last) = turns.last() {
                                rows.set_cursor(&addition.session, &last.message)?;
                            }
                            Some(inserted)
                        }
                    };
                    sessions.push((addition.session.clone(), Added::Joined { stored }));
                }
                Ok(GroupAdded {
                    id: format!("g-{other_count}"),
                    created,
                    sessions,
                })
            })
        })
    }

    fn join_group(&self, join: JoinGroup<'_>, redactor: &Redactor) -> Result<bool> {
        check_join(&join)?;
        self.write(|tx| {
            refuse_forgotten(self, join.session)?;
            let count = tx.groups().number(join.group)?;
            tx.groups().rows("join group in", |rows| {
                let closed = rows.is_closed(count)?;
                let held = rows.membership(join.session)?;
                if let Some((group, name)) = &held
                    && (*group != count || join.seat.is_some_and(|seat| seat.as_str() != name))
                {
                    return Err(refusal(
                        WriteRefusal::GroupMembership,
                        format!(
                            "the calling session already belongs to group g-{group}; \
                             leave it before joining"
                        ),
                    ));
                }
                if closed && held.is_none() {
                    return Err(refusal(
                        WriteRefusal::GroupMembership,
                        "the group is already closed",
                    ));
                }

                // An unnamed seat is chosen here, under the write lock: a name
                // that was free before it may be taken by now.
                let chosen = match (join.seat, &held) {
                    (Some(seat), _) => seat.as_str().to_owned(),
                    (None, Some((_, name))) => name.clone(),
                    (None, None) => {
                        automatic_seat(join.session, |name| rows.seat_exists(count, name))?
                            .as_str()
                            .to_owned()
                    }
                };
                let seat = chosen.as_str();

                let role = join.role.map(|role| redactor.mask(role.as_str()));
                let current = rows.seat_holder(count, seat)?;
                if let Some((stored_role, latest)) = current {
                    let is_current_holder = latest == join.session.as_str();
                    if held.is_some() && !is_current_holder {
                        if join.replace {
                            return Err(refusal(
                                WriteRefusal::GroupMembership,
                                "this session was replaced on this seat; run `scribe group leave` before rejoining",
                            ));
                        }
                        return Err(refusal(
                            WriteRefusal::SeatOccupied,
                            format!(
                                "this session was replaced on seat {seat} by session {latest}; run `scribe group leave` before rejoining"
                            ),
                        ));
                    }
                    if role.as_ref().is_some_and(|role| role != &stored_role) {
                        return Err(refusal(
                            WriteRefusal::GroupMembership,
                            "the seat already has a different role; omit --role to keep it",
                        ));
                    }
                    if is_current_holder {
                        return Ok(false);
                    }
                    if !join.replace
                        && join.ended.map(SessionId::as_str) != Some(latest.as_str())
                        && join.predecessor.map(SessionId::as_str) != Some(latest.as_str())
                    {
                        return Err(refusal(
                            WriteRefusal::SeatOccupied,
                            format!(
                                "seat {seat} is held by session {latest}; \
                                 pass --replace to take it over"
                            ),
                        ));
                    }
                } else {
                    let role = role.unwrap_or_else(|| {
                        redactor.mask(if join.seat.is_none() {
                            "member"
                        } else {
                            seat
                        })
                    });
                    rows.insert_seat(count, seat, &role)?;
                }
                rows.insert_member(
                    count,
                    seat,
                    join.session,
                    join.author.as_str(),
                    join.snapshot_at,
                )?;
                // The capture starts at the session's own first line, not at the
                // join time, so the cursor takes over from its last stored turn.
                // With no stored turn the join time is the snapshot's, taken before
                // the transcript was read, so a turn typed since stays in capture.
                if let Some(last) = join.earlier_turns.last() {
                    rows.store_turns(join.session, join.earlier_turns, redactor)?;
                    rows.set_cursor(join.session, &last.message)?;
                }
                Ok(true)
            })
        })
    }

    fn leave_group(&self, session: &SessionId) -> Result<String> {
        leave(self, session, false)
    }

    fn move_project_group(
        &self,
        session: &SessionId,
        slug: &str,
        project: &Project,
        now: OffsetDateTime,
        redactor: &Redactor,
    ) -> Result<String> {
        check_project_slug(slug, redactor)?;
        self.write(|tx| {
            tx.groups().rows("move group member in", |rows| {
                let window = rows.member_window(session)?.ok_or_else(|| {
                    refusal(
                        WriteRefusal::GroupMembership,
                        "session has no group membership",
                    )
                })?;
                let old = window.group;
                let target = rows.open_project(slug)?;
                if target == Some(old) {
                    return Ok(format!("g-{old}"));
                }
                leave(self, session, true)?;
                let id = self.join_project_group(slug, project, session, now, redactor)?;
                if window.holds_seat {
                    rows.set_window(session, &window.joined, window.cursor.as_deref())?;
                } else {
                    rows.restart_window(session, now)?;
                }
                if let Some(count) = target {
                    rows.clear_summary(count)?;
                }
                Ok(id)
            })
        })
    }

    fn defer_ancestry(&self, session: &SessionId) -> Result<bool> {
        self.write(|tx| {
            tx.groups().rows(
                "defer ancestry in",
                |rows| Ok(rows.defer_ancestry(session)?),
            )
        })
    }

    fn has_deferred_ancestry(&self, session: &SessionId) -> Result<bool> {
        self.read().groups().deferred_ancestry(session)
    }

    fn take_deferred_ancestry(&self, session: &SessionId) -> Result<bool> {
        if !self.has_deferred_ancestry(session)? {
            return Ok(false);
        }
        self.write(|tx| {
            tx.groups().rows("consume deferred ancestry in", |rows| {
                Ok(rows.take_deferred_ancestry(session)?)
            })
        })
    }

    fn inherit_seat(
        &self,
        child: &SessionId,
        predecessor: Option<&SessionId>,
    ) -> Result<SeatStart> {
        #[derive(Default)]
        enum Snapshot {
            #[default]
            NoOpenGroups,
            AlreadySeated(SeatHold),
            Replaced,
            Inherit,
            Unjoined,
        }

        let predecessor = predecessor.filter(|parent| *parent != child);
        let snap = self.read().groups().read_rows(|rows| {
            if let Some(hold) = rows.held_seat(child)? {
                return Ok(Snapshot::AlreadySeated(hold));
            }
            if !rows.has_open_groups()? {
                return Ok(Snapshot::NoOpenGroups);
            }
            if rows.has_membership(child)? {
                return Ok(Snapshot::Replaced);
            }
            let Some(parent) = predecessor else {
                return Ok(Snapshot::Unjoined);
            };
            if rows.newest_open_seat(parent)?.is_none() {
                return Ok(Snapshot::Unjoined);
            }
            Ok(Snapshot::Inherit)
        })?;
        let Snapshot::Inherit = snap else {
            return Ok(match snap {
                Snapshot::NoOpenGroups => SeatStart::NoOpenGroups,
                Snapshot::AlreadySeated(hold) => SeatStart::AlreadySeated(hold),
                Snapshot::Replaced => SeatStart::Replaced,
                Snapshot::Unjoined => SeatStart::Unjoined,
                Snapshot::Inherit => unreachable!(),
            });
        };
        let Some(parent) = predecessor else {
            return Ok(SeatStart::Unjoined);
        };
        self.write(|tx| {
            refuse_forgotten(self, child)?;
            tx.groups().rows("inherit group seat in", |rows| {
                if let Some(hold) = rows.held_seat(child)? {
                    return Ok(SeatStart::AlreadySeated(hold));
                }
                if !rows.has_open_groups()? {
                    return Ok(SeatStart::NoOpenGroups);
                }
                if rows.has_membership(child)? {
                    return Ok(SeatStart::Replaced);
                }
                let Some((group, seat, role, author)) = rows.newest_open_seat(parent)? else {
                    return Ok(SeatStart::Unjoined);
                };
                rows.insert_member(group, &seat, child, &author, OffsetDateTime::now_utc())?;
                Ok(SeatStart::Inherited {
                    hold: SeatHold {
                        group: format!("g-{group}"),
                        seat,
                        role,
                    },
                    from: parent.clone(),
                })
            })
        })
    }

    fn captures_group_turns(&self, session: &SessionId) -> Result<bool> {
        capture::captures_group_turns(self, session)
    }

    fn capture_group_turns(
        &self,
        session: &SessionId,
        messages: &[NewMessage],
        lost: &[LostTurn],
        redactor: &Redactor,
    ) -> Result<usize> {
        capture::capture_group_turns(self, session, messages, lost, redactor)
    }

    fn claude_group_capture(&self, session: &SessionId) -> Result<Option<ClaudeGroupCapture>> {
        capture::claude_group_capture(self, session)
    }

    fn capture_claude_group_turns(
        &self,
        before: &ClaudeGroupCapture,
        resumed: bool,
        position: &ClaudeCapturePosition,
        batch: ClaudeGroupTurns,
        redactor: &Redactor,
    ) -> Result<Option<usize>> {
        capture::capture_claude_group_turns(self, before, resumed, position, batch, redactor)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn close_group_with_outcome(
        &self,
        id: &str,
        closer: GroupCloser<'_>,
        now: OffsetDateTime,
        redactor: &Redactor,
        answer: Option<&str>,
        expected_and_audit: (Option<&str>, impl FnOnce(&str) -> Result<()>),
    ) -> Result<CloseGroupOutcome> {
        close::apply(self, id, closer, now, redactor, answer, expected_and_audit)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn close_evidence_digest(&self, id: &str, closer: GroupCloser<'_>) -> Result<Option<String>> {
        Ok(close::evidence(self, id, closer)?.map(|snapshot| snapshot.digest()))
    }
}

/// Remove `session` from its seat, and erase its group-only turns unless
/// `keep_turns` (a move keeps them).
fn leave(store: &Store, session: &SessionId, keep_turns: bool) -> Result<String> {
    store.write(|tx| {
        tx.groups().rows("leave group in", |rows| {
            let count = rows
                .remove_member(session, OffsetDateTime::now_utc())?
                .ok_or_else(|| {
                    refusal(
                        WriteRefusal::GroupMembership,
                        "the calling session has no group membership",
                    )
                })?;
            let erased = if keep_turns {
                0
            } else {
                rows.erase_group_turns(session)?
            };
            let cleared = rows.clear_set_summary(count)?;
            if erased > 0 {
                rows.optimize_search()?;
            }
            if erased > 0 || cleared > 0 {
                rows.truncate_wal()?;
            }
            Ok(format!("g-{count}"))
        })
    })
}

/// Seat `session` in group `n` under an automatic name that no member of the
/// group holds, so a join never displaces anyone.
fn seat_member(
    rows: &GroupRows<'_>,
    count: i64,
    session: &SessionId,
    now: OffsetDateTime,
) -> Result<(), RowError> {
    let seat = automatic_seat(session, |name| rows.seat_exists(count, name))?;
    rows.seat_member(count, session, &seat, now)
}
