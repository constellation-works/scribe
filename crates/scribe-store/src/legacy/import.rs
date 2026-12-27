//! The file store's archives in `scribe.db` (docs/design/0-scribe/2_design.md
//! §15.7, phase 8).
//!
//! - **Import.** The first write (or `scribe store migrate`) imports each
//!   `pre-sqlite-<date>/` and `pre-issue-<date>/` directory into the
//!   `archive_records` table, in the write's own transaction, and checks the
//!   row count of each kind against the files. After the commit the
//!   directory is removed. A directory already imported is only removed,
//!   never imported twice, so a forget made since stays made.
//! - **No decoder.** The import reads no record format: a Markdown file is
//!   kept as its frontmatter (YAML read as JSON) and body, a JSON document
//!   and an audit line as JSON, anything else as text. A file that does not
//!   parse is kept as text, so nothing is lost.
//! - **Forget.** A session or entry forget erases from these rows in its
//!   own transaction, by field name: the session's records, switches,
//!   cursors and marks go; entries and claims that cite it lose the cite
//!   and its quotes; legacy audit lines that name it keep their audit
//!   fields and lose every other field. Unrelated records are kept.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

use crate::driver::file;
use crate::driver::sqlite::{self, Conn as Connection, DB_FILE, db_error, schema};
use crate::error::{Error, Result};
use crate::legacy::archive as rows;
use crate::legacy::{forget, refuse};
use crate::repository::{ReadContext, WriteContext, document, session};
use crate::session::{ControlState, SessionId};
use crate::{
    AUDIT_FILE, CONTROL_FILE, ENTRIES_DIR, MARKS_FILE, PICKUPS_FILE, PROPOSALS_FILE, RECORD_EXT,
    SESSIONS_DIR,
};

/// The directory the move put the file store's files in.
const MOVED_PREFIX: &str = "pre-sqlite-";

/// The directory issue records went to once converted to entries.
const ISSUE_PREFIX: &str = "pre-issue-";

/// What an archive import did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ArchiveCounts {
    /// Archive directories imported.
    archives: usize,
    /// Records imported.
    records: usize,
}

/// What `scribe store migrate`, or a write's own import, did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// Session records imported (always 0 since phase 8: only archives are
    /// imported).
    pub sessions: usize,
    /// Switches imported (always 0 since phase 8).
    pub switches: usize,
    /// Codex cursors imported (always 0 since phase 8).
    pub cursors: usize,
    /// Rebuild checkpoints imported (always 0 since phase 8).
    pub checkpoints: usize,
    /// Entries imported (always 0 since phase 8).
    pub entries: usize,
    /// Claims imported (always 0 since phase 8).
    pub claims: usize,
    /// Tags imported (always 0 since phase 8).
    pub tags: usize,
    /// Annotation marks imported (always 0 since phase 8).
    pub marks: usize,
    /// Pickups imported (always 0 since phase 8).
    pub pickups: usize,
    /// Retired migration count (zero).
    pub audit_lines: usize,
    /// Audit lines that did not parse (always 0 since phase 8).
    pub audit_torn: usize,
    /// Where files went (always `None` since phase 8: archives are
    /// imported, then removed).
    pub moved_to: Option<String>,
    /// `pre-sqlite-*` and `pre-issue-*` directories imported into the
    /// archive tables.
    pub archives: usize,
    /// Archived records imported.
    pub archived: usize,
    /// Unverified `now` items moved to memory history.
    pub legacy_now: usize,
}

/// Which move a write makes: its own, or `store migrate`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    /// At a write: never refused, so hooks keep working; a rebuild
    /// checkpoint becomes a row.
    AtWrite,
    /// `store migrate`: refused while a session is on, while a rebuild
    /// checkpoint file waits, or when there is no archive to import.
    ByHand,
}

/// The check `store migrate` runs before its import, inside its write.
pub(crate) type ImportCheck = Box<dyn FnOnce(&ImportFacts<'_>) -> Result<()>>;

/// What `store migrate`'s check reads, inside its write and before
/// anything is imported. Each read is made when asked for.
pub struct ImportFacts<'a> {
    root: &'a Path,
    read: ReadContext<'a>,
    conn: &'a Connection,
    leftovers: &'a [String],
}

impl ImportFacts<'_> {
    /// Whether any file-store material is left: items only a file store holds,
    /// or a `pre-sqlite-*`/`pre-issue-*` archive not yet in the tables.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn archives_pending(&self) -> Result<bool> {
        Ok(!self.leftovers.is_empty()
            || archives_pending(
                self.conn,
                &self.root.join(DB_FILE),
                &archive_dirs(self.root)?,
            )?)
    }

    /// Whether unverified `now` items or open memory journals remain.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn legacy_now_pending(&self) -> Result<bool> {
        self.read.memory().legacy_now_pending()
    }

    /// The sessions' switches.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn control(&self) -> Result<ControlState> {
        self.read.sessions().control()
    }

    /// Every rebuild checkpoint file of a file store, by session.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn checkpoint_files(&self) -> Result<Vec<(SessionId, PathBuf)>> {
        session::checkpoint_files(self.root)
    }
}

/// At the start of a write's transaction: record a new store's kinds as
/// in the database, import the file store's archives (and any files an
/// interrupted move left in the root). A file store is refused: its records never moved. `store
/// migrate` (`mode`) is refused first when no archive, unverified now
/// item or open memory journal is pending, or an archive import is unsafe.
pub(crate) fn import_at_write(
    root: &Path,
    write: WriteContext<'_>,
    mode: Move,
    check: Option<ImportCheck>,
    now: OffsetDateTime,
) -> Result<Imported> {
    let conn = write.connection();
    let path = root.join(DB_FILE);
    let fail = |error| db_error("move documents into", &path, error);
    let version = conn.version();
    let sessions_moved = session::moved(conn, version).map_err(fail)?;
    let documents_moved = document::moved(conn, version).map_err(fail)?;
    let leftovers = refuse::file_store_items(root)?;
    if !(leftovers.is_empty() || sessions_moved && documents_moved) {
        return Err(refuse::file_store_error(root));
    }
    if let Some(check) = check.filter(|_| mode == Move::ByHand) {
        check(&ImportFacts {
            root,
            read: write.read(),
            conn,
            leftovers: &leftovers,
        })?;
    }
    if !sessions_moved {
        session::mark_moved(conn, now, None).map_err(fail)?;
    }
    if !documents_moved {
        document::mark_moved(conn, now, |_| None).map_err(fail)?;
        write.stamp()?;
    }
    let mut moved = Imported::default();
    let archived = import_archives(root, &write, conn, now)?;
    let left = import_leftovers(root, &write, conn, &leftovers, now)?;
    moved.archives = archived.archives + left.archives;
    moved.archived = archived.records + left.records;
    if !leftovers.is_empty() {
        write.stamp()?;
    }
    Ok(moved)
}

/// Whether `store migrate` has anything to move or recover, without
/// opening a writer or making an audit record.
///
/// # Errors
///
/// The store's read errors.
pub(crate) fn migration_pending(root: &Path, read: ReadContext<'_>) -> Result<bool> {
    if read.memory().legacy_now_pending()? || !refuse::file_store_items(root)?.is_empty() {
        return Ok(true);
    }
    let archives = archive_dirs(root)?;
    if archives.is_empty() {
        return Ok(false);
    }
    let (pending, _) = sqlite::read(root, |conn, version, path| {
        if version < 20 {
            return Ok(None);
        }
        archives_pending(conn, path, &archives).map(Some)
    })?;
    Ok(pending.unwrap_or(true))
}

fn archives_pending(conn: &Connection, path: &Path, names: &[String]) -> Result<bool> {
    for name in names {
        if !rows::imported(conn, path, name)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The archive directories under the root, by name.
fn archive_dirs(root: &Path) -> Result<Vec<String>> {
    if !file::inspect_root(root)? {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for name in file::list_root(root)? {
        if (name.starts_with(MOVED_PREFIX) || name.starts_with(ISSUE_PREFIX))
            && cw_fs::inspect_dir(&root.join(&name))?
        {
            out.push(name);
        }
    }
    out.sort();
    Ok(out)
}

/// In the write's transaction: import every archive directory not yet
/// imported, check its counts, erase what earlier forgets erased, and
/// note every directory for removal after the commit.
fn import_archives(
    root: &Path,
    write: &WriteContext<'_>,
    conn: &Connection,
    now: OffsetDateTime,
) -> Result<ArchiveCounts> {
    let db = root.join(DB_FILE);
    let mut out = ArchiveCounts::default();
    for name in archive_dirs(root)? {
        let dir = root.join(&name);
        if !rows::imported(conn, &db, &name)? {
            out.records += import_dir(conn, &db, &name, &dir, None, now)?;
            out.archives += 1;
        }
        write.remove_archive(dir);
    }
    if out.archives > 0 {
        replay_forgets(conn, &db)?;
    }
    Ok(out)
}

/// Import file-store files an interrupted move left in the root, after
/// their records moved into `scribe.db`, as one more archive.
fn import_leftovers(
    root: &Path,
    write: &WriteContext<'_>,
    conn: &Connection,
    items: &[String],
    now: OffsetDateTime,
) -> Result<ArchiveCounts> {
    if items.is_empty() {
        return Ok(ArchiveCounts::default());
    }
    let db = root.join(DB_FILE);
    let base = format!("{MOVED_PREFIX}{}", moved_date(now));
    let mut name = base.clone();
    let mut count = 2;
    while rows::imported(conn, &db, &name)? || cw_fs::inspect_dir(&root.join(&name))? {
        name = format!("{base}.{count}");
        count += 1;
    }
    let records = import_dir(conn, &db, &name, root, Some(items), now)?;
    for item in items {
        write.remove_archive(root.join(item));
    }
    replay_forgets(conn, &db)?;
    Ok(ArchiveCounts {
        archives: 1,
        records,
    })
}

/// Remove an archive directory (or a leftover file) whose records are
/// in `scribe.db`: every file, then every directory, deepest first.
pub(crate) fn remove_archive(root: &Path, path: &Path) -> Result<()> {
    if !is_dir(path)? {
        return if cw_fs::inspect_file(path)? {
            file::remove(root, path).map(|_| ())
        } else {
            Ok(())
        };
    }
    if !cw_fs::inspect_dir(path)? {
        return Ok(());
    }
    for name in file::list_all(path)? {
        remove_archive(root, &path.join(name))?;
    }
    file::remove_empty_dir(path)
}

/// Import the files under `dir` (only `only` of its entries, when
/// given) as the archive `name`, and check the count of each kind.
fn import_dir(
    conn: &Connection,
    db: &Path,
    name: &str,
    dir: &Path,
    only: Option<&[String]>,
    now: OffsetDateTime,
) -> Result<usize> {
    let mut files = Vec::new();
    let top = match only {
        Some(only) => only.to_vec(),
        None => cw_fs::list(dir)?,
    };
    for item in top {
        collect(&dir.join(&item), &item, &mut files)?;
    }
    files.sort();
    let issue = name.starts_with(ISSUE_PREFIX);
    let mut expected: BTreeMap<String, usize> = BTreeMap::new();
    for rel in &files {
        let path = dir.join(rel);
        let bytes = file::read_archived(&path)?;
        let kind = classify(rel, issue);
        if kind == "audit" {
            for (count, line) in bytes.split(|byte| *byte == b'\n').enumerate() {
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                let line_no = u32::try_from(count + 1).unwrap_or(u32::MAX);
                rows::put_record(conn, db, name, rel, line_no, kind, &json_or_text(line))?;
                *expected.entry(kind.to_owned()).or_default() += 1;
            }
        } else {
            let record = match kind {
                "session" | "checkpoint" | "entry" | "issue" => markdown(&bytes),
                "other" => text(&bytes),
                _ => json_or_text(&bytes),
            };
            rows::put_record(conn, db, name, rel, 0, kind, &record)?;
            *expected.entry(kind.to_owned()).or_default() += 1;
        }
    }
    rows::put_archive(conn, db, name, files.len(), now)?;
    let found = rows::counts(conn, db, name)?;
    if found != expected {
        return Err(Error::corrupt(
            db,
            format!(
                "the archive import found {expected:?} records in {name} but scribe.db holds {found:?}"
            ),
        ));
    }
    Ok(expected.values().sum())
}

/// Erase from freshly imported archives what forgets made while they
/// were files erased: every forgotten session, and every entry forget
/// whose archive cleanup had not finished.
fn replay_forgets(conn: &Connection, db: &Path) -> Result<()> {
    for (id, tombstone) in session::forgotten(conn, schema(), db)? {
        forget::scrub_session(conn, db, &id, Some(tombstone.number))?;
    }
    let pending = document::pending_archive_forgets(conn, db)?;
    for item in &pending {
        forget::scrub_pending_entry(conn, db, item)?;
    }
    let ids: Vec<i64> = pending.iter().map(|forget| forget.id).collect();
    document::delete_pending_archive_forgets(conn, &ids, |error| {
        db_error("clear pending archive forgets in", db, error)
    })
}

/// Every regular file under `path` (itself when a file), as paths relative
/// to the archive, skipping Finder metadata (`.DS_Store`, `._*`).
fn collect(path: &Path, rel: &str, out: &mut Vec<String>) -> Result<()> {
    let base = rel.rsplit('/').next().unwrap_or(rel);
    if base == ".DS_Store" || base.starts_with("._") {
        // Never a record; removed with the archive.
        return Ok(());
    }
    if is_dir(path)? {
        if cw_fs::inspect_dir(path)? {
            for name in cw_fs::list(path)? {
                collect(&path.join(&name), &format!("{rel}/{name}"), out)?;
            }
        }
    } else if cw_fs::inspect_file(path)? {
        out.push(rel.to_owned());
    }
    Ok(())
}

/// Whether `path` is a directory itself (a link is not followed, and is
/// refused by the inspection that follows).
fn is_dir(path: &Path) -> Result<bool> {
    Ok(file::symlink_metadata(path)?.is_some_and(|meta| meta.is_dir()))
}

/// The kind of the archived file at `rel`.
fn classify(rel: &str, issue: bool) -> &'static str {
    let first = rel.split('/').next().unwrap_or(rel);
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let markdown = name.ends_with(RECORD_EXT);
    if issue {
        return if markdown { "issue" } else { "other" };
    }
    if is_moved_variant(first, SESSIONS_DIR) && rel.contains('/') {
        if name.starts_with('.') && name.ends_with(".rebuild.md") {
            return "checkpoint";
        }
        return if markdown { "session" } else { "other" };
    }
    if is_moved_variant(first, ENTRIES_DIR) && rel.contains('/') {
        return if markdown { "entry" } else { "other" };
    }
    for (base, kind) in [
        (PROPOSALS_FILE, "claims"),
        (CONTROL_FILE, "control"),
        (crate::TAGS_FILE, "tags"),
        (MARKS_FILE, "marks"),
        (PICKUPS_FILE, "pickups"),
        (AUDIT_FILE, "audit"),
    ] {
        if !rel.contains('/') && is_moved_variant(first, base) {
            return kind;
        }
    }
    "other"
}

/// A Markdown record as `{"front": {...}, "body": "..."}`; text when its
/// frontmatter does not parse.
fn markdown(bytes: &[u8]) -> Value {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return self::text(bytes);
    };
    let Some(rest) = text.strip_prefix("---\n") else {
        return json!({ "text": text });
    };
    let (front, body) = if let Some(body) = rest.strip_prefix("---\n") {
        ("", body)
    } else if let Some(at) = rest.find("\n---\n") {
        (&rest[..=at], &rest[at + 5..])
    } else if let Some(front) = rest.strip_suffix("\n---") {
        (front, "")
    } else {
        return json!({ "text": text });
    };
    let front = if front.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        match yaml_serde::from_str::<Value>(front) {
            Ok(value @ Value::Object(_)) => value,
            _ => return json!({ "text": text }),
        }
    };
    json!({ "front": front, "body": body })
}

/// JSON, or text when it does not parse.
fn json_or_text(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|_| text(bytes))
}

/// `{"text": ...}`, or `{"hex": ...}` for bytes that are not UTF-8.
fn text(bytes: &[u8]) -> Value {
    match std::str::from_utf8(bytes) {
        Ok(text) => json!({ "text": text }),
        Err(_) => {
            let mut hex = String::with_capacity(bytes.len() * 2);
            for byte in bytes {
                let _ = write!(&mut hex, "{byte:02x}");
            }
            json!({ "hex": hex })
        }
    }
}

/// `YYYY-MM-DD` of `now`, as the move dated its directories.
fn moved_date(now: OffsetDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        u8::from(now.month()),
        now.day()
    )
}

fn is_moved_variant(name: &str, base: &str) -> bool {
    name == base
        || name
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix('.'))
            .is_some_and(|suffix| {
                !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
            })
}
