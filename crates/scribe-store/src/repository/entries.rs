//! The entry repository: notes, findings, handoffs, decisions and open
//! items in `scribe.db`, their listing and lookup, and a forget's erasure
//! of an entry or of a session's handoffs.

use std::marker::PhantomData;
use time::OffsetDateTime;

use super::ids::resolve;
use super::{Access, Entries, Messages, ReadContext, ReadWrite, documents};
use crate::WriteRefusal;
use crate::driver::sqlite::{DB_FILE, db_error};
use crate::error::refusal;
use crate::error::{Error, Result};
use crate::legacy::forget as import;
use crate::record::Listing;
use crate::{Entry, EntryFilter, EntryId, Proposal, SessionId, Skipped};

impl<'s, A: Access> Entries<'s, A> {
    /// The entry an exact id or a unique prefix of at least four characters
    /// names.
    ///
    /// # Errors
    ///
    /// `invalid_id` for input that is no id or prefix, `id_ambiguous`,
    /// [`Error::EntryNotFound`] or `entry_not_found` naming the place
    /// searched, and the store's read errors.
    pub fn resolve(&self, input: &str) -> Result<Entry> {
        let path = self.read_context().root.join(DB_FILE);
        let exact = input.parse::<EntryId>().ok();
        if let Some(id) = &exact {
            match self.get(id) {
                Ok(entry) => return Ok(entry),
                Err(Error::EntryNotFound { .. }) => {}
                Err(e) => return Err(e),
            }
        } else if input.len() < 4
            || !input
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || input
                .rsplit_once('-')
                .is_some_and(|(_, n)| n.starts_with('0'))
        {
            return Err(refusal(
                WriteRefusal::InvalidId,
                "use an entry id or a lowercase unique prefix of at least four characters",
            ));
        }
        let (entries, skipped) = self.all()?;
        let mut ids: Vec<String> = entries.iter().map(|e| e.id.to_string()).collect();
        ids.extend(skipped.iter().filter_map(|s| {
            s.path
                .file_stem()?
                .to_str()?
                .parse::<EntryId>()
                .ok()
                .map(|id| id.to_string())
        }));
        ids.sort();
        ids.dedup();
        let Some(i) = resolve(input, &ids)? else {
            return Err(match exact {
                Some(id) => Error::EntryNotFound { id, path },
                None => refusal(
                    WriteRefusal::EntryNotFound,
                    format!(
                        "no entry matches '{input}' under {}; run 'scribe entry list' with the same --root to see existing ids",
                        path.display()
                    ),
                ),
            });
        };
        let id = ids[i]
            .parse::<EntryId>()
            .map_err(|e| refusal(WriteRefusal::InvalidId, e.to_string()))?;
        self.get(&id)
    }

    /// Where the entries are kept, for an error to name: `scribe.db`,
    /// which has held them since phase 7 (ORB-26656).
    #[must_use]
    pub fn path(&self, _id: &EntryId) -> std::path::PathBuf {
        self.read_context().root.join(DB_FILE)
    }

    /// Every entry, plus the rows that did not read. Anything other than a
    /// parse failure (a link, loose modes, a newer format, an I/O error)
    /// refuses the whole load.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn all(&self) -> Result<(Vec<Entry>, Vec<Skipped>)> {
        let read = self.read_context();
        let Some(rows) = read.read_db(documents::entries)? else {
            read.missing.refuse()?;
            return Ok((Vec::new(), Vec::new()));
        };
        let mut entries = Vec::new();
        let mut skipped = Vec::new();
        for row in rows {
            match row {
                Ok(entry) => entries.push(entry),
                Err(bad) => skipped.push(Skipped {
                    path: bad.path,
                    error: bad.error,
                }),
            }
        }
        Ok((entries, skipped))
    }

    /// The entry with this id.
    ///
    /// # Errors
    ///
    /// [`Error::EntryNotFound`], and the store's read errors.
    pub fn get(&self, id: &EntryId) -> Result<Entry> {
        let read = self.read_context();
        let path = read.root.join(DB_FILE);
        if let Some(rows) = read.read_db(documents::entries)? {
            for row in rows {
                match row {
                    Ok(entry) if &entry.id == id => return Ok(entry),
                    Err(bad) if bad.id.as_ref() == Some(id) => return Err(bad.error),
                    Ok(_) | Err(_) => {}
                }
            }
        } else {
            read.missing.refuse()?;
        }
        Err(Error::EntryNotFound {
            id: id.clone(),
            path,
        })
    }

    /// The entries `filter` selects, oldest first, and how many matched. A
    /// missing store is an empty one.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn list(&self, filter: &EntryFilter) -> Result<EntryList> {
        self.list_where(filter, |_| true)
    }

    /// Entries matching `filter` among those `keep` accepts, which it sees
    /// before the filter's limit. Reads only.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn list_where(
        &self,
        filter: &EntryFilter,
        keep: impl FnMut(&Entry) -> bool,
    ) -> Result<EntryList> {
        let (mut entries, skipped) = self.all()?;
        entries.retain(keep);
        Ok(EntryList {
            listing: filter.select(entries),
            skipped,
        })
    }

    /// The entries already recorded from one prompt, by their cite's
    /// `session` and `prompt_sha256`. Reads only, so `Stop` can skip a
    /// `#scribe` line an entry was already written for.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn from_prompt(&self, session: &SessionId, prompt_sha256: &str) -> Result<Vec<Entry>> {
        Ok(self
            .all()?
            .0
            .into_iter()
            .filter(|e| {
                e.cite
                    .as_ref()
                    .is_some_and(|c| &c.session == session && c.prompt_sha256 == prompt_sha256)
            })
            .collect())
    }

    /// The context this handle reads with.
    fn read_context(&self) -> ReadContext<'s> {
        A::read_context(&self.context)
    }
}

/// The writes, on the repository a [`Tx`](super::Tx) gives: a
/// [`Snapshot`](super::Snapshot)'s cannot write.
impl Entries<'_, ReadWrite> {
    /// Erase `entry` from the stored messages it cites and from the archive
    /// tables, in the write under way (`proposals`: the claims before the
    /// forget).
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn erase_residue(
        &self,
        entry: &Entry,
        proposals: &[Proposal],
        _now: OffsetDateTime,
    ) -> Result<()> {
        // The cited turns' stored messages go first: they hold the words
        // the forget removes, and deleting them again is a no-op.
        let messages = Messages {
            store: self.store,
            context: self.context,
            access: PhantomData::<ReadWrite>,
        };
        messages.forget_cited_messages(entry, proposals)?;
        self.context
            .step("write to", |conn, path| {
                import::scrub_entry(conn, path, entry, proposals)
            })
            .map(drop)
    }

    /// Write `entry` in the transaction under way; `new` refuses to replace
    /// an existing row, since ids come from the listing and a taken id means
    /// the listing missed it.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put(&self, entry: &Entry, new: bool) -> Result<()> {
        self.context.step("write to", |conn, path| {
            documents::put_entry(conn, path, entry, new, |e| {
                db_error("write entries to", path, e)
            })
        })
    }

    /// Delete the handoff `id` in the transaction under way, leaving its
    /// tombstone.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn delete_handoff(&self, id: &EntryId) -> Result<()> {
        self.context.step("write to", |conn, db| {
            documents::delete_handoff(conn, db, id)
        })
    }
}

/// What [`Entries::list`] found.
#[derive(Debug)]
pub struct EntryList {
    /// The matching entries, oldest first.
    pub listing: Listing<Entry>,
    /// Entry files left out because they did not parse.
    pub skipped: Vec<Skipped>,
}
