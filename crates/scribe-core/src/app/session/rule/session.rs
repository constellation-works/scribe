//! The session records' rules (ruling (f)): whether a link may be added
//! (`check_link`), the children and tree derived from the records' links,
//! and the due rule a switched-on session's cadence applies
//! (`Cadence::pass_due`). Pure values and no I/O (STD-02 R5).

use std::collections::{BTreeMap, BTreeSet};
use time::{Duration, OffsetDateTime};

use crate::session::{
    Cadence, LinkError, LinkType, SessionControl, SessionId, SessionLink, SessionRecord,
};

impl Cadence {
    /// The due rule the `Stop` hook applies after each reply: a session that
    /// is on needs a pass once `every_minutes` have passed since
    /// `last_pass`, or `every_turns` user turns have arrived since it. A
    /// session that is off is never due; one already due stays due.
    #[must_use]
    pub fn pass_due(
        &self,
        control: &SessionControl,
        last_pass: OffsetDateTime,
        now: OffsetDateTime,
        turns_since: u32,
    ) -> bool {
        if !control.on {
            return false;
        }
        let waited = now - last_pass >= Duration::minutes(i64::from(self.every_minutes.get()));
        control.due || waited || turns_since >= self.every_turns.get()
    }
}

/// A session that links to another one, seen from the one it links to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    /// How the child relates to this session.
    pub kind: LinkType,
    /// The child session.
    pub session: SessionId,
    /// The child's record title.
    pub title: String,
}

/// Whether `link` may be added to `child`'s links. `known` holds every
/// session scribe knows (a record or a switch); `graph` every session's
/// links, recorded or pending. `Ok(false)` means the link is already there
/// and nothing changes; `Ok(true)` that it is new and valid.
///
/// # Errors
///
/// The target is `child` itself, unknown, would close a cycle (following
/// links of either type from the target reaches `child`), or `child`
/// already has another `spawned_from` parent.
pub fn check_link(
    child: &SessionId,
    link: &SessionLink,
    known: &BTreeSet<SessionId>,
    graph: &BTreeMap<SessionId, Vec<SessionLink>>,
) -> Result<bool, LinkError> {
    if &link.session == child {
        return Err(LinkError::SelfLink);
    }
    if !known.contains(&link.session) {
        return Err(LinkError::UnknownSession(link.session.clone()));
    }
    let own = graph.get(child).map_or(&[][..], Vec::as_slice);
    if own.contains(link) {
        return Ok(false);
    }
    if link.kind == LinkType::SpawnedFrom
        && let Some(parent) = own.iter().find(|link| link.kind == LinkType::SpawnedFrom)
    {
        return Err(LinkError::Conflict(parent.session.clone()));
    }
    // Walk every link out of the target; reaching the child is a loop.
    let mut seen: BTreeSet<&SessionId> = BTreeSet::new();
    let mut stack = vec![&link.session];
    while let Some(at) = stack.pop() {
        if at == child {
            return Err(LinkError::Cycle(link.session.clone()));
        }
        if seen.insert(at) {
            stack.extend(
                graph
                    .get(at)
                    .into_iter()
                    .flatten()
                    .map(|link| &link.session),
            );
        }
    }
    Ok(true)
}

/// Every session's children, derived from the records' links: for each
/// linked-to id, the records that link to it, oldest first (by `started`,
/// then id). A session with no children has no key.
#[must_use]
pub fn children(records: &[SessionRecord]) -> BTreeMap<SessionId, Vec<Child>> {
    let mut sorted: Vec<&SessionRecord> = records.iter().collect();
    sorted.sort_by(|left, right| {
        left.started
            .cmp(&right.started)
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut out: BTreeMap<SessionId, Vec<Child>> = BTreeMap::new();
    for record in sorted {
        for link in &record.links {
            out.entry(link.session.clone()).or_default().push(Child {
                kind: link.kind,
                session: record.id.clone(),
                title: record.title.clone(),
            });
        }
    }
    out
}

/// The session a record nests under in a tree: its `spawned_from` parent,
/// else the first session it `continues`.
#[must_use]
pub fn tree_parent(record: &SessionRecord) -> Option<&SessionId> {
    record
        .links
        .iter()
        .find(|link| link.kind == LinkType::SpawnedFrom)
        .or_else(|| record.links.first())
        .map(|link| &link.session)
}

/// `records` in tree order with each one's depth: every root (a record
/// whose tree parent is not among `records`) in the given order, each
/// followed depth-first by the records nested under it, in the given order.
/// Every record appears exactly once; links never form a cycle, and a
/// record reached twice is not repeated.
#[must_use]
pub fn tree_order(records: &[SessionRecord]) -> Vec<(usize, usize)> {
    let index: BTreeMap<&SessionId, usize> = records
        .iter()
        .enumerate()
        .map(|(index, record)| (&record.id, index))
        .collect();
    let mut nested: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut roots = Vec::new();
    for (inner_index, record) in records.iter().enumerate() {
        match tree_parent(record).and_then(|id| index.get(id)) {
            Some(&parent) if parent != inner_index => {
                nested.entry(parent).or_default().push(inner_index)
            }
            Some(_) | None => roots.push(inner_index),
        }
    }
    let mut out = Vec::with_capacity(records.len());
    let mut placed = vec![false; records.len()];
    let mut stack: Vec<(usize, usize)> = roots.into_iter().rev().map(|index| (0, index)).collect();
    loop {
        while let Some((depth, other_index)) = stack.pop() {
            if std::mem::replace(&mut placed[other_index], true) {
                continue;
            }
            out.push((depth, other_index));
            if let Some(kids) = nested.get(&other_index) {
                stack.extend(kids.iter().rev().map(|&kid| (depth + 1, kid)));
            }
        }
        // A loop with no root (only hand-edited files can make one) still
        // lists each of its records once, as roots.
        match placed.iter().position(|is_placed| !is_placed) {
            Some(index) => stack.push((0, index)),
            None => break,
        }
    }
    out
}
