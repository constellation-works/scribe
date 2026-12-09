//! Read-only store export to a new or empty directory.

use std::collections::BTreeMap;
use std::path::Path;

use crate::codec;
use crate::db;
use crate::db::documents::{ExportCounts, ExportFormat};
use crate::error::{Error, Result, refusal};
use crate::{CONTROL_FILE, LEGACY_NOW_REASON, RECORD_EXT, SESSIONS_DIR, Store, WriteRefusal};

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

#[derive(serde::Serialize)]
struct ExportAudit<'a> {
    format: u32,
    author: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(flatten)]
    record: &'a cw_app::Record,
}

impl Store {
    /// `scribe export`: write every record to `target`, a directory that is
    /// missing or empty, created owner-only. Reads the store only: no lock,
    /// no store write (STD-01 R31).
    ///
    /// # Errors
    ///
    /// `export_target_exists` for a directory with anything in it;
    /// `store_corrupt` for a file store whose records never moved into
    /// `scribe.db`; I/O and store failures.
    pub fn export(&self, target: &Path, as_format: ExportFormat) -> Result<ExportCounts> {
        let mut out = ExportCounts::default();
        let rows = match as_format {
            ExportFormat::Markdown => None,
            ExportFormat::Jsonl if !self.root_exists()? => Some(Vec::new()),
            ExportFormat::Jsonl => {
                let db = db::read_export(&self.root, SESSION_EXPORT_TABLES, DOC_EXPORT_TABLES)?;
                if !db.sessions_moved || !db.docs_moved {
                    self.read().context().refuse_missing_database()?;
                }
                self.read().context().check_stamp()?;
                Some(db.rows)
            }
        };
        let audit = cw_app::AuditLog::new(self.audit_root()?);
        let records = audit
            .read(cw_app::Cap::bytes(1024 * 1024 * 1024))
            .map_err(|e| Error::from_audit(&audit.path(), e))?;
        let mut log = Vec::new();
        for record in records {
            let record = match record {
                Ok(record) => record,
                Err(cw_app::Error::Corrupt { path, line, .. }) => {
                    let mut location = path.into_os_string();
                    location.push(format!(":{line}"));
                    out.skipped.push(location.into());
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
            serde_json::to_writer(&mut log, &row).map_err(|e| Error::corrupt(audit.path(), e))?;
            log.push(b'\n');
            out.audit_lines += 1;
        }
        prepare_target(target)?;
        let mut files = Vec::new();
        let mut write = |rel: String, bytes: &[u8]| -> Result<()> {
            let path = target.join(&rel);
            let mut dir = target.to_path_buf();
            for part in Path::new(&rel)
                .parent()
                .into_iter()
                .flat_map(Path::components)
            {
                dir.push(part);
                if !cw_fs::inspect_dir(&dir)? {
                    cw_fs::create_private_dir(&dir)?;
                }
            }
            cw_fs::write_atomic(&path, bytes)?;
            files.push(rel);
            Ok(())
        };
        match rows {
            Some(rows) => {
                let mut tables: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
                for (table, row) in rows {
                    let line = tables.entry(table).or_default();
                    serde_json::to_writer(&mut *line, &row).map_err(|e| {
                        Error::corrupt(target, format!("a row does not encode: {e}"))
                    })?;
                    line.push(b'\n');
                }
                let lines = |name: &str| {
                    tables
                        .get(name)
                        .map_or(0, |b| b.iter().filter(|c| **c == b'\n').count())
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
                records.sort_by(|a, b| a.started.cmp(&b.started).then_with(|| a.id.cmp(&b.id)));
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
                    .extend(loaded.skipped.into_iter().map(|(_, s)| s.path));
                self.export_documents(target, &mut write, &mut out)?;
            }
        }
        if as_format == ExportFormat::Markdown || !log.is_empty() {
            write(cw_app::audit::FILE.to_owned(), &log)?;
        }
        out.files = files;
        Ok(out)
    }
}

fn legacy_now_reason(record: &cw_app::Record) -> Option<&'static str> {
    let code = record.target.as_deref()?.strip_prefix("store:memory:")?;
    (record.command == "store migrate"
        && record.status == cw_app::Status::Success
        && code == LEGACY_NOW_REASON)
        .then_some(LEGACY_NOW_REASON)
}

/// Create `target` owner-only, or accept it empty.
///
/// A non-empty or non-directory target is refused here
/// (`export_target_exists`), not in the admin app: it is the precondition
/// of the store's own filesystem write, and only the store touches the
/// filesystem. It is one of the store's documented exceptions to holding
/// no rule (ARCHITECTURE.md).
fn prepare_target(target: &Path) -> Result<()> {
    match db::files::symlink_metadata(target)? {
        None => {
            if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
                db::files::create_dir_all(parent)?;
            }
            Ok(cw_fs::create_private_dir(target)?)
        }
        Some(meta) if meta.is_dir() => {
            if db::files::dir_is_non_empty(target)? {
                return Err(refusal(
                    WriteRefusal::ExportTargetExists,
                    format!(
                        "{} is not empty; export into a new or empty directory",
                        target.display()
                    ),
                ));
            }
            Ok(())
        }
        Some(_) => Err(refusal(
            WriteRefusal::ExportTargetExists,
            format!("{} exists and is not a directory", target.display()),
        )),
    }
}
