//! Refuse roots that still contain a file store.

use crate::db;
use crate::driver::files;
use crate::error::{Error, Result};
use crate::legacy::import::archive_import::is_empty;
use crate::{
    CONTROL_FILE, ENTRIES_DIR, MARKS_FILE, PICKUPS_FILE, PROPOSALS_FILE, RECORD_EXT, SESSIONS_DIR,
    Store, TAGS_FILE,
};

/// The legacy memory items' directory entries (`memory/m-<n>.md`).
const LEGACY_MEMORY_PREFIX: &str = "m-";

impl Store {
    /// Items in the root that only a file store holds: `sessions/`,
    /// `entries/`, `issues/`, a JSON document with records
    /// in it (an empty one is a stamp), the root's Codex lock files and
    /// legacy `memory/m-<n>.md` items. Read by name and as plain JSON, never
    /// decoded as records.
    pub(crate) fn file_store_items(&self) -> Result<Vec<String>> {
        let mut items = Vec::new();
        if !self.root_exists()? {
            return Ok(items);
        }
        for dir in [SESSIONS_DIR, ENTRIES_DIR, crate::ISSUES_DIR] {
            if cw_fs::inspect_dir(&self.root.join(dir))? {
                items.push(dir.to_owned());
            }
        }
        for name in [
            CONTROL_FILE,
            PROPOSALS_FILE,
            TAGS_FILE,
            MARKS_FILE,
            PICKUPS_FILE,
        ] {
            if self.document_has_content(name)? {
                items.push(name.to_owned());
            }
        }
        items.extend(
            files::list_root(&self.root)?
                .into_iter()
                .filter(|n| n.starts_with(".codex-") && n.ends_with(".lock")),
        );
        let memory = self.root.join(crate::MEMORY_DIR);
        if cw_fs::inspect_dir(&memory)? {
            for name in cw_fs::list(&memory)? {
                if name.starts_with(LEGACY_MEMORY_PREFIX)
                    && name.ends_with(RECORD_EXT)
                    && cw_fs::inspect_file(&memory.join(&name))?
                {
                    items.push(format!("{}/{name}", crate::MEMORY_DIR));
                }
            }
        }
        Ok(items)
    }

    /// Refuse a file store whose records never moved into `scribe.db`.
    pub(crate) fn refuse_file_store(&self) -> Result<()> {
        if self.file_store_items()?.is_empty() {
            return Ok(());
        }
        let sessions = db::sessions::read_moved(&self.root)?;
        if sessions && self.read().context().documents_moved()? {
            // Files an interrupted move left beside the database; the next
            // write archives them.
            return Ok(());
        }
        Err(self.file_store_error())
    }

    pub(crate) fn file_store_error(&self) -> Error {
        Error::corrupt(
            &self.root,
            "this is a file store whose records never moved into scribe.db, and this build no longer reads one; run `scribe store migrate` with an earlier scribe build, then use this one",
        )
    }

    /// Whether a JSON document holds anything: an empty one is a stamp.
    fn document_has_content(&self, name: &str) -> Result<bool> {
        let path = self.root.join(name);
        if !cw_fs::inspect_file(&path)? {
            return Ok(false);
        }
        let bytes = files::read(&path)?;
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| Error::corrupt(&path, e))?;
        Ok(value
            .as_object()
            .is_some_and(|o| o.iter().any(|(k, v)| k != "format" && !is_empty(v))))
    }
}
