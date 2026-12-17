//! The first step: `meta`, `messages` and the first memory tables, and the
//! store id it records.

use cw_sqlite::rusqlite::{self, Transaction};
use std::path::Path;
use time::OffsetDateTime;

use crate::driver::sqlite::{DB_FILE, stamp};

/// Version 1 (phase 4): `meta`, `messages` and its FTS5 index, and the
/// memory tables phase 5 uses.
pub(super) const V1: &str = "
CREATE TABLE meta (
    id       INTEGER PRIMARY KEY CHECK (id = 1),
    store_id TEXT    NOT NULL CHECK (length(store_id) = 32),
    created  TEXT    NOT NULL
) STRICT;

CREATE TABLE messages (
    id      INTEGER PRIMARY KEY,
    session TEXT    NOT NULL CHECK (length(session) BETWEEN 1 AND 128),
    message TEXT    NOT NULL CHECK (length(message) >= 1),
    role    TEXT    NOT NULL CHECK (role IN ('user', 'assistant')),
    at      TEXT    NOT NULL,
    text    TEXT    NOT NULL,
    sha256  TEXT    NOT NULL CHECK (length(sha256) = 64),
    UNIQUE (session, message)
) STRICT;

CREATE VIRTUAL TABLE messages_fts USING fts5(
    text,
    content = 'messages',
    content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts (rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER messages_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts (messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER messages_au AFTER UPDATE OF text ON messages BEGIN
    INSERT INTO messages_fts (messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO messages_fts (rowid, text) VALUES (new.id, new.text);
END;

CREATE TABLE now_pending (
    id      INTEGER PRIMARY KEY,
    session TEXT    NOT NULL CHECK (length(session) BETWEEN 1 AND 128),
    message TEXT    NOT NULL CHECK (length(message) >= 1),
    subject TEXT    NOT NULL CHECK (length(subject) >= 1),
    text    TEXT    NOT NULL,
    created TEXT    NOT NULL,
    UNIQUE (session, subject)
) STRICT;
CREATE TRIGGER now_pending_cap BEFORE INSERT ON now_pending
WHEN (SELECT count(*) FROM now_pending WHERE session = new.session) >= 5
BEGIN
    SELECT RAISE(ABORT, 'a session holds at most 5 pending now candidates');
END;

CREATE TABLE memory_history (
    id         INTEGER PRIMARY KEY,
    item       TEXT    NOT NULL CHECK (length(item) >= 1),
    kind       TEXT    NOT NULL CHECK (length(kind) >= 1),
    text       TEXT    NOT NULL,
    sources    TEXT    NOT NULL CHECK (json_valid(sources) AND json_type(sources) = 'array'),
    removed_at TEXT    NOT NULL
) STRICT;

CREATE TABLE profile_revisions (
    n           INTEGER PRIMARY KEY AUTOINCREMENT,
    created     TEXT    NOT NULL,
    content     TEXT    NOT NULL,
    file_sha256 TEXT    CHECK (file_sha256 IS NULL OR length(file_sha256) = 64)
) STRICT;

CREATE TABLE profile_cursor (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    through_at      TEXT    NOT NULL,
    through_session TEXT    NOT NULL CHECK (length(through_session) BETWEEN 1 AND 128)
) STRICT;
";

/// Version 1: create the initial tables and record the database's store id.
pub(super) fn migrate_v1(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(V1)?;
    let created = now();
    let path = tx.path().map_or_else(|| Path::new(DB_FILE), Path::new);
    tx.execute(
        "INSERT INTO meta (id, store_id, created) VALUES (1, ?1, ?2)",
        (store_id(path, &created), &created),
    )?;
    Ok(())
}

/// The store id `meta` records: 32 hex characters from the creation time,
/// the process and the path, unique per database without a random source.
fn store_id(path: &Path, created: &str) -> String {
    let seed = format!(
        "{created}|{}|{}|{}",
        std::process::id(),
        OffsetDateTime::now_utc().unix_timestamp_nanos(),
        path.display()
    );
    crate::digest::prompt_sha256(&seed)
        .chars()
        .take(32)
        .collect()
}

fn now() -> String {
    stamp(OffsetDateTime::now_utc())
}

/// Store the automatic pass's scan position. A reset schema version can
/// already have the column, so replay keeps the saved position.
pub(super) fn migrate_v23(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let has_position = tx.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM pragma_table_info('meta') WHERE name = 'pass_scan_after'
         )",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_position {
        tx.execute_batch(
            "ALTER TABLE meta ADD COLUMN pass_scan_after INTEGER CHECK (pass_scan_after > 0);",
        )?;
    }
    Ok(())
}

/// Independent rotation for uncrewed automatic-pass probes. A replay after a
/// schema-version reset preserves the position.
pub(super) fn migrate_v30(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let exists = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('meta') WHERE name = 'pass_waiting_scan_after')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !exists {
        tx.execute_batch(
            "ALTER TABLE meta ADD COLUMN pass_waiting_scan_after INTEGER
             CHECK (pass_waiting_scan_after > 0);",
        )?;
    }
    Ok(())
}
