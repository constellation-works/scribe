//! Rebuild checkpoint rows, legacy checkpoint discovery, and the advisory
//! Codex ingestion lock used across model calls.

use std::path::{Path, PathBuf};
use std::time::Duration;
use time::OffsetDateTime;

use crate::driver::file;
use crate::driver::sqlite::{Conn, OptionalExtension, SqlResult, db_error, stamp};
use crate::repository::ReadContext;
use crate::{Result, SESSIONS_DIR, SessionId};

const LOCKS_DIR: &str = "locks";

/// Serializes one session's ingestion without holding the database write
/// lock over model calls. The OS releases it on interruption.
#[derive(Debug)]
pub struct SessionLock {
    _lock: cw_fs::Lock,
}

pub(crate) fn lock_codex_ingestion(
    root: &Path,
    wait: Duration,
    id: &SessionId,
) -> Result<SessionLock> {
    if !file::inspect_root(root)? {
        cw_fs::create_private_dir(root)?;
    }
    let dir = root.join(LOCKS_DIR);
    if !cw_fs::inspect_dir(&dir)? {
        cw_fs::create_private_dir(&dir)?;
    }
    let path = dir.join(format!("codex-{id}.lock"));
    Ok(SessionLock {
        _lock: cw_fs::Lock::acquire(&path, "codex ingestion", wait)?,
    })
}

/// Every rebuild checkpoint file of a file store,
/// `sessions/<yyyy>/<mm>/.<id>.rebuild.md`, by session.
pub(crate) fn checkpoint_files(root: &Path) -> Result<Vec<(SessionId, PathBuf)>> {
    let mut out = Vec::new();
    let dir = root.join(SESSIONS_DIR);
    if !cw_fs::inspect_dir(&dir)? {
        return Ok(out);
    }
    for year in cw_fs::list(&dir)? {
        let year_dir = dir.join(&year);
        if !cw_fs::inspect_dir(&year_dir)? {
            continue;
        }
        for month in cw_fs::list(&year_dir)? {
            let month_dir = year_dir.join(&month);
            if !cw_fs::inspect_dir(&month_dir)? {
                continue;
            }
            for name in cw_fs::list(&month_dir)? {
                let Some(id) = name
                    .strip_prefix('.')
                    .and_then(|name| name.strip_suffix(".rebuild.md"))
                else {
                    continue;
                };
                let path = month_dir.join(&name);
                if let (Ok(id), true) = (id.parse(), cw_fs::inspect_file(&path)?) {
                    out.push((id, path));
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The rebuild checkpoint of `id`, read-only; `None` when the sessions are
/// still files or there is none.
pub(crate) fn read_checkpoint(root: &Path, id: &SessionId) -> Result<Option<String>> {
    let (found, _) = ReadContext::read_database(root, |conn, version, path| {
        if !super::moved(conn, version).map_err(|error| db_error("read", path, error))? {
            return Ok(None);
        }
        checkpoint(conn, version, id).map_err(|error| db_error("read", path, error))
    })?;
    Ok(found)
}

/// The rebuild checkpoint of `id`: a session record's file text.
fn checkpoint(conn: &Conn, version: u32, id: &SessionId) -> SqlResult<Option<String>> {
    // Schema 4 is the first with `sessions.forgotten`. A forgotten session
    // keeps no checkpoint, including one an older build left before the
    // version 8 repair deletes the row.
    let sql = if version >= 4 {
        "SELECT c.record FROM rebuild_checkpoints c JOIN sessions s ON s.id = c.session
         WHERE s.provider_session = ?1 AND s.forgotten IS NULL"
    } else {
        "SELECT c.record FROM rebuild_checkpoints c JOIN sessions s ON s.id = c.session
         WHERE s.provider_session = ?1"
    };
    conn.query_row(sql, [id.as_str()], |row| row.get(0))
        .optional()
}

/// Keep `text` as the rebuild checkpoint of `id`, which has a row.
pub(crate) fn put_checkpoint(
    conn: &Conn,
    id: &SessionId,
    text: &str,
    now: OffsetDateTime,
) -> SqlResult<usize> {
    conn.execute(
        "INSERT INTO rebuild_checkpoints (session, record, created)
         SELECT id, ?2, ?3 FROM sessions WHERE provider_session = ?1
         ON CONFLICT (session) DO UPDATE SET record = excluded.record, created = excluded.created",
        (id.as_str(), text, stamp(now)),
    )
}

/// Drop the rebuild checkpoint of `id`, if any.
pub(crate) fn drop_checkpoint(conn: &Conn, id: &SessionId) -> SqlResult<()> {
    conn.execute(
        "DELETE FROM rebuild_checkpoints WHERE session =
             (SELECT id FROM sessions WHERE provider_session = ?1)",
        [id.as_str()],
    )?;
    Ok(())
}
