//! Additive V27 anchor storage, generations and transactional invalidation.

/// V26 belongs to the message foundation; anchors append a new step.
const V27: &str = "
CREATE TABLE catalog_generations (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    visible INTEGER NOT NULL DEFAULT 0,
    staged INTEGER,
    staged_epoch INTEGER,
    epoch INTEGER NOT NULL DEFAULT 0,
    next_generation INTEGER NOT NULL DEFAULT 1
) STRICT;
INSERT INTO catalog_generations(id) VALUES (1);
CREATE TABLE anchors (
    generation INTEGER NOT NULL,
    kind TEXT NOT NULL,
    normalized_value TEXT NOT NULL,
    scope TEXT NOT NULL,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('message', 'entry')),
    session TEXT NOT NULL,
    message TEXT NOT NULL,
    message_revision TEXT NOT NULL,
    byte_start INTEGER NOT NULL CHECK (byte_start >= 0),
    byte_end INTEGER NOT NULL CHECK (byte_end > byte_start),
    window_id TEXT NOT NULL,
    PRIMARY KEY (generation, source_kind, session, message, kind, normalized_value,
                 scope, byte_start, byte_end)
) STRICT;
CREATE INDEX anchors_source ON anchors(source_kind, session, message);
CREATE INDEX anchors_reference ON anchors(generation, kind, normalized_value, scope);
CREATE TABLE declared_anchors (
    manifest_path TEXT NOT NULL,
    manifest_revision TEXT NOT NULL CHECK (length(manifest_revision) = 64),
    entity_id TEXT NOT NULL,
    exact_name TEXT NOT NULL,
    scope TEXT NOT NULL,
    PRIMARY KEY (manifest_path, entity_id, scope, exact_name),
    UNIQUE (scope, exact_name)
) STRICT;
CREATE TABLE declared_facts (
    manifest_path TEXT NOT NULL,
    manifest_revision TEXT NOT NULL CHECK (length(manifest_revision) = 64),
    entity_id TEXT NOT NULL,
    scope TEXT NOT NULL,
    slot TEXT NOT NULL,
    value TEXT NOT NULL,
    as_of TEXT NOT NULL,
    PRIMARY KEY (manifest_path, entity_id, scope, slot)
) STRICT;
CREATE TABLE catalog_checkpoints (
    source_kind TEXT NOT NULL,
    session TEXT NOT NULL,
    message TEXT NOT NULL,
    revision TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('complete', 'partial')),
    PRIMARY KEY (source_kind, session, message)
) STRICT;
CREATE TABLE catalog_tombstones (
    source_kind TEXT NOT NULL,
    session TEXT NOT NULL,
    message TEXT NOT NULL,
    PRIMARY KEY (source_kind, session, message)
) STRICT;
CREATE VIEW anchor_sources AS
    SELECT 'message' AS kind, session, message, cast(revision AS TEXT) AS revision,
           text, coalesce((SELECT CASE WHEN project IN ('', 'global') THEN NULL ELSE project END
                  FROM sessions WHERE provider_session = session), 'session:' || session) AS scope
    FROM catalog_messages
    WHERE NOT EXISTS (SELECT 1 FROM forgotten_messages f
                      WHERE f.session = catalog_messages.session
                        AND f.message = catalog_messages.message)
    UNION ALL
    SELECT 'entry', '', id, updated, content,
           CASE WHEN project IN ('', 'global') THEN 'entry:' || id ELSE project END
    FROM entries WHERE status = 'active';

CREATE TRIGGER anchors_message_update AFTER UPDATE ON messages
BEGIN
    DELETE FROM anchors WHERE source_kind = 'message' AND session = old.session AND message =
        old.message;
    UPDATE catalog_checkpoints SET status = 'partial'
        WHERE source_kind = 'message' AND session = old.session AND message = old.message;
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
CREATE TRIGGER anchors_message_delete AFTER DELETE ON messages
BEGIN
    DELETE FROM anchors WHERE source_kind = 'message' AND session = old.session AND message =
        old.message;
    DELETE FROM catalog_checkpoints WHERE source_kind = 'message' AND session = old.session AND
        message = old.message;
    INSERT OR IGNORE INTO catalog_tombstones
        SELECT 'message', old.session, old.message WHERE old.group_only = 0;
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
CREATE TRIGGER anchors_message_insert AFTER INSERT ON messages
BEGIN
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
CREATE TRIGGER anchors_entry_update AFTER UPDATE ON entries
BEGIN
    DELETE FROM anchors WHERE source_kind = 'entry' AND message = old.id;
    UPDATE catalog_checkpoints SET status = 'partial' WHERE source_kind = 'entry' AND message =
        old.id;
    INSERT OR IGNORE INTO catalog_tombstones
        SELECT 'entry', '', old.id WHERE new.status = 'forgotten';
    DELETE FROM catalog_checkpoints WHERE source_kind = 'entry' AND message = old.id AND
        new.status <> 'active';
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
CREATE TRIGGER anchors_entry_delete AFTER DELETE ON entries
BEGIN
    DELETE FROM anchors WHERE source_kind = 'entry' AND message = old.id;
    DELETE FROM catalog_checkpoints WHERE source_kind = 'entry' AND message = old.id;
    INSERT OR IGNORE INTO catalog_tombstones VALUES ('entry', '', old.id);
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
CREATE TRIGGER anchors_entry_insert AFTER INSERT ON entries
BEGIN
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
CREATE TRIGGER anchors_session_update
AFTER UPDATE OF active, forgotten, project, provider_session ON sessions
WHEN old.active IS NOT new.active OR old.forgotten IS NOT new.forgotten
    OR old.project IS NOT new.project OR old.provider_session <> new.provider_session
BEGIN
    DELETE FROM anchors WHERE session = old.provider_session;
    UPDATE catalog_checkpoints SET status = 'partial' WHERE session = old.provider_session;
    DELETE FROM catalog_checkpoints WHERE session = old.provider_session
        AND (new.active = 0 OR new.forgotten IS NOT NULL);
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
CREATE TRIGGER anchors_session_insert AFTER INSERT ON sessions
BEGIN
    DELETE FROM anchors WHERE session = new.provider_session;
    DELETE FROM catalog_checkpoints WHERE session = new.provider_session;
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
CREATE TRIGGER anchors_session_delete AFTER DELETE ON sessions
BEGIN
    DELETE FROM anchors WHERE session = old.provider_session;
    DELETE FROM catalog_checkpoints WHERE session = old.provider_session;
    INSERT OR IGNORE INTO catalog_tombstones
        SELECT 'message', session, message FROM messages WHERE session = old.provider_session;
    UPDATE catalog_generations SET epoch = epoch + 1;
END;
";

/// Append anchors without replaying a fixture's already-installed tables.
pub(super) fn migrate_v27(
    tx: &cw_sqlite::rusqlite::Transaction<'_>,
) -> cw_sqlite::rusqlite::Result<()> {
    let installed: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'catalog_generations')",
        [],
        |row| row.get(0),
    )?;
    if !installed {
        tx.execute_batch(V27)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::driver::sqlite::schema::MIGRATIONS;
    use crate::driver::sqlite::{self, DB_FILE};
    use crate::testing::private_tempdir;

    #[test]
    fn upgrades_v26_without_changing_retained_sources() {
        let directory = private_tempdir();
        let path = directory.path().join(DB_FILE);
        let previous = cw_sqlite::Db::new(&path, &MIGRATIONS[..26]);
        let writer = previous.open_writer().unwrap();
        writer
            .execute_batch(
                "INSERT INTO messages(session, message, role, at, text, sha256, group_only)
             VALUES ('s-1', 'one', 'user', '2026-11-01T10:00:00Z', 'ORB-1',
                     printf('%064d',0), 0);",
            )
            .unwrap();
        drop(writer);
        let writer = sqlite::open_new_writer(directory.path(), sqlite::DEFAULT_LOCK_WAIT).unwrap();
        assert_eq!(writer.version(), 27);
        let retained: String = writer
            .query_row(
                "SELECT text FROM messages WHERE message = 'one'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(retained, "ORB-1");
        let visible: i64 = writer
            .query_row("SELECT visible FROM catalog_generations", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(visible, 0);
    }
}
