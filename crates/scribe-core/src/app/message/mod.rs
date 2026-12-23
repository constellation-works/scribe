//! Inspection of retained evidence, independent of search and model calls.

mod evidence;

use scribe_store::{MessageListFilter, MessageReadScope, MessageRecord, PassageSpan};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use crate::app::tag::ConfigReads;
use crate::composition::Context;
use crate::runtime::{Ctx, PortError};
use crate::{
    CommandError, EntryFilter, EntryStatus, Project, SessionFilter, SessionId, Snapshot, Speaker,
    TagName, Topic,
};

/// Conjunctive filters, also part of the continuation identity.
#[derive(Debug, Default, Serialize)]
pub struct Filter {
    /// Source session.
    pub session: Option<SessionId>,
    /// Entry topic.
    pub topic: Option<Topic>,
    /// Entry tag.
    pub tag: Option<TagName>,
    /// Source speaker.
    pub speaker: Option<Speaker>,
    /// Restrict to sessions of this project.
    pub project: Option<Project>,
    /// Requires the anchor layer.
    pub anchor: Option<String>,
    /// Requires the subject layer.
    pub subject: Option<String>,
    /// Order by time, latest first, across sessions. Left out of the
    /// continuation identity when unset, as before the option existed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub newest: bool,
}

/// Where a listing's page starts.
pub enum Start {
    /// This page, counted from 1. Messages stored since can shift it.
    Page(NonZeroUsize),
    /// The continuation an earlier page returned, refused once the listing
    /// changes.
    Cursor(String),
}

/// A page or a single source with neighbors.
pub enum Command {
    /// One page of a listing.
    List(Filter, NonZeroUsize, Start),
    /// Session, provider id and radius. With no session, the one visible
    /// session that holds the id.
    Show(Option<SessionId>, String, u32),
}

/// One verified slice. Auxiliary citations never confer tag membership.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Evidence {
    /// Recorded bytes.
    pub passage: PassageSpan,
    /// Entry carrying this passage.
    pub entry: Option<String>,
    /// Verified instruction, if separately retained.
    pub instruction: Option<PassageSpan>,
    /// Verified approval, if separately retained.
    pub approval: Option<PassageSpan>,
}

/// A complete retained turn with all matching passages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Turn {
    /// Source and text.
    #[serde(flatten)]
    pub record: MessageRecord,
    /// Why this turn appears.
    pub reason: &'static str,
    /// Only true for neighbors.
    pub context: bool,
    /// Half-open UTF-8 ranges.
    pub passages: Vec<Evidence>,
}

/// What a person calls a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// Model-written title, possibly empty.
    pub title: String,
    /// Its project.
    pub project: String,
}

/// Read result, including coverage for the selected scope.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// Listed turns.
    pub messages: Vec<Turn>,
    /// Number of matching turns before pagination.
    pub total: usize,
    /// Whether this is a subset.
    pub truncated: bool,
    /// Unavailable layers.
    pub warnings: Vec<&'static str>,
    /// Visible entries whose citations could not be resolved.
    pub gaps: Vec<String>,
    /// Zero-based, end-exclusive range.
    pub range: [usize; 2],
    /// Continuation bound to this listing.
    pub next_cursor: Option<String>,
    /// Pages following this one at this limit.
    pub remaining_pages: usize,
    /// Visible sessions with a due or failed pass.
    pub pending_indexing: Vec<SessionId>,
    /// Sessions with missing or incomplete coverage.
    pub incomplete_coverage: Vec<SessionId>,
    /// The store retains only cited assistant material.
    pub assistant_coverage: &'static str,
    /// Names of the page's cataloged sessions, for a terminal only: the JSON
    /// document and the continuation identity leave them out.
    #[serde(skip)]
    pub headings: BTreeMap<SessionId, Heading>,
}

impl crate::runtime::audit::Audited for Outcome {
    fn lines(&self) -> Vec<crate::runtime::audit::Line> {
        Vec::new()
    }
}

/// Visible sessions by message id. An id no visible turn has is absent.
pub type Holders = BTreeMap<String, Vec<SessionId>>;

/// Failure while reading or validating the request.
pub type Error = CommandError;

/// The sessions `message show` can open each of these message ids in.
///
/// # Errors
/// Store errors.
pub fn holders(ctx: &Context, ids: &[&str]) -> Result<Holders, CommandError> {
    Ok(ctx.core().store.read().messages().message_holders(ids)?)
}

/// Read without audit or write access.
///
/// # Errors
/// Store errors, stale cursor or missing requested turn.
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError> {
    crate::composition::execute(ctx, None, |_| run(&ctx.core(), command))
}

pub(crate) fn span(record: &MessageRecord, start: usize, end: usize) -> PassageSpan {
    PassageSpan {
        session: record.session.clone(),
        message: record.message.clone(),
        revision: record.revision,
        start,
        end,
    }
}

fn whole(record: MessageRecord, reason: &'static str) -> Turn {
    let passages = (!record.text.is_empty())
        .then(|| Evidence {
            passage: span(&record, 0, record.text.len()),
            entry: None,
            instruction: None,
            approval: None,
        })
        .into_iter()
        .collect();
    Turn {
        record,
        reason,
        context: reason == "context",
        passages,
    }
}

/// Scope every consumer against the same catalog view. Uncataloged turns
/// have no project and cannot satisfy an explicit project selection.
pub(crate) fn records(
    read: Snapshot<'_>,
    filter: &Filter,
    sessions: &[crate::SessionRecord],
) -> crate::Result<Vec<MessageRecord>> {
    let allowed: BTreeSet<_> = sessions.iter().map(|record| &record.id).collect();
    let mut page = read.messages().list_messages(
        &MessageListFilter {
            session: filter.session.clone(),
            speaker: None,
        },
        &MessageReadScope::Catalog,
        std::num::NonZeroU32::MAX,
        None,
    )?;
    if filter.project.is_some() {
        page.messages.retain(|turn| allowed.contains(&turn.session));
    }
    Ok(page.messages)
}

pub(crate) fn run<E: PortError>(ctx: &Ctx<'_, E>, command: Command) -> Result<Outcome, Error> {
    let read = ctx.store.read();
    let mut result = Outcome {
        assistant_coverage: "cited_only",
        ..Outcome::default()
    };
    let (mut filter, limit, from) = match command {
        Command::Show(session, message, around) => {
            let absent = || {
                CommandError::Usage(format!(
                    "no visible retained message has the id {message:?}"
                ))
            };
            let session = match session {
                Some(session) => session,
                None => {
                    let mut sessions = read
                        .messages()
                        .message_holders(&[&message])?
                        .remove(&message)
                        .unwrap_or_default();
                    if sessions.len() > 1 {
                        return Err(CommandError::MessageAmbiguous { message, sessions });
                    }
                    sessions.pop().ok_or_else(absent)?
                }
            };
            let found = read
                .messages()
                .show_message_around(&session, &message, around, &MessageReadScope::Catalog)?
                .ok_or_else(absent)?;
            result
                .messages
                .extend(found.before.into_iter().map(|item| whole(item, "context")));
            result.messages.push(whole(found.message, "target"));
            result
                .messages
                .extend(found.after.into_iter().map(|item| whole(item, "context")));
            result.total = result.messages.len();
            result.range = [0, result.total];
            let sessions =
                crate::app::session::list_sessions(&read, &SessionFilter::default(), None)?;
            result.headings = headings(&sessions.listing.items, &result.messages);
            return Ok(result);
        }
        Command::List(filter, limit, from) => (filter, limit.get(), from),
    };
    let generation = if filter.anchor.is_some() {
        read.catalog().generation()?
    } else {
        None
    };
    if filter.anchor.is_some() && generation.is_none() {
        result.warnings.push("anchor layer unavailable");
    }
    if filter.subject.is_some() {
        result.warnings.push("subject layer unavailable");
    }
    if !result.warnings.is_empty() {
        return Ok(result);
    }
    let stamp = read.messages().catalog_stamp()?;
    let sessions = crate::app::session::list_sessions(
        &read,
        &SessionFilter {
            project: filter.project.clone(),
            ..SessionFilter::default()
        },
        None,
    )?;
    let records = records(read, &filter, &sessions.listing.items)?;
    let mut ids: BTreeSet<_> = records.iter().map(|record| &record.session).collect();
    ids.extend(
        sessions
            .listing
            .items
            .iter()
            .map(|item| &item.id)
            .filter(|id| filter.session.as_ref().is_none_or(|target| target == *id)),
    );
    let covered = read.messages().covered_sessions(&ids)?;
    for id in ids {
        if sessions
            .control
            .get(id)
            .is_some_and(|control| control.due || control.consecutive_failures > 0)
        {
            result.pending_indexing.push(id.clone());
        }
        if !covered.contains(id.as_str()) {
            result.incomplete_coverage.push(id.clone());
        }
    }
    if let Some(tag) = &filter.tag
        && let Some(def) = read.tags().config()?.tags.resolve(tag.as_str())
    {
        filter.tag = Some(def.name.clone());
    }
    if filter.tag.is_some() || filter.topic.is_some() {
        let mut entries = read.entries().list(&EntryFilter {
            tag: filter.tag.clone(),
            status: Some(EntryStatus::Active),
            project: filter.project.clone(),
            topics: filter.topic.clone().into_iter().collect(),
            ..EntryFilter::default()
        })?;
        if filter.project.is_some() {
            let allowed: BTreeSet<_> = sessions
                .listing
                .items
                .iter()
                .map(|session| &session.id)
                .collect();
            entries.listing.items.retain(|entry| {
                entry
                    .cite
                    .as_ref()
                    .is_some_and(|cite| allowed.contains(&cite.session))
            });
        }
        evidence::collect(read, &filter, records, entries.listing.items, &mut result)?;
    } else {
        result.messages = records
            .into_iter()
            .filter(|record| filter.speaker.is_none_or(|role| role == record.role))
            .map(|item| whole(item, "retained"))
            .collect();
    }
    if stamp != read.messages().catalog_stamp()? {
        return Err(crate::Error::MessageCursor.into());
    }
    let mut stamp = stamp;
    if let Some(anchor) = &filter.anchor {
        select_anchor(read, anchor, &mut result)?;
        if generation != read.catalog().generation()? {
            return Err(crate::Error::MessageCursor.into());
        }
        stamp = Some(format!("{stamp:?}:{generation:?}"));
    }
    if filter.newest {
        // Stable after the reversal: turns of one instant keep the reverse of
        // their listed order.
        result.messages.reverse();
        result
            .messages
            .sort_by_key(|turn| std::cmp::Reverse(turn.record.at));
    }
    let mut page = paginate(result, &filter, stamp, limit, &from)?;
    page.headings = headings(&sessions.listing.items, &page.messages);
    Ok(page)
}

/// What the cataloged sessions among `turns` are called.
fn headings(sessions: &[crate::SessionRecord], turns: &[Turn]) -> BTreeMap<SessionId, Heading> {
    let listed: BTreeSet<_> = turns.iter().map(|turn| &turn.record.session).collect();
    sessions
        .iter()
        .filter(|session| listed.contains(&session.id))
        .map(|session| {
            let heading = Heading {
                title: session.title.clone(),
                project: session.project.to_string(),
            };
            (session.id.clone(), heading)
        })
        .collect()
}

fn paginate(
    mut result: Outcome,
    filter: &Filter,
    stamp: Option<String>,
    limit: usize,
    from: &Start,
) -> Result<Outcome, CommandError> {
    let invalid = || crate::Error::MessageCursor;
    // Entry changes need not advance the message generation. Bind the visible
    // projection too, including resolved auxiliary references and gaps.
    let binding = serde_json::to_vec(&(stamp, filter, &result)).map_err(|_| invalid())?;
    let digest = scribe_store::digest::bytes_sha256(&binding);
    let token = |offset| scribe_store::digest::prompt_sha256(&format!("{digest}:{offset}"));
    result.total = result.messages.len();
    let start = match from {
        Start::Cursor(cursor) => {
            let (index, check) = cursor.split_once('.').ok_or_else(invalid)?;
            let offset = index.parse::<usize>().map_err(|_| invalid())?;
            if check != token(offset) || offset >= result.total {
                return Err(invalid().into());
            }
            offset
        }
        Start::Page(page) => {
            let offset = (page.get() - 1).saturating_mul(limit);
            // An empty listing still has a first page.
            if offset > 0 && offset >= result.total {
                let pages = result.total.div_ceil(limit).max(1);
                return Err(CommandError::Usage(format!(
                    "no page {page}: the listing has {pages} at --limit {limit}"
                )));
            }
            offset
        }
    };
    let end = start.saturating_add(limit).min(result.total);
    result.range = [start, end];
    result.messages = result
        .messages
        .into_iter()
        .skip(start)
        .take(limit)
        .collect();
    result.truncated = result.messages.len() < result.total;
    result.remaining_pages = (result.total - end).div_ceil(limit);
    result.next_cursor = (end < result.total).then(|| format!("{end}.{}", token(end)));
    Ok(result)
}

fn select_anchor(read: Snapshot<'_>, anchor: &str, result: &mut Outcome) -> Result<(), Error> {
    let (kind, value) = anchor
        .split_once(':')
        .filter(|(candidate, value)| !candidate.is_empty() && !value.is_empty())
        .ok_or_else(|| CommandError::Usage("give --anchor kind:value".into()))?;
    let mut matches = std::collections::BTreeMap::new();
    for item in read.catalog().anchors()? {
        if item.source_kind == "message"
            && item.span.key.kind == kind
            && item.span.key.value == value
        {
            matches
                .entry((item.session, item.message))
                .or_insert_with(Vec::new)
                .push(item.span);
        }
    }
    result.messages.retain_mut(|turn| {
        let record = &turn.record;
        let Some(spans) = matches.remove(&(record.session.to_string(), record.message.clone()))
        else {
            return false;
        };
        turn.reason = "anchor";
        turn.passages = spans
            .into_iter()
            .filter_map(|hit| {
                let source = turn.passages.iter().find(|entry| {
                    entry.passage.start <= hit.start && entry.passage.end >= hit.end
                })?;
                Some(Evidence {
                    passage: span(record, hit.start, hit.end),
                    ..source.clone()
                })
            })
            .collect();
        !turn.passages.is_empty()
    });
    Ok(())
}
