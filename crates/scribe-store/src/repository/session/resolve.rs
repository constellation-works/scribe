//! Session selectors and the id universe shared with handoffs and groups.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use super::{LoadedSessions, Sessions};
use crate::entry::Entry;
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

    /// The session id universe loaded once, with the handoff ids and
    /// `extra_ids` counted, for many selector checks. Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn resolver(&self, extra_ids: &[String]) -> Result<SessionResolver> {
        let loaded = self.loaded()?;
        let ids = self.session_id_universe(&loaded, true, extra_ids)?;
        Ok(SessionResolver {
            ids,
            numbers: loaded.numbers,
        })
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
                .flat_map(Entry::session_ids)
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
        let ids = self.session_id_universe(&loaded, include_handoffs, extra_ids)?;
        match select(input, &ids, &loaded.numbers)? {
            Some(id) => Ok(id),
            None => Err(Error::SessionNotFound {
                id: input.clone(),
                path: self.place()?,
            }),
        }
    }
}

/// A session id universe and the `s-<n>` numbers, loaded once
/// ([`Sessions::resolver`]). It answers like [`Sessions::resolve_with`]
/// without reading the store again.
#[derive(Clone, Debug)]
pub struct SessionResolver {
    ids: Vec<String>,
    numbers: BTreeMap<SessionId, NonZeroU64>,
}

impl SessionResolver {
    /// Every id in the universe, sorted, without duplicates.
    #[must_use]
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    /// Every session's `s-<n>`.
    #[must_use]
    pub const fn numbers(&self) -> &BTreeMap<SessionId, NonZeroU64> {
        &self.numbers
    }

    /// The session `input` names, or `None` when it names none. `input` is
    /// read as [`Sessions::resolve_with`] reads it: an exact id wins, then an
    /// `s-<n>` (looked up by its number, never as a prefix), then a unique
    /// prefix of at least four characters.
    ///
    /// A numeric alias with no row yields `None` even when longer provider
    /// ids start with the same characters, such as `s-000001-one` for
    /// `s-000001`.
    ///
    /// `None` is an unknown selector: an input that matches no id in the
    /// universe, which the caller reports as its own not-found. Only the
    /// prefix step can match several ids; that is an error, never `None`.
    ///
    /// # Errors
    ///
    /// `usage_error` when `input` is shorter than four characters and is
    /// neither an exact id nor an `s-<n>`, or when the one id it prefixes is
    /// text that is not a valid session id, such as an extra id. An `s-<n>` is
    /// never refused for its length. `id_ambiguous` only for a prefix
    /// selector: one that is not an exact id or an `s-<n>` alias, has at least
    /// four characters, and starts several ids.
    pub fn resolve(&self, input: &SessionId) -> Result<Option<SessionId>> {
        select(input, &self.ids, &self.numbers)
    }
}

/// An exact provider id first; then `s-<n>`, the row id (2_design.md
/// §15.7), which a provider's UUID never looks like; then a unique prefix.
fn select(
    input: &SessionId,
    ids: &[String],
    numbers: &BTreeMap<SessionId, NonZeroU64>,
) -> Result<Option<SessionId>> {
    if !ids.iter().any(|id| id == input.as_str())
        && let Some(count) = input
            .as_str()
            .strip_prefix("s-")
            .and_then(|name| name.parse::<u64>().ok())
    {
        return Ok(numbers
            .iter()
            .find(|(_, value)| value.get() == count)
            .map(|(id, _)| id.clone()));
    }
    match resolve(input.as_str(), ids)? {
        Some(index) => ids[index]
            .parse::<SessionId>()
            .map(Some)
            .map_err(|error| refusal(WriteRefusal::InvalidId, error.to_string())),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ShortIds;

    #[test]
    fn numeric_display_prefixes_round_trip_with_and_without_a_matching_number() {
        let target = "s-000001-tail";
        let ids = vec![
            "alpha-session".to_owned(),
            "s-2".to_owned(),
            target.to_owned(),
        ];
        for matching_number in [false, true] {
            let mut numbers =
                BTreeMap::from([(target.parse().unwrap(), NonZeroU64::new(2).unwrap())]);
            if matching_number {
                numbers.insert(
                    "alpha-session".parse().unwrap(),
                    NonZeroU64::new(1).unwrap(),
                );
            }
            let mut shorts = ShortIds::new(ids.clone());
            shorts.set_aliases([(target.to_owned(), "s-2".to_owned())]);
            let prefix_only = shorts.prefixes_only();
            for shown in [prefix_only.display(target), shorts.display(target)] {
                assert_eq!(shown, "s-000001-");
                assert_eq!(
                    select(&shown.parse().unwrap(), &ids, &numbers)
                        .unwrap()
                        .unwrap()
                        .as_str(),
                    target
                );
            }
            for exact in ["s-2", target] {
                assert_eq!(
                    select(&exact.parse().unwrap(), &ids, &numbers)
                        .unwrap()
                        .unwrap()
                        .as_str(),
                    exact
                );
            }
            if matching_number {
                assert_eq!(
                    select(&"s-1".parse().unwrap(), &ids, &numbers)
                        .unwrap()
                        .unwrap()
                        .as_str(),
                    "alpha-session"
                );
            }
        }
    }

    #[test]
    fn numeric_provider_prefix_does_not_resolve_as_another_sessions_number() {
        let target = "s-100000-tail";
        let number_owner = "alpha-session";
        let ids = vec![number_owner.to_owned(), target.to_owned()];
        let displayed = ShortIds::new(ids.clone()).prefixes_only();
        let selector = displayed.display(target);
        assert_eq!(selector, "s-100000-");

        let target_number =
            BTreeMap::from([(target.parse().unwrap(), NonZeroU64::new(100_000).unwrap())]);
        assert_eq!(
            select(&"s-100000".parse().unwrap(), &ids, &target_number)
                .unwrap()
                .unwrap()
                .as_str(),
            target,
            "the former table selector resolves by the target's row number"
        );
        assert_eq!(
            select(&selector.parse().unwrap(), &ids, &target_number)
                .unwrap()
                .unwrap()
                .as_str(),
            target
        );

        let other_number = BTreeMap::from([
            (
                number_owner.parse().unwrap(),
                NonZeroU64::new(100_000).unwrap(),
            ),
            (target.parse().unwrap(), NonZeroU64::new(2).unwrap()),
        ]);
        assert_eq!(
            select(&selector.parse().unwrap(), &ids, &other_number)
                .unwrap()
                .unwrap()
                .as_str(),
            target,
            "the displayed prefix resolves by provider id, not by its numeric prefix"
        );
        assert_eq!(
            select(&"s-100000".parse().unwrap(), &ids, &other_number)
                .unwrap()
                .unwrap()
                .as_str(),
            number_owner,
            "the actual numeric alias still names its row owner"
        );
    }

    #[test]
    fn cached_resolver_names_each_selector_outcome() {
        let resolver = SessionResolver {
            ids: vec![
                "abc".to_owned(),
                "abcd-one".to_owned(),
                "abcd-two".to_owned(),
                "dddd/extra".to_owned(),
                "wxyz-three".to_owned(),
            ],
            numbers: BTreeMap::new(),
        };
        let selector = |text: &str| text.parse::<SessionId>().unwrap();
        // A short exact id is found, and it wins over the ids it prefixes.
        assert_eq!(
            resolver.resolve(&selector("abc")).unwrap(),
            Some(selector("abc"))
        );
        // A short input that is not an exact id is refused, not unknown.
        let short = resolver.resolve(&selector("ab")).unwrap_err();
        assert_eq!(short.code(), "usage_error", "{short:?}");
        // Four characters prefix two ids: ambiguous, not unknown.
        let ambiguous = resolver.resolve(&selector("abcd")).unwrap_err();
        assert_eq!(ambiguous.code(), "id_ambiguous", "{ambiguous:?}");
        // A unique prefix of one id resolves to it.
        assert_eq!(
            resolver.resolve(&selector("wxyz")).unwrap(),
            Some(selector("wxyz-three"))
        );
        // An eligible selector that names no session is unknown: `None`.
        assert_eq!(resolver.resolve(&selector("zzzz")).unwrap(), None);
        // A prefix of an extra id that is not a valid session id is a usage error.
        let invalid = resolver.resolve(&selector("dddd")).unwrap_err();
        assert_eq!(invalid.code(), "usage_error", "{invalid:?}");
    }
}
