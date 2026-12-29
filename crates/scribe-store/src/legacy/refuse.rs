//! Refuse roots that still contain a file store.

use std::path::Path;
use std::time::Duration;

use crate::driver::file;
use crate::driver::sqlite::{self, db_error};
use crate::error::{Error, Result};
use crate::repository::{document, session};
use crate::{
    CONTROL_FILE, ENTRIES_DIR, MARKS_FILE, PICKUPS_FILE, PROPOSALS_FILE, RECORD_EXT, SESSIONS_DIR,
    TAGS_FILE,
};

/// The legacy issue records' directory: a file store kind removed in
/// phase 2, refused like the rest of a file store.
const ISSUES_DIR: &str = "issues";

/// The legacy memory items' directory entries (`memory/m-<n>.md`).
const LEGACY_MEMORY_PREFIX: &str = "m-";

/// Items in the root that only a file store holds: `sessions/`,
/// `entries/`, `issues/`, a JSON document with records
/// in it (an empty one is a stamp), the root's Codex lock files and
/// legacy `memory/m-<n>.md` items. Read by name and as plain JSON, never
/// decoded as records.
pub(crate) fn file_store_items(root: &Path) -> Result<Vec<String>> {
    let mut items = Vec::new();
    if !file::inspect_root(root)? {
        return Ok(items);
    }
    for dir in [SESSIONS_DIR, ENTRIES_DIR, ISSUES_DIR] {
        if cw_fs::inspect_dir(&root.join(dir))? {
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
        if document_has_content(root, name)? {
            items.push(name.to_owned());
        }
    }
    items.extend(
        file::list_root(root)?
            .into_iter()
            .filter(|name| name.starts_with(".codex-") && name.ends_with(".lock")),
    );
    let memory = root.join(crate::MEMORY_DIR);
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
pub(crate) fn refuse_file_store(root: &Path) -> Result<()> {
    if file_store_items(root)?.is_empty() {
        return Ok(());
    }
    let sessions = session::read_moved(root)?;
    if sessions && file::inspect_root(root)? && document::read(root, |_, _, _| Ok(()))?.is_some() {
        // Files an interrupted move left beside the database; the next
        // write archives them.
        return Ok(());
    }
    Err(file_store_error(root))
}

/// Check a write without creating SQLite sidecars before deciding whether to refuse.
pub(crate) fn refuse_before_write(root: &Path, wait: Duration) -> Result<()> {
    if file_store_items(root)?.is_empty() {
        return Ok(());
    }
    let (moved, _) = sqlite::read_snapshot(root, wait, |conn, version, path| {
        let error = |source| db_error("read", path, source);
        Ok(session::moved(conn, version).map_err(error)?
            && document::moved(conn, version).map_err(error)?)
    })?;
    if moved {
        Ok(())
    } else {
        Err(file_store_error(root))
    }
}

pub(crate) fn file_store_error(root: &Path) -> Error {
    Error::corrupt(
        root,
        "this is a file store whose records never moved into scribe.db, and this build no longer reads one; run `scribe store migrate` with an earlier scribe build, then use this one",
    )
}

/// Whether a JSON document holds anything: an empty one is a stamp.
fn document_has_content(root: &Path, name: &str) -> Result<bool> {
    let path = root.join(name);
    if !cw_fs::inspect_file(&path)? {
        return Ok(false);
    }
    let bytes = file::read(&path)?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| Error::corrupt(&path, error))?;
    Ok(value.as_object().is_some_and(|object| {
        object
            .iter()
            .any(|(key, value)| key != "format" && !is_empty(value))
    }))
}

fn is_empty(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::Array(items) => items.is_empty(),
        serde_json::Value::Object(object) => object.is_empty(),
        serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_) => false,
    }
}
