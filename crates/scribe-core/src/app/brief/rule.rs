//! The session-start page (`scribe brief`, and what the `SessionStart` hook
//! injects): a memory block, then `## Last group`, then `## Open items`,
//! then `## Recent sessions`. Every line carries its date, and the caps are
//! fixed because the page goes into every interactive session.
//!
//! - The memory block is opaque text the caller supplies: the memory
//!   block (`scribe memory show`). It is its own top block, so the
//!   design's Profile, Now and Milestones replace it without touching the
//!   sections below.
//! - Open items: the open and answered items across projects, open first
//!   then oldest, capped at ten lines, each with the id `scribe entry show`
//!   takes. An open question in the selected project that links an open
//!   proposal (`proposal:p-<n>`) carries a review cue naming it
//!   ([`review_proposals`]); the expanded `entry list` and `entry show`
//!   views use the same rule.
//! - Recent sessions: the last five active records, the session's own
//!   project first, titles only, each with the id `scribe session show`
//!   takes.
//! - Open claims: every open proposal, grouped by tag, each with the id that
//!   settles it and the words it rests on. They are carried for `--json`
//!   only: the text leaves the routine queue to `scribe proposal list`
//!   (specs/preference-claim-review.md).
//!
//! Model-free and pure (STD-02 R5): the caller reads the records and
//! proposals, and [`build`] only selects, orders and groups them;
//! [`Brief::text`] renders the one text both the command and the hook print.

use std::collections::{BTreeMap, BTreeSet};
use time::{OffsetDateTime, UtcOffset};

use crate::entry::{Entry, EntryId, EntryStatus, TagName};
use crate::handoff;
use crate::proposal::{Proposal, ProposalId, ProposalKind, ProposalState};
use crate::record::Project;
use crate::session::{SessionId, SessionRecord};

pub use crate::store::LastGroup;

/// How many sessions a brief shows when the caller does not say.
pub const DEFAULT_SESSIONS: usize = 5;

/// The longest quote a claim carries, in characters; a longer one is cut
/// and ends in `…`.
pub const QUOTE_CHARS: usize = 200;

/// The most sessions a brief shows.
pub const MAX_SESSIONS: usize = 20;

/// The brief.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brief {
    /// The memory block at the top, as the caller rendered it; `None` when
    /// there is none.
    pub memory: Option<String>,
    /// The project whose sessions come first; `None` orders every project's
    /// sessions by date alone.
    pub project: Option<Project>,
    /// The project's most recently opened group.
    pub last_group: Option<LastGroup>,
    /// The last sessions: the project's first, each part newest first.
    pub sessions: Vec<BriefSession>,
    /// Open and answered items, ordered by state and age.
    pub open_items: Vec<OpenItem>,
    /// The open claims, grouped by tag in tag order; claims by id within a tag.
    pub claims: Vec<ClaimGroup>,
}

impl Brief {
    /// How many open claims it lists.
    #[must_use]
    pub fn claim_count(&self) -> usize {
        self.claims.iter().map(|g| g.claims.len()).sum()
    }

    /// The text the command prints and the hook injects.
    #[must_use]
    pub fn text(&self) -> String {
        self.text_with_ids(&crate::ShortIds::default())
    }

    /// Render session names using the caller's catalog and prefix universe.
    #[must_use]
    pub fn text_with_ids(&self, ids: &crate::ShortIds) -> String {
        let mut out = String::from("# scribe brief\n\n");
        if let Some(memory) = self
            .memory
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            out.push_str(memory);
            out.push_str("\n\n");
        }
        if let Some(group) = &self.last_group {
            out.push_str(&format!(
                "## Last group\n{} · {}\n",
                group.id,
                one_line(&group.title)
            ));
            if let Some(summary) = &group.summary {
                out.push_str(summary);
                out.push('\n');
            } else if group.closed.is_none() {
                out.push_str("Still open.\n");
            }
            out.push('\n');
        }
        out.push_str("## Open items\n");
        if self.open_items.is_empty() {
            out.push_str("(none)\n");
        }
        for item in self.open_items.iter().take(10) {
            let question = one_line(&item.question);
            let question = if question.chars().count() > 120 {
                format!("{}…", question.chars().take(119).collect::<String>())
            } else {
                question
            };
            let task = item.task.as_deref().unwrap_or("-");
            let answer = if item.answer_in == "any" {
                String::new()
            } else if let Some(id) = item.answer_in.strip_prefix("session:") {
                format!("session:{} · ", ids.display(id))
            } else {
                format!("{} · ", item.answer_in)
            };
            out.push_str(&format!(
                "- {} · {} · {} · {} · {}{}{}\n",
                item.id,
                item.state,
                item.asked_by,
                task,
                answer,
                question,
                review_cue(&item.review_proposals)
            ));
        }
        if self.open_items.len() > 10 {
            let extra = self.open_items.len() - 10;
            let scope = self.project.as_ref().map_or(String::new(), |project| {
                let value = project.as_str();
                let word = if value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./:=,@%+".contains(c))
                {
                    value.to_owned()
                } else {
                    format!("'{}'", value.replace('\'', r"'\''"))
                };
                let separator = if value.starts_with('-') { "=" } else { " " };
                format!(" --review-project{separator}{word}")
            });
            out.push_str(&format!(
                "(+{extra} more: scribe entry list --tag open-item --state open --state answered{scope})\n",
            ));
        }
        out.push_str("\n## Recent sessions\n");
        if self.sessions.is_empty() {
            out.push_str("(none)\n");
        }
        for s in &self.sessions {
            match (s.has_record, &s.handoff) {
                (true, None) => out.push_str(&format!(
                    "- {} · {} · {} · {}\n",
                    ids.display(s.id.as_str()),
                    stamp(s.at),
                    s.project,
                    one_line(&s.title)
                )),
                (true, Some(handoff)) => out.push_str(&format!(
                    "- {} · {} · {} · {} [handoff: {}{}]\n",
                    ids.display(s.id.as_str()),
                    stamp(s.at),
                    s.project,
                    one_line(&s.title),
                    handoff,
                    s.handoff_mode
                        .map_or(String::new(), |m| format!(", mode: {}", m.as_str()))
                )),
                (false, Some(handoff)) => out.push_str(&format!(
                    "- {} · {} · {} · no session record [handoff: {}{}]\n",
                    ids.display(s.id.as_str()),
                    stamp(s.at),
                    s.project,
                    handoff,
                    s.handoff_mode
                        .map_or(String::new(), |m| format!(", mode: {}", m.as_str()))
                )),
                (false, None) => out.push_str(&format!(
                    "- {} · {} · {} · no session record\n",
                    ids.display(s.id.as_str()),
                    stamp(s.at),
                    s.project
                )),
            }
        }
        out
    }
}

/// An item awaiting the user or its asker.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct OpenItem {
    /// Entry identifier.
    pub id: String,
    /// Open or answered.
    pub state: &'static str,
    /// The asking session, if recorded.
    pub asked_by: String,
    /// First related task, if any.
    pub task: Option<String>,
    /// Where the answer is needed.
    pub answer_in: String,
    /// The question or action.
    pub question: String,
    /// The open proposals an open question in the selected project links
    /// (`proposal:p-<n>`), once each in reference order; empty otherwise
    /// ([`review_proposals`]).
    pub review_proposals: Vec<String>,
}

/// One session in the brief.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BriefSession {
    /// The session.
    pub id: SessionId,
    /// Its project.
    pub project: Project,
    /// Its one-line title; empty when the session has a handoff and no
    /// session record.
    pub title: String,
    /// Its last recorded activity: the newest of its last segment end (or
    /// record update) and its newest active handoff.
    pub at: OffsetDateTime,
    /// Whether scribe holds a session record for this session; `false` when
    /// it was not switched on and appears only through its handoff.
    pub has_record: bool,
    /// The newest active `handoff` entry for this session, when it has one.
    pub handoff: Option<EntryId>,
    /// How many active `handoff` entries this session has.
    pub handoffs: usize,
    /// Refresh mode of the newest handoff.
    pub handoff_mode: Option<crate::handoff::Mode>,
}

/// The open claims under one tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimGroup {
    /// The tag.
    pub tag: TagName,
    /// Its open claims, by id.
    pub claims: Vec<Claim>,
}

/// One open claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    /// The proposal that holds it; settling it settles the claim.
    pub id: ProposalId,
    /// What approving it would do.
    pub kind: ProposalKind,
    /// The words it rests on, as its line quotes them: a candidate's
    /// verbatim words from its turn, or a consistency proposal's first
    /// quoted span of an entry (its reason when it quotes none), on one
    /// line and cut at [`QUOTE_CHARS`].
    pub quote: String,
    /// What it claims: a candidate's context (an older claim's statement,
    /// else its quote), or a consistency proposal's reason.
    pub statement: String,
    /// A candidate's subject, when it has one.
    pub subject: Option<String>,
    /// The entry it would supersede or retire; `None` for a candidate.
    pub older: Option<EntryId>,
    /// The entry that would supersede `older`.
    pub newer: Option<EntryId>,
    /// When it was opened.
    pub opened_at: OffsetDateTime,
}

/// The review cue an item's line ends in: ` · Review p-7 · scribe proposal
/// show p-7`, the ids joined by `, ` when there are several; empty for none.
#[must_use]
pub fn review_cue(ids: &[String]) -> String {
    match ids {
        [] => String::new(),
        [id] => format!(" · Review {id} · scribe proposal show {id}"),
        ids => format!(" · Review {} · scribe proposal show <id>", ids.join(", ")),
    }
}

/// The ids of the open proposals among `proposals`.
#[must_use]
pub fn open_proposals(proposals: &[Proposal]) -> BTreeSet<ProposalId> {
    proposals
        .iter()
        .filter(|p| p.state == ProposalState::Open)
        .map(|p| p.id)
        .collect()
}

/// The proposals whose review `entry` cues: for an open question (an
/// active `open-item` with no answer) recorded in `project`, each
/// `proposal:p-<n>` it relates that is in `open`, once, in reference order.
/// Anything else (an answered, closed or withdrawn item, another or no
/// project, a settled or missing proposal, an item with no link) cues none.
/// Pure and model-free: the caller reads the proposals.
#[must_use]
pub fn review_proposals(
    entry: &Entry,
    project: Option<&Project>,
    open: &BTreeSet<ProposalId>,
) -> Vec<ProposalId> {
    use crate::entry::ItemState;
    if ItemState::of(entry) != Some(ItemState::Open) || project != Some(&entry.project) {
        return Vec::new();
    }
    let mut ids: Vec<ProposalId> = Vec::new();
    for related in &entry.related {
        if related.kind() != crate::record::RelatedKind::Proposal {
            continue;
        }
        if let Ok(id) = related.target().parse::<ProposalId>()
            && open.contains(&id)
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

/// Select open items from all projects, including legacy trial records,
/// each with the review cue [`review_proposals`] gives it for `project`
/// against the `open` proposals.
#[must_use]
pub fn open_items(
    entries: &[Entry],
    project: Option<&Project>,
    open: &BTreeSet<ProposalId>,
) -> Vec<OpenItem> {
    use crate::entry::ItemState;
    let mut items: Vec<_> = entries
        .iter()
        .filter_map(|e| {
            let state = ItemState::of(e)?;
            if state.is_settled() {
                return None;
            }
            Some((state, e.created, &e.id, e))
        })
        .collect();
    items.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
    items
        .into_iter()
        .map(|(state, _, _, e)| OpenItem {
            id: e.id.to_string(),
            state: state.as_str(),
            asked_by: e
                .item
                .as_ref()
                .map_or_else(|| e.author.name.to_string(), |i| i.asked_by.to_string()),
            task: e
                .related
                .iter()
                .find(|r| r.kind() == crate::record::RelatedKind::Task)
                .map(|r| r.target().to_owned()),
            answer_in: e
                .item
                .as_ref()
                .map_or_else(|| "any".to_owned(), |i| i.answer_in.to_string()),
            question: e.content.clone(),
            review_proposals: review_proposals(e, project, open)
                .into_iter()
                .map(|id| id.to_string())
                .collect(),
        })
        .collect()
}

/// Build the brief from every session record, entry and proposal.
///
/// Sessions: the active records other than `exclude` (the session being
/// started), plus any unrecorded session (never switched on, no record at
/// all) that has an active `handoff` entry, those in `project` first, each
/// part newest activity first, at most `sessions`. Claims: every open
/// proposal, in any project, under its candidate's tag or, for a consistency
/// proposal, the tag of the entry it would change.
#[must_use]
pub fn build(
    records: &[SessionRecord],
    entries: &[Entry],
    proposals: &[Proposal],
    project: Option<&Project>,
    exclude: Option<&SessionId>,
    sessions: usize,
) -> Brief {
    let mut by_session: BTreeMap<SessionId, Vec<&Entry>> = BTreeMap::new();
    for entry in entries
        .iter()
        .filter(|e| e.status == EntryStatus::Active && e.tag.as_str() == handoff::HANDOFF_TAG)
    {
        for sid in entry.session_ids() {
            by_session.entry(sid).or_default().push(entry);
        }
    }
    for list in by_session.values_mut() {
        list.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    }
    let recorded_ids: BTreeSet<&SessionId> = records.iter().map(|r| &r.id).collect();

    let mut recent: Vec<BriefSession> = records
        .iter()
        .filter(|r| r.active)
        .filter(|r| exclude.is_none_or(|s| &r.id != s))
        .map(|r| {
            let handoffs = by_session.get(&r.id);
            let newest = handoffs.and_then(|v| v.first().copied());
            let record_at = r.log.last().map_or(r.updated, |s| s.to);
            BriefSession {
                id: r.id.clone(),
                project: r.project.clone(),
                title: r.title.clone(),
                at: newest.map_or(record_at, |h| record_at.max(h.created)),
                has_record: true,
                handoff: newest.map(|h| h.id.clone()),
                handoffs: handoffs.map_or(0, Vec::len),
                handoff_mode: newest.and_then(|h| h.handoff_mode),
            }
        })
        .collect();
    for (sid, list) in &by_session {
        if recorded_ids.contains(sid) || exclude.is_some_and(|e| e == sid) {
            continue;
        }
        let Some(newest) = list.first() else {
            continue;
        };
        recent.push(BriefSession {
            id: sid.clone(),
            project: newest.project.clone(),
            title: String::new(),
            at: newest.created,
            has_record: false,
            handoff: Some(newest.id.clone()),
            handoffs: list.len(),
            handoff_mode: newest.handoff_mode,
        });
    }
    let elsewhere = |s: &BriefSession| project.is_some_and(|p| &s.project != p);
    recent.sort_by(|a, b| {
        elsewhere(a)
            .cmp(&elsewhere(b))
            .then_with(|| b.at.cmp(&a.at))
            .then_with(|| a.id.cmp(&b.id))
    });
    recent.truncate(sessions);

    let mut groups: BTreeMap<TagName, Vec<Claim>> = BTreeMap::new();
    for p in proposals.iter().filter(|p| p.state == ProposalState::Open) {
        let (tag, claim) = claim(p);
        groups.entry(tag).or_default().push(claim);
    }
    let claims = groups
        .into_iter()
        .map(|(tag, mut claims)| {
            claims.sort_by_key(|c| c.id);
            ClaimGroup { tag, claims }
        })
        .collect();
    Brief {
        memory: None,
        project: project.cloned(),
        last_group: None,
        sessions: recent,
        open_items: Vec::new(),
        claims,
    }
}

fn claim(p: &Proposal) -> (TagName, Claim) {
    match &p.candidate {
        Some(c) => (
            c.tag.clone(),
            Claim {
                id: p.id,
                kind: p.kind,
                quote: cut(&c.quote),
                statement: c.stated().unwrap_or(&c.quote).to_owned(),
                subject: c.subject.clone().filter(|s| !s.trim().is_empty()),
                older: None,
                newer: None,
                opened_at: p.opened_at,
            },
        ),
        None => (
            p.older.tag().clone(),
            Claim {
                id: p.id,
                kind: p.kind,
                quote: cut(p
                    .quotes
                    .first()
                    .map_or(p.reason.as_str(), |q| q.text.as_str())),
                statement: p.reason.clone(),
                subject: None,
                older: Some(p.older.clone()),
                newer: p.newer.clone(),
                opened_at: p.opened_at,
            },
        ),
    }
}

/// `2026-11-21 18:04Z`.
fn stamp(at: OffsetDateTime) -> String {
    let at = at.to_offset(UtcOffset::UTC);
    format!(
        "{} {:02}:{:02}Z",
        crate::record::nullable_date::format(at.date()),
        at.hour(),
        at.minute()
    )
}

/// `text` on one line, cut at [`QUOTE_CHARS`] characters with `…` last.
fn cut(text: &str) -> String {
    let line = one_line(text);
    if line.chars().count() <= QUOTE_CHARS {
        return line;
    }
    let mut out: String = line.chars().take(QUOTE_CHARS - 1).collect();
    out.push('…');
    out
}

/// `text` on one line: runs of whitespace, newlines included, become one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
