//! Read-only store export to a new or empty directory.

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::Store;
use crate::codec;
use crate::driver::{file, sqlite};
use crate::error::{Error, Result, refusal};
use crate::repository::{document as document_rows, session};
use crate::{
    CONTROL_FILE, ENTRIES_DIR, LEGACY_NOW_REASON, MARKS_FILE, PICKUPS_FILE, PROPOSALS_FILE,
    RECORD_EXT, SESSIONS_DIR, TAGS_FILE, WriteRefusal,
};

/// Every session table `scribe export --as jsonl` writes (phase 6), with
/// its row order.
const SESSION_EXPORT_TABLES: &[(&str, &str)] = &[
    ("sessions", "id"),
    ("segments", "session, n"),
    ("session_links", "session, position"),
    ("session_terms", "session, position"),
    ("codex_cursors", "session"),
    ("rebuild_checkpoints", "session"),
];

/// Every document table `scribe export --as jsonl` writes (phase 7), with
/// its row order.
const DOC_EXPORT_TABLES: &[(&str, &str)] = &[
    ("entries", "tag, n"),
    ("claims", "n"),
    ("agent_tags", "name"),
    ("marks", "position"),
    ("pickups", "position"),
];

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

#[derive(serde::Serialize)]
struct ExportAudit<'a> {
    format: u32,
    author: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(flatten)]
    record: &'a cw_app::Record,
}

/// What `scribe export --as jsonl` read from `scribe.db`, with which record
/// kinds already live there.
#[derive(Default)]
struct DbExport {
    /// Whether the session tables live in `scribe.db`.
    sessions_moved: bool,
    /// Whether the document tables live in `scribe.db`.
    docs_moved: bool,
    /// Rows from whichever kinds live in `scribe.db`, in table then row order.
    rows: Vec<(&'static str, serde_json::Value)>,
}

/// One provider hook in the audit log ([`Store::hook_runs`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookRun {
    /// When it ran.
    pub at: time::OffsetDateTime,
    /// The event, such as `stop`.
    pub event: String,
    /// Whether it did what it reports. A run Scribe does not follow, such as a
    /// headless one, fails its provenance check.
    pub succeeded: bool,
    /// What it wrote, such as `session:<id>`.
    pub target: Option<String>,
}

impl Store {
    /// `scribe export`: write every record to `target`, a directory that is
    /// created owner-only, or is empty, this user's and owner-only. Reads the store only: no lock,
    /// no store write (STD-01 R31).
    ///
    /// # Errors
    ///
    /// `export_target_exists` for any other target;
    /// `store_corrupt` for a file store whose records never moved into
    /// `scribe.db`; I/O and store failures.
    pub fn export(&self, target: &Path, as_format: ExportFormat) -> Result<ExportCounts> {
        // Without trailing separators, which would make a link's target answer
        // for the link.
        let target = &target.components().collect::<PathBuf>();
        let mut out = ExportCounts::default();
        let rows = match as_format {
            ExportFormat::Markdown => None,
            ExportFormat::Jsonl if !file::inspect_root(&self.root)? => Some(Vec::new()),
            ExportFormat::Jsonl => {
                let db = read_export(&self.root, SESSION_EXPORT_TABLES, DOC_EXPORT_TABLES)?;
                if !db.sessions_moved || !db.docs_moved {
                    self.read().context().refuse_missing_database()?;
                }
                self.read().context().check_stamp()?;
                Some(db.rows)
            }
        };
        // Finish reading and encoding the whole store before creating the target.
        // A refused store must not leave an empty directory or partial export.
        let mut pending = Vec::new();
        let mut write = |rel: String, bytes: &[u8]| -> Result<()> {
            pending.push((rel, bytes.to_vec()));
            Ok(())
        };
        match rows {
            Some(rows) => {
                let mut tables: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
                for (table, row) in rows {
                    let line = tables.entry(table).or_default();
                    serde_json::to_writer(&mut *line, &row).map_err(|error| {
                        Error::corrupt(target, format!("a row does not encode: {error}"))
                    })?;
                    line.push(b'\n');
                }
                let lines = |name: &str| {
                    tables.get(name).map_or(0, |bytes| {
                        bytes.iter().filter(|count| **count == b'\n').count()
                    })
                };
                out.sessions = lines("sessions");
                out.entries = lines("entries");
                out.claims = lines("claims");
                for (table, bytes) in tables {
                    write(format!("{table}.jsonl"), &bytes)?;
                }
            }
            None => {
                let loaded = self.read().sessions().loaded()?;
                let mut records = loaded.records;
                records.sort_by(|left, right| {
                    left.started
                        .cmp(&right.started)
                        .then_with(|| left.id.cmp(&right.id))
                });
                for record in &records {
                    let rel = format!(
                        "{SESSIONS_DIR}/{:04}/{:02}/{}{RECORD_EXT}",
                        record.started.year(),
                        u8::from(record.started.month()),
                        record.id
                    );
                    let bytes = codec::encode_session(&target.join(&rel), record)?;
                    write(rel, &bytes)?;
                }
                let path = target.join(CONTROL_FILE);
                write(
                    CONTROL_FILE.to_owned(),
                    &codec::encode_control(&path, &loaded.control)?,
                )?;
                out.sessions = records.len();
                out.skipped
                    .extend(loaded.skipped.into_iter().map(|(_, skipped)| skipped.path));
                self.export_documents(target, &mut write, &mut out)?;
            }
        }
        let audit = cw_app::AuditLog::new(self.audit_root()?);
        let records = audit
            .read(cw_app::Cap::bytes(1024 * 1024 * 1024))
            .map_err(|error| Error::from_audit(&audit.path(), error))?;
        let mut log = Vec::new();
        let mut audit_skipped = Vec::new();
        for record in records {
            let record = match record {
                Ok(record) => record,
                Err(cw_app::Error::Corrupt { path, line, .. }) => {
                    let mut location = path.into_os_string();
                    location.push(format!(":{line}"));
                    audit_skipped.push(location.into());
                    continue;
                }
                Err(error) => return Err(Error::from_audit(&audit.path(), error)),
            };
            let row = ExportAudit {
                format: cw_app::audit::FORMAT,
                author: record.self_reported_actor.as_deref(),
                reason: legacy_now_reason(&record),
                record: &record,
            };
            serde_json::to_writer(&mut log, &row)
                .map_err(|error| Error::corrupt(audit.path(), error))?;
            log.push(b'\n');
            out.audit_lines += 1;
        }
        out.skipped.splice(0..0, audit_skipped);
        if as_format == ExportFormat::Markdown || !log.is_empty() {
            write(cw_app::audit::FILE.to_owned(), &log)?;
        }
        prepare_target(target)?;
        for (rel, bytes) in pending {
            let path = target.join(&rel);
            let mut dir = target.to_path_buf();
            for part in Path::new(&rel)
                .parent()
                .into_iter()
                .flat_map(Path::components)
            {
                dir.push(part);
                // One level at a time, so a target that is gone stays gone.
                if !cw_fs::inspect_dir(&dir)? {
                    file::create_new_dir(&dir)?;
                }
            }
            cw_fs::write_atomic(&path, &bytes)?;
            out.files.push(rel);
        }
        Ok(out)
    }

    /// The provider hooks in the audit log, in its order. A hook that changed
    /// nothing leaves no line. Reads only, and skips a line it cannot read.
    ///
    /// # Errors
    ///
    /// When the audit log cannot be opened.
    pub fn hook_runs(&self) -> Result<Vec<HookRun>> {
        let audit = cw_app::AuditLog::new(self.audit_root()?);
        let records = audit
            .read(cw_app::Cap::bytes(1024 * 1024 * 1024))
            .map_err(|error| Error::from_audit(&audit.path(), error))?;
        Ok(records
            .into_iter()
            .filter_map(std::result::Result::ok)
            .filter_map(|record| {
                let event = record.command.strip_prefix("hook ")?.to_owned();
                let at = time::OffsetDateTime::parse(
                    &record.at,
                    &time::format_description::well_known::Rfc3339,
                )
                .ok()?;
                Some(HookRun {
                    at,
                    event,
                    succeeded: record.status == cw_app::audit::Status::Success,
                    target: record.target,
                })
            })
            .collect())
    }

    /// `scribe export --as markdown` of the documents: one file per entry,
    /// `proposals.json`, `tags.json`, `marks.json`, `pickups.json` and
    /// `audit.jsonl`, at the current format: a copy to read and keep, which
    /// no build reads back as a store.
    fn export_documents(
        &self,
        target: &Path,
        write: &mut dyn FnMut(String, &[u8]) -> Result<()>,
        out: &mut ExportCounts,
    ) -> Result<()> {
        let read = self.read();
        let (mut entries, skipped) = read.entries().all()?;
        entries.sort_by(|left, right| left.id.cmp(&right.id));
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
        out.skipped
            .extend(skipped.into_iter().map(|skipped| skipped.path));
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

fn legacy_now_reason(record: &cw_app::Record) -> Option<&'static str> {
    let code = record.target.as_deref()?.strip_prefix("store:memory:")?;
    (record.command == "store migrate"
        && record.status == cw_app::Status::Success
        && code == LEGACY_NOW_REASON)
        .then_some(LEGACY_NOW_REASON)
}

/// Create `target` owner-only, or accept it empty, this user's and owner-only.
///
/// Any other target is refused here (`export_target_exists`) before anything
/// is written, and before any parent is created unless `target` appears only
/// after that. The refusal is not in the admin app: it is the precondition
/// of the store's own filesystem write, and only the store touches the
/// filesystem. It is one of the store's documented exceptions to holding
/// no rule (ARCHITECTURE.md).
fn prepare_target(target: &Path) -> Result<()> {
    match file::symlink_metadata(target)? {
        None => {
            require_new_names(target)?;
            if let Some(parent) = target.parent().filter(|path| !path.as_os_str().is_empty()) {
                file::create_dir_all(parent)?;
            }
            match file::create_new_dir(target) {
                Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::AlreadyExists => {
                    Err(refusal(
                        WriteRefusal::ExportTargetExists,
                        format!(
                            "{} was created by something else during the export; \
                             export into a new directory",
                            target.display()
                        ),
                    ))
                }
                created => created,
            }
        }
        Some(meta) if meta.is_dir() => {
            if file::dir_is_non_empty(target)? {
                return Err(refusal(
                    WriteRefusal::ExportTargetExists,
                    format!(
                        "{} is not empty; export into a new or empty directory",
                        target.display()
                    ),
                ));
            }
            inspect_target(target)
        }
        Some(_) => Err(not_a_directory(target)),
    }
}

/// Refuse a missing `target` whose path goes back up with `..` after its
/// first missing directory: creating that directory would make the path name
/// one that already exists.
fn require_new_names(target: &Path) -> Result<()> {
    let mut path = PathBuf::new();
    let mut missing = false;
    for part in target.components() {
        path.push(part);
        missing = missing || file::symlink_metadata(&path)?.is_none();
        if missing && part == Component::ParentDir {
            return Err(refusal(
                WriteRefusal::ExportTargetExists,
                format!(
                    "{} goes back up with `..` from a directory that does not exist; \
                     name the export directory without it",
                    target.display()
                ),
            ));
        }
    }
    Ok(())
}

/// Accept an existing `target` only when it is this user's and owner-only,
/// and say in the refusal what to do instead.
fn inspect_target(target: &Path) -> Result<()> {
    let shown = target.display();
    let reason = match cw_fs::inspect_dir(target) {
        Ok(true) => return Ok(()),
        Ok(false) => {
            let gone = io::Error::from(io::ErrorKind::NotFound);
            return Err(Error::io("inspect", target, gone));
        }
        Err(cw_fs::Error::Symlink { .. }) => return Err(not_a_directory(target)),
        Err(cw_fs::Error::ForeignOwner { .. }) => {
            format!("{shown} belongs to another user; export into a new directory")
        }
        // The store's sentence for it, with the command that closes it.
        Err(error @ cw_fs::Error::Permissions { .. }) => {
            format!("{}; or export into a new directory", Error::from(error))
        }
        Err(error) => return Err(error.into()),
    };
    Err(refusal(WriteRefusal::ExportTargetExists, reason))
}

fn not_a_directory(target: &Path) -> Error {
    refusal(
        WriteRefusal::ExportTargetExists,
        format!("{} exists and is not a directory", target.display()),
    )
}

/// Read every moved table's rows for `scribe export --as jsonl`, read-only.
fn read_export(
    root: &Path,
    session_tables: &[(&'static str, &str)],
    doc_tables: &[(&'static str, &str)],
) -> Result<DbExport> {
    let (found, _) = sqlite::read(root, |conn, version, path| {
        let sessions_moved =
            session::moved(conn, version).map_err(|error| sqlite::db_error("read", path, error))?;
        let docs_moved = document_rows::moved(conn, version)
            .map_err(|error| sqlite::db_error("read", path, error))?;
        let mut rows = Vec::new();
        if sessions_moved {
            rows.extend(session::export_rows(conn, version, path, session_tables)?);
        }
        if docs_moved {
            rows.extend(session::export_rows(conn, version, path, doc_tables)?);
        }
        if version >= 9 {
            let tables = [
                ("groups", "id"),
                ("group_seats", "group_id, name"),
                ("group_members", "position"),
            ];
            rows.extend(session::export_rows(conn, version, path, &tables)?);
        }
        Ok(DbExport {
            sessions_moved,
            docs_moved,
            rows,
        })
    })?;
    Ok(found)
}
