//! The proposal repository: proposals and claims in `scribe.db`, their
//! lookup by id, and the session pass's candidate reservations.

use super::id::resolve;
use super::{Access, Proposals, ReadContext, ReadWrite, document};
use crate::driver::sqlite::{DB_FILE, db_error};
use crate::error::Result;
use crate::error::refusal;
use crate::{EntryId, Proposal, ProposalId, ProposalKind, WriteRefusal};

impl<'s, A: Access> Proposals<'s, A> {
    /// The proposal an exact id or a unique prefix of at least four
    /// characters names, as the write verbs resolve it, without locking or
    /// writing.
    ///
    /// # Errors
    ///
    /// `invalid_id`, `id_ambiguous`, `proposal_not_found` naming the file
    /// searched, and the store's read errors.
    pub fn resolve(&self, input: &str) -> Result<Proposal> {
        let proposals = self.all()?;
        let ids: Vec<String> = proposals
            .iter()
            .map(|proposal| proposal.id.to_string())
            .collect();
        let index = self.position(input, &ids)?;
        Ok(proposals[index].clone())
    }

    /// The index in `ids` of the proposal `input` names, as
    /// [`Proposals::resolve`] finds it; a miss is `proposal_not_found`,
    /// naming the id and the place searched.
    ///
    /// # Errors
    ///
    /// As [`Proposals::resolve`].
    pub fn position(&self, input: &str, ids: &[String]) -> Result<usize> {
        // A well-formed id is an exact lookup, as for entries; only other
        // input is a prefix, which needs four characters.
        let found = if input.parse::<ProposalId>().is_ok() {
            ids.iter().position(|id| id == input)
        } else {
            resolve(input, ids)?
        };
        found.ok_or_else(|| {
            refusal(
                WriteRefusal::ProposalNotFound,
                format!(
                    "no proposal {input} in {}; run 'scribe proposal list' with the same --root to see existing ids",
                    self.path().display()
                ),
            )
        })
    }

    /// Where the proposals are kept, for an error to name: `scribe.db`,
    /// which holds them as claim rows since ORB-26656. Every proposal
    /// diagnostic names it.
    #[must_use]
    pub fn path(&self) -> std::path::PathBuf {
        self.read_context().root.join(DB_FILE)
    }

    /// The entry ids a new entry may not take: those reserved by candidate
    /// proposals and those of deleted handoffs.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn reserved_entry_ids(&self) -> Result<Vec<EntryId>> {
        let mut ids: Vec<_> = self
            .all()?
            .into_iter()
            .filter(|proposal| proposal.kind == ProposalKind::Candidate)
            .map(|proposal| proposal.older)
            .collect();
        let deleted = self
            .read_context()
            .read_db(document::deleted_handoffs)?
            .unwrap_or_default();
        ids.extend(deleted);
        Ok(ids)
    }

    /// The exact proposal, if present, without reading other claims.
    ///
    /// # Errors
    ///
    /// The store's read errors, including corruption in the selected claim.
    pub fn get(&self, id: ProposalId) -> Result<Option<Proposal>> {
        Ok(self
            .read_context()
            .read_or_empty(|conn, path| document::claim(conn, path, id))?
            .into_iter()
            .next())
    }

    /// Every proposal, by id; none when there are none.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn all(&self) -> Result<Vec<Proposal>> {
        let mut proposals = self.read_context().read_or_empty(document::claims)?;
        proposals.sort_by_key(|proposal| proposal.id);
        Ok(proposals)
    }

    /// The context this handle reads with.
    fn read_context(&self) -> ReadContext<'s> {
        A::read_context(&self.context)
    }
}

/// The writes, on the repository a [`Tx`](crate::Tx) gives: a
/// [`Snapshot`](crate::Snapshot)'s cannot write.
impl Proposals<'_, ReadWrite> {
    /// Write the proposals that changed against the stored ones, in the
    /// write under way.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put_all(&self, proposals: &[Proposal]) -> Result<()> {
        self.context.step("write to", |conn, path| {
            let before = document::claims(conn, path)?;
            document::put_claims(conn, path, &before, proposals, |error| {
                db_error("write claims to", path, error)
            })
        })
    }
}
