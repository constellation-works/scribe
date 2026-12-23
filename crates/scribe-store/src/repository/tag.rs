//! Store tags, and the text of `config.toml`.
//!
//! The config is parsed and its tags merged with these in scribe-core
//! (`config`, `app/tag`).

use super::{Access, ReadContext, ReadWrite, Tags, document};
use crate::driver::file;
use crate::driver::sqlite::db_error;
use crate::error::{Error, Result};
use crate::{CONFIG_FILE, StoreTag};

impl<'s, A: Access> Tags<'s, A> {
    /// The text of `config.toml` and its path, or `None` when there is
    /// none. Core parses it (`scribe_core::config`).
    ///
    /// # Errors
    ///
    /// The file's read errors; `store_corrupt` when it is not UTF-8.
    pub fn config_text(&self) -> Result<Option<(std::path::PathBuf, String)>> {
        let path = self.config_path();
        if !self.read_context().root_exists()? || !cw_fs::inspect_file(&path)? {
            return Ok(None);
        }
        let bytes = file::read(&path)?;
        let text = std::str::from_utf8(&bytes).map_err(|error| Error::corrupt(&path, error))?;
        Ok(Some((path, text.to_owned())))
    }

    /// The store tags (`scribe entry tag add`), without writing.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn all(&self) -> Result<Vec<StoreTag>> {
        let mut tags = self.read_context().read_or_empty(document::tags)?;
        tags.retain(|tag| !tag.name.is_decision_or_item());
        Ok(tags)
    }

    /// The path of `config.toml`, whether or not it exists.
    #[must_use]
    pub fn config_path(&self) -> std::path::PathBuf {
        self.read_context().root.join(CONFIG_FILE)
    }

    /// The context this handle reads with.
    fn read_context(&self) -> ReadContext<'s> {
        A::read_context(&self.context)
    }
}

/// The writes, on the repository a [`Tx`](super::Tx) gives: a
/// [`Snapshot`](super::Snapshot)'s cannot write.
impl Tags<'_, ReadWrite> {
    /// Replace the store tags, in the write under way.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put_all(&self, tags: &[StoreTag]) -> Result<()> {
        self.context.step("write to", |conn, path| {
            document::put_tags(conn, path, tags, |error| {
                db_error("write tags to", path, error)
            })
        })
    }
}
