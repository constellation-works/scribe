//! The documents as a whole in `scribe.db`: entries, claims, store tags,
//! marks and pickups (docs/design/0-scribe/2_design.md §15.7,
//! phase 7), whether they moved in and the reads over them, the first write's
//! import of the file store's archives, and their part of `scribe export`.
//!
//! - **Reads.** Every read comes from the database. A root that still holds
//!   a file store (records in `sessions/`, `entries/`, the JSON documents, and
//!   no `scribe.db` they moved into) is refused: this build has no file decoder
//!   (phase 8). Reads take no lock and write nothing (STD-01 R31).
//! - **The first write.** [`Store::import_at_write`] runs at the start of the
//!   first write's transaction: it records a new store's kinds as moved,
//!   imports the `pre-sqlite-*` and `pre-issue-*` archives into the archive
//!   tables (`db/import`).
//! - **Stamps.** `control.json`, `proposals.json`, `tags.json`, `marks.json`
//!   and `pickups.json` are empty documents at the current format, so an
//!   older build refuses the store.

use std::path::{Path, PathBuf};

use crate::codec;
use crate::db::docs;
use crate::driver::sqlite::Conn as Connection;
use crate::error::Result;
use crate::session::ControlState;
use crate::{
    CONTROL_FILE, ENTRIES_DIR, MARKS_FILE, PICKUPS_FILE, PROPOSALS_FILE, RECORD_EXT, Store,
    TAGS_FILE,
};

/// The format of `scribe export`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    /// One file per session, the shape of today's record files, and
    /// `control.json`.
    Markdown,
    /// One line per row, one file per table.
    Jsonl,
}

/// What `scribe export` wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportCounts {
    /// The files written, relative to the target directory, in order.
    pub files: Vec<String>,
    /// Sessions written.
    pub sessions: usize,
    /// Entries written.
    pub entries: usize,
    /// Claims written.
    pub claims: usize,
    /// Audit lines written.
    pub audit_lines: usize,
    /// Records that did not read, so were not written.
    pub skipped: Vec<PathBuf>,
}

impl Store {
    /// Whether entries, claims, tags, marks and pickups
    /// live in `scribe.db`. Reads only.
    pub(crate) fn documents_moved(&self) -> Result<bool> {
        if !self.root_exists()? {
            return Ok(false);
        }
        Ok(docs::read(&self.root, |_, _, _| Ok(()))?.is_some())
    }

    /// Run `f` on the document tables when the documents live in the
    /// database (after checking the format stamp), else `None`.
    pub(crate) fn read_db<T>(
        &self,
        f: impl FnOnce(&Connection, u32, &Path) -> Result<T>,
    ) -> Result<Option<T>> {
        if !self.root_exists()? {
            return Ok(None);
        }
        let found = docs::read(&self.root, f)?;
        if found.is_some() {
            self.check_stamp()?;
        }
        Ok(found)
    }

    /// `f` on the document tables, or nothing for a store with no
    /// database yet; a file store is refused.
    pub(crate) fn read_or_empty<T>(
        &self,
        f: impl FnOnce(&Connection, &Path) -> Result<Vec<T>>,
    ) -> Result<Vec<T>> {
        match self.read_db(|conn, _version, path| f(conn, path))? {
            Some(found) => Ok(found),
            None => {
                self.refuse_file_store()?;
                Ok(Vec::new())
            }
        }
    }

    /// Rewrite the format stamps, or note it for after the write under way.
    pub(crate) fn stamp_format(&self) -> Result<()> {
        if self.after(|a| a.stamp = true) {
            return Ok(());
        }
        self.write_stamps()
    }

    /// `scribe export --as markdown` of the documents: one file per entry,
    /// `proposals.json`, `tags.json`, `marks.json`, `pickups.json` and
    /// `audit.jsonl`, at the current format: a copy to read and keep, which
    /// no build reads back as a store.
    pub(crate) fn export_documents(
        &self,
        target: &Path,
        write: &mut dyn FnMut(String, &[u8]) -> Result<()>,
        out: &mut crate::ExportCounts,
    ) -> Result<()> {
        let (mut entries, skipped) = self.load_entries()?;
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        for entry in &entries {
            let rel = format!(
                "{ENTRIES_DIR}/{}/{}{RECORD_EXT}",
                entry.tag.as_str(),
                entry.id
            );
            let bytes = codec::encode_entry(&target.join(&rel), entry)?;
            write(rel, &bytes)?;
        }
        out.entries = entries.len();
        out.skipped.extend(skipped.into_iter().map(|s| s.path));
        let proposals = self.proposals()?;
        let path = target.join(PROPOSALS_FILE);
        write(
            PROPOSALS_FILE.to_owned(),
            &codec::encode_proposals(&path, &proposals)?,
        )?;
        out.claims = proposals.len();
        let path = target.join(TAGS_FILE);
        write(
            TAGS_FILE.to_owned(),
            &codec::encode_tags(&path, &self.store_tags()?)?,
        )?;
        let path = target.join(MARKS_FILE);
        write(
            MARKS_FILE.to_owned(),
            &codec::encode_marks(&path, &self.all_marks()?)?,
        )?;
        let path = target.join(PICKUPS_FILE);
        write(
            PICKUPS_FILE.to_owned(),
            &codec::encode_pickups(&path, &self.pickups()?)?,
        )?;
        Ok(())
    }

    /// `control.json`, `proposals.json`, `tags.json`, `marks.json` and
    /// `pickups.json` at the current format with nothing in them: what
    /// they held lives in `scribe.db`, and each makes an older build that
    /// reads it refuse the store (STD-03 R10).
    fn write_stamps(&self) -> Result<()> {
        let control = self.root.join(CONTROL_FILE);
        cw_fs::write_atomic(
            &control,
            &codec::encode_control(&control, &ControlState::default())?,
        )?;
        let proposals = self.root.join(PROPOSALS_FILE);
        cw_fs::write_atomic(&proposals, &codec::encode_proposals(&proposals, &[])?)?;
        let tags = self.root.join(TAGS_FILE);
        cw_fs::write_atomic(&tags, &codec::encode_tags(&tags, &[])?)?;
        let marks = self.root.join(MARKS_FILE);
        cw_fs::write_atomic(&marks, &codec::encode_marks(&marks, &[])?)?;
        let pickups = self.root.join(PICKUPS_FILE);
        cw_fs::write_atomic(&pickups, &codec::encode_pickups(&pickups, &[])?)?;
        Ok(())
    }
}
