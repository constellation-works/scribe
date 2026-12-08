//! `scribe export` output for the database documents: entries, claims, store
//! tags, marks and pickups (docs/design/0-scribe/2_design.md §15.7, phase 7).
//! The documents' reads and writes belong to their handles in `repository/`
//! and the format stamps to `repository/stamps.rs`; slice 10 of the store
//! layout moves this export to `store/`.
//!
//! - **The legacy import.** Every write's transaction runs the legacy import
//!   first (`legacy/import.rs`): it records a new store's kinds as moved and
//!   imports the `pre-sqlite-*` and `pre-issue-*` archives into the archive
//!   tables (`legacy/archive.rs`).

use std::path::{Path, PathBuf};

use crate::codec;
use crate::error::Result;
use crate::{ENTRIES_DIR, MARKS_FILE, PICKUPS_FILE, PROPOSALS_FILE, RECORD_EXT, Store, TAGS_FILE};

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
        let read = self.read();
        let (mut entries, skipped) = read.entries().all()?;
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
        let proposals = read.proposals().all()?;
        let path = target.join(PROPOSALS_FILE);
        write(
            PROPOSALS_FILE.to_owned(),
            &codec::encode_proposals(&path, &proposals)?,
        )?;
        out.claims = proposals.len();
        let path = target.join(TAGS_FILE);
        write(
            TAGS_FILE.to_owned(),
            &codec::encode_tags(&path, &read.tags().all()?)?,
        )?;
        let path = target.join(MARKS_FILE);
        write(
            MARKS_FILE.to_owned(),
            &codec::encode_marks(&path, &read.marks().all()?)?,
        )?;
        let path = target.join(PICKUPS_FILE);
        write(
            PICKUPS_FILE.to_owned(),
            &codec::encode_pickups(&path, &read.pickups().all()?)?,
        )?;
        Ok(())
    }
}
