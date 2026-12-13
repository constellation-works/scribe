//! Session selectors and the id universe shared with handoffs and groups.

use super::{LoadedSessions, Sessions};
use crate::error::refusal;
use crate::repository::Access;
use crate::repository::id::resolve;
use crate::{Error, Related, Result, SessionId, WriteRefusal};

impl<A: Access> Sessions<'_, A> {
    /// The session an id, a unique prefix or an `s-<n>` names, also counting
    /// sessions known only through a handoff.
    ///
    /// # Errors
    ///
    /// [`Error::SessionNotFound`], `id_ambiguous`, and the store's read
    /// errors.
    pub fn resolve_or_handoff(&self, input: &SessionId) -> Result<SessionId> {
        self.resolve_session_with(input, true, &[])
    }

    /// The full id of the one session `input` names, or whose id starts with
    /// it. Reads only.
    pub fn resolve(&self, input: &SessionId) -> Result<SessionId> {
        self.resolve_session_with(input, false, &[])
    }

    /// Resolve against the store and the supplied transcript IDs. An unknown
    /// selector is an error, including when it looks like a full ID.
    pub fn resolve_with(&self, input: &SessionId, transcripts: &[String]) -> Result<SessionId> {
        self.resolve_session_with(input, true, transcripts)
    }

    /// [`Sessions::resolve_or_handoff`], returning an id matching no known
    /// session as typed, also counting `extra_ids` in the session id universe.
    /// Reads only.
    pub fn resolve_or_typed_with(
        &self,
        input: &SessionId,
        extra_ids: &[String],
    ) -> Result<SessionId> {
        match self.resolve_session_with(input, true, extra_ids) {
            Err(Error::SessionNotFound { .. }) => Ok(input.clone()),
            other => other,
        }
    }

    /// Every session id the store knows: the universe display prefixes must
    /// be unique in. Reads only.
    pub fn ids(&self) -> Result<Vec<String>> {
        let loaded = self.loaded()?;
        self.session_id_universe(&loaded, true, &[])
    }

    /// `related` with a `session:` id prefix replaced by the full id, also
    /// counting `extra_ids` in the session id universe. Reads only.
    pub fn resolve_related_with(&self, related: &Related, extra_ids: &[String]) -> Result<Related> {
        if related.kind() != crate::RelatedKind::Session {
            return Ok(related.clone());
        }
        let Ok(input) = related.target().parse::<SessionId>() else {
            return Ok(related.clone());
        };
        match self.resolve_session_with(&input, true, extra_ids) {
            Ok(id) if id == input => Ok(related.clone()),
            Ok(id) => format!("session:{id}")
                .parse::<crate::Related>()
                .map_err(|error| refusal(WriteRefusal::InvalidId, error.to_string())),
            Err(Error::SessionNotFound { .. }) => Ok(related.clone()),
            Err(other) => Err(other),
        }
    }

    /// [`Sessions::resolve_related_with`] over a list. Reads only.
    pub fn resolve_relateds_with(
        &self,
        related: &[Related],
        extra_ids: &[String],
    ) -> Result<Vec<Related>> {
        related
            .iter()
            .map(|related| self.resolve_related_with(related, extra_ids))
            .collect()
    }

    fn session_id_universe(
        &self,
        loaded: &LoadedSessions,
        include_handoffs: bool,
        extra_ids: &[String],
    ) -> Result<Vec<String>> {
        let handoffs: Vec<SessionId> = if include_handoffs {
            self.read_context()
                .entries()
                .all()?
                .0
                .iter()
                .filter(|entry| {
                    entry.status == crate::EntryStatus::Active
                        && entry.tag.as_str() == crate::handoff::HANDOFF_TAG
                })
                .flat_map(crate::entry::Entry::session_ids)
                .collect()
        } else {
            Vec::new()
        };
        let mut ids: Vec<String> = loaded
            .records
            .iter()
            .map(|record| record.id.as_str().to_owned())
            .chain(
                loaded
                    .skipped
                    .iter()
                    .filter_map(|(id, _)| id.as_ref().map(|id| id.as_str().to_owned())),
            )
            .chain(loaded.numbers.keys().map(|id| id.as_str().to_owned()))
            .chain(
                loaded
                    .control
                    .sessions
                    .keys()
                    .map(|id| id.as_str().to_owned()),
            )
            .chain(
                loaded
                    .control
                    .codex_cursors
                    .keys()
                    .map(|id| id.as_str().to_owned()),
            )
            .chain(handoffs.iter().map(|id| id.as_str().to_owned()))
            .collect();
        for group in self.read_context().groups().all()? {
            ids.extend(group.members().into_iter().map(|id| id.to_string()));
            ids.push(group.opener);
        }
        ids.extend(extra_ids.iter().cloned());
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    fn resolve_session_with(
        &self,
        input: &SessionId,
        include_handoffs: bool,
        extra_ids: &[String],
    ) -> Result<SessionId> {
        let loaded = self.loaded()?;
        let not_found = || -> Result<SessionId> {
            Err(Error::SessionNotFound {
                id: input.clone(),
                path: self.place()?,
            })
        };
        let ids = self.session_id_universe(&loaded, include_handoffs, extra_ids)?;
        // An exact provider id first; then `s-<n>`, the row id (2_design.md
        // §15.7), which a provider's UUID never looks like.
        if !ids.iter().any(|id| id == input.as_str())
            && let Some(count) = input
                .as_str()
                .strip_prefix("s-")
                .and_then(|name| name.parse::<u64>().ok())
        {
            return match loaded
                .numbers
                .iter()
                .find(|(_, value)| value.get() == count)
            {
                Some((id, _)) => Ok(id.clone()),
                None => not_found(),
            };
        }
        match resolve(input.as_str(), &ids)? {
            Some(index) => ids[index]
                .parse::<SessionId>()
                .map_err(|error| refusal(WriteRefusal::InvalidId, error.to_string())),
            None => not_found(),
        }
    }
}
