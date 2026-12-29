//! `scribe search` (ORB-27707 step 3d): one query over the entries, the
//! sessions and, for `--kind message` or a default search that finds
//! nothing else, the stored messages (2_design.md §15.2); `--kind memory`
//! ranks the memory instead (§15.5).

use super::rule::{self as search, Found, SearchError, SearchQuery};
use super::rule::{Corpus, RecordKind};
use crate::app::entry;
use crate::app::session;
use crate::app::tag::ConfigReads;
use crate::runtime::Ctx;
use crate::runtime::error::ReadError;
use crate::store::Group;
use crate::{EntryFilter, SessionFilter, Skipped};

/// What `search` found.
pub struct Searched {
    /// The hits.
    pub found: Found,
    /// The group it was scoped to.
    pub group: Option<crate::store::Group>,
    /// The entry, session and memory files that could not be read.
    pub skipped: Vec<Skipped>,
    /// Whether the searched database was read from a read-only copy.
    pub read_only_copy: bool,
    /// Whether an interrupted memory write has yet to be completed.
    pub memory_pending: bool,
    /// Legacy memory items awaiting migration and omitted from search.
    pub memory_unmigrated: usize,
    /// For a default search that found no entry or session: how many stored
    /// messages match.
    pub message_matches: Option<usize>,
}

/// A refused query as a usage error (exit 2).
fn usage<E>(error: SearchError) -> ReadError<E> {
    match error {
        SearchError::NoTerms(_) => ReadError::Usage(error.to_string()),
    }
}

/// Run `query`, scoped to the sessions of `group` when given. The group,
/// the tag config, the entries and the sessions are read first; messages
/// are ranked by the store, not by `search`.
///
/// # Errors
///
/// [`ReadError::Usage`] for a query with no terms, an unknown group, or a
/// store error.
pub fn run<E>(
    ctx: &Ctx<'_, E>,
    query: &SearchQuery,
    group: Option<&str>,
) -> Result<Searched, ReadError<E>> {
    let store = ctx.store;
    let group = group.map(|id| store.read().groups().get(id)).transpose()?;
    let members = group.as_ref().map(Group::members);
    let config = store.read().tags().config()?;
    let mut query = query.clone();
    if let Some(tag) = &query.tag
        && let Some(definition) = config.tags.resolve(tag.as_str())
    {
        query.tag = Some(definition.name.clone());
    }
    let entries = store
        .read()
        .entries()
        .list_where(&EntryFilter::default(), entry::of_members(members.as_ref()))?;
    let sessions = session::list_sessions(
        &store.read(),
        &SessionFilter {
            include_inactive: true,
            ..SessionFilter::default()
        },
        members.as_ref(),
    )?;
    // The stored messages `query` keeps, and whether the store was opened as
    // a read-only copy.
    let stored_messages = |query: &SearchQuery| -> Result<(Found, bool), ReadError<E>> {
        let tokens = scribe_tools::text::tokens(&query.terms);
        let stored = match &group {
            Some(group) => store.read().groups().search_messages(&group.id, &tokens)?,
            None => store.read().messages().search(&tokens)?,
        };
        let found = search::messages(query, &stored, &sessions.listing.items).map_err(usage)?;
        Ok((found, stored.read_only_copy))
    };
    let mut read_only_copy = false;
    let mut memory_pending = false;
    let mut memory_unmigrated = 0;
    let mut memory_skipped = Vec::new();
    let found = if query.kind == Some(RecordKind::Memory) {
        let memory = store.read().memory();
        let view = memory.view()?;
        let archive = memory.archive()?;
        read_only_copy = view.read_only_copy;
        memory_pending = view.pending;
        memory_unmigrated = view.unmigrated;
        memory_skipped = view.skipped;
        search::memory(
            &query,
            search::MemoryCorpus {
                now: &view.now,
                milestones: &view.milestones,
                history: &archive,
            },
        )
        .map_err(usage)?
    } else if query.kind == Some(RecordKind::Message) {
        let (found, copy) = stored_messages(&query)?;
        read_only_copy = copy;
        found
    } else {
        let corpus = Corpus {
            entries: &entries.listing.items,
            sessions: &sessions.listing.items,
            messages: &[],
            tags: &config.tags,
            user: &config.user,
        };
        search::search(&query, corpus).map_err(usage)?
    };
    // A default search that finds no entry or session says when stored
    // messages match, since a line the user typed is only ever a message.
    // The count uses the same filters, so the command lists those messages.
    // A tag leaves messages out too: they carry none, so they never stand in.
    let mut message_matches = None;
    if query.kind.is_none() && query.tag.is_none() && found.total == 0 {
        let message_query = SearchQuery {
            kind: Some(RecordKind::Message),
            ..query.clone()
        };
        let (stored, copy) = stored_messages(&message_query)?;
        if stored.total > 0 {
            message_matches = Some(stored.total);
            read_only_copy = copy;
        }
    }
    let mut skipped = entries.skipped;
    skipped.extend(sessions.skipped);
    skipped.extend(memory_skipped);
    Ok(Searched {
        found,
        group,
        skipped,
        read_only_copy,
        memory_pending,
        memory_unmigrated,
        message_matches,
    })
}
