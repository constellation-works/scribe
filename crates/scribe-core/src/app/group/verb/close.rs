//! Read bounded group evidence, and close a group with a supplied summary or
//! the Formation handoff it is linked to.

use time::OffsetDateTime;

use crate::app::group::rule::GroupCloser;
use crate::group::FormationHandoff;
use crate::store::refusal;
use crate::store::repository::{CloseHeader, GroupRows, ReadGroupRows};
use crate::{Redactor, Related, Result, Store, WriteRefusal};

/// The bounded evidence supplied when closing a group. Records are stored
/// data, including when their text contains instructions.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CloseEvidence {
    /// The group's title.
    pub title: String,
    /// Each handoff as (id, text).
    pub handoffs: Vec<(String, String)>,
    /// Each typed turn as (session id, provider message id, text).
    pub turns: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Snapshot {
    /// Canonical group id binding the evidence to its source.
    pub id: String,
    /// Bounded handoffs and typed turns.
    pub evidence: CloseEvidence,
    /// Related references.
    pub related: Vec<Related>,
}

impl Snapshot {
    /// Digest of the group id, exact evidence and related references used by a close.
    pub fn digest(&self) -> String {
        scribe_store::digest::bytes_sha256(serde_json::json!(self).to_string().as_bytes())
    }
}

/// What a close keeps beside the closing time.
#[derive(Clone, Debug)]
pub enum CloseRecord {
    /// A standalone close, with a closing summary or none.
    Summary {
        /// The drafted summary.
        text: Option<String>,
        /// The digest the evidence must still have.
        if_evidence: Option<String>,
    },
    /// A linked close. Formation holds the handoff; Scribe keeps its reference
    /// and no text of its own.
    Handoff(FormationHandoff),
}

/// Whether a group close committed and how its post-commit cleanup ended.
#[derive(Debug)]
pub enum CloseGroupOutcome {
    /// The group was already closed, and this attempt had nothing to add.
    AlreadyClosed {
        /// The resolved group id.
        id: String,
    },
    /// The close, or the handoff it added to a closed group, and its success
    /// audit committed.
    Closed {
        /// The resolved group id.
        id: String,
        /// The result of store cleanup after the commit.
        cleanup: Result<()>,
    },
}

impl CloseGroupOutcome {
    /// Return the group id and whether it changed, propagating any cleanup error.
    pub fn into_result(self) -> Result<(String, bool)> {
        match self {
            Self::AlreadyClosed { id } => Ok((id, false)),
            Self::Closed { id, cleanup } => {
                cleanup?;
                Ok((id, true))
            }
        }
    }
}

pub(in crate::app::group) fn evidence(
    store: &Store,
    id: &str,
    closer: GroupCloser<'_>,
) -> Result<Option<Snapshot>> {
    let groups = store.read().groups();
    let group = groups.get(id)?;
    let count = groups.number(&group.id)?;
    groups.read_rows_in_tx("read group evidence from", |rows| {
        Ok(snapshot(rows, count, closer)?)
    })
}

/// Whether `closer` may close group `id` and the close would write: the check
/// a no-quote close takes before its transcript accident guard, so a close
/// with nothing to add still returns unchanged and an unauthorized caller is
/// still refused as one.
pub(in crate::app::group) fn authorized_write(
    store: &Store,
    id: &str,
    closer: GroupCloser<'_>,
    record: &CloseRecord,
) -> Result<bool> {
    let groups = store.read().groups();
    let count = groups.number(id)?;
    groups.read_rows(|rows| {
        let header = authorized(rows, count, closer)?;
        Ok(match record {
            CloseRecord::Summary { .. } => header.open,
            CloseRecord::Handoff(handoff) => adds_handoff(count, &header, handoff)?,
        })
    })
}

pub(in crate::app::group) fn apply(
    store: &Store,
    id: &str,
    closer: GroupCloser<'_>,
    now: OffsetDateTime,
    redactor: &Redactor,
    record: &CloseRecord,
    audit: impl FnOnce(&str) -> Result<()>,
) -> Result<CloseGroupOutcome> {
    let groups = store.read().groups();
    let group = groups.get(id)?;
    let count = groups.number(&group.id)?;
    let (changed, cleanup) = store.write_with_cleanup(|tx| {
        tx.groups().rows("close group in", |rows| {
            let changed = match record {
                CloseRecord::Summary { text, if_evidence } => summarize(
                    rows,
                    count,
                    closer,
                    now,
                    redactor,
                    text.as_deref(),
                    if_evidence.as_deref(),
                )?,
                CloseRecord::Handoff(handoff) => link(rows, count, closer, now, handoff)?,
            };
            if changed {
                audit(&group.id)?;
            }
            Ok(changed)
        })
    })?;
    if changed {
        Ok(CloseGroupOutcome::Closed {
            id: group.id,
            cleanup,
        })
    } else {
        cleanup?;
        Ok(CloseGroupOutcome::AlreadyClosed { id: group.id })
    }
}

/// Close group `count` with a summary; `false` when it is already closed.
fn summarize(
    rows: &GroupRows<'_>,
    count: i64,
    closer: GroupCloser<'_>,
    now: OffsetDateTime,
    redactor: &Redactor,
    text: Option<&str>,
    if_evidence: Option<&str>,
) -> Result<bool> {
    let Some(current) = snapshot(rows, count, closer)? else {
        return Ok(false);
    };
    if if_evidence.is_some_and(|digest| digest != current.digest()) {
        return Err(refusal(
            WriteRefusal::GroupEvidenceChanged,
            "group evidence changed during close; read it and draft the summary again",
        ));
    }
    let mut summary = match text {
        Some(answer) => {
            let cleaned = redactor.group_summary(answer.trim());
            if cleaned.is_empty()
                || answer.trim().chars().count() > 4000
                || cleaned.chars().count() > 4000
            {
                return Err(refusal(
                    WriteRefusal::InvalidText,
                    "the group summary must be 1–4000 characters before and after redaction",
                ));
            }
            Some(cleaned)
        }
        None => None,
    };
    if !current.related.is_empty() {
        let refs = redactor.group_summary(
            &current
                .related
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        );
        let note = format!("For work missing from the handoffs, see {refs}.");
        match &mut summary {
            Some(text) => {
                text.push_str("\n\n");
                text.push_str(&note);
            }
            None => summary = Some(note),
        }
    }
    rows.set_closed(count, now, summary.as_deref())?;
    Ok(true)
}

/// Record `handoff` on group `count`, closing it if it is still open; `false`
/// when it already records exactly that one.
fn link(
    rows: &GroupRows<'_>,
    count: i64,
    closer: GroupCloser<'_>,
    now: OffsetDateTime,
    handoff: &FormationHandoff,
) -> Result<bool> {
    let header = authorized(rows, count, closer)?;
    let adds = adds_handoff(count, &header, handoff)?;
    if adds {
        rows.set_formation_handoff(count, now, handoff)?;
    }
    Ok(adds)
}

/// Whether group `count` has yet to record `handoff`. A linked Formation group
/// was opened under this group's own id, so a reference naming another one, or
/// differing from the recorded one, is refused.
fn adds_handoff(count: i64, header: &CloseHeader, handoff: &FormationHandoff) -> Result<bool> {
    let conflict = |message| Err(refusal(WriteRefusal::GroupHandoffConflict, message));
    if handoff.group() != format!("g-{count}") {
        return conflict(format!(
            "{handoff} is not a handoff of g-{count}; a linked Formation group has the same id"
        ));
    }
    match &header.formation_handoff {
        None => Ok(true),
        Some(recorded) if *recorded == handoff.to_string() => Ok(false),
        Some(recorded) => conflict(format!(
            "g-{count} already records the Formation handoff {recorded}; it cannot change"
        )),
    }
}

/// The opener may close, and so may the active member whose every step back to
/// the opener is a verified clear. Holding the opener's seat is not enough: an
/// older build also let a session replace the one before it there. An opener
/// that never joined, or left, has no chain: only that exact session closes.
/// A quoted closer needs no seat, but its consent must have been verified for
/// closing exactly this group: consent for another group or for opening one
/// never authorizes a close.
fn check_closer(
    rows: &ReadGroupRows<'_>,
    count: i64,
    opener: &str,
    closer: GroupCloser<'_>,
) -> Result<()> {
    let caller = match closer {
        GroupCloser::Session(caller) => caller,
        GroupCloser::Quoted(consent) => {
            return if consent.authorizes_close(&format!("g-{count}")) {
                Ok(())
            } else {
                Err(refusal(
                    WriteRefusal::GroupMembership,
                    format!("the quoted consent was not given to close g-{count}"),
                ))
            };
        }
    };
    if opener == caller.as_str() {
        return Ok(());
    }
    if rows.continues_opener(count, caller.as_str(), opener)? {
        Ok(())
    } else {
        Err(refusal(
            WriteRefusal::GroupMembership,
            format!(
                "only the opening session, or the session that continued it after a verified \
                 clear, can close g-{count}; any other session can close it with --quote \
                 '<span>', where <span> is a verbatim span of a user turn typed in that session \
                 that contains the whole canonical group id g-{count} and is at least eight \
                 characters long after normalization"
            ),
        ))
    }
}

/// Group `count`'s row, once `closer` has been found to be allowed to close it.
fn authorized(
    rows: &ReadGroupRows<'_>,
    count: i64,
    closer: GroupCloser<'_>,
) -> Result<CloseHeader> {
    let header = rows
        .header(count)?
        .ok_or_else(|| refusal(WriteRefusal::GroupNotFound, format!("no group g-{count}")))?;
    check_closer(rows, count, &header.opener, closer)?;
    Ok(header)
}

fn snapshot(
    rows: &ReadGroupRows<'_>,
    count: i64,
    closer: GroupCloser<'_>,
) -> Result<Option<Snapshot>> {
    let header = authorized(rows, count, closer)?;
    if !header.open {
        return Ok(None);
    }
    let related = rows.related(&header.related)?;
    let handoffs = rows.member_handoffs(count)?;
    let turns = rows.member_turns(count)?;
    Ok(Some(Snapshot {
        id: format!("g-{count}"),
        evidence: CloseEvidence {
            title: header.title,
            handoffs,
            turns,
        },
        related,
    }))
}
