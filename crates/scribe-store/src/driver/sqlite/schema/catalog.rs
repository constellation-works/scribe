//! The anchor index of the removed `scribe context`: V27 to V29 built it, and V33 drops it
//! with the stemmed message index only it read.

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

/// Stores initialized before the scope correction hold a V27 `anchor_sources` view that maps
/// project-less sessions and global entries to one shared scope. Replace the view and drop
/// every derived row built from it (anchors, checkpoints and the visible generation).
/// Messages, entries, sessions, manifest declarations and tombstones are kept.
const V28: &str = "
DROP VIEW IF EXISTS anchor_sources;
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
DELETE FROM anchors;
DELETE FROM catalog_checkpoints;
UPDATE catalog_generations SET visible = 0, staged = NULL, staged_epoch = NULL,
    epoch = epoch + 1;
";

/// V28 spelled the generated scopes `session:<id>` and `entry:<id>`, but a project label may
/// contain a colon, so a project named `entry:e-1` shared a scope with the global entry `e-1`.
/// A label never contains whitespace, so the generated scopes now use a space (`session <id>`,
/// `entry <id>`), which no valid project label can spell. Derived rows are dropped as in V28.
const V29: &str = "
DROP VIEW IF EXISTS anchor_sources;
CREATE VIEW anchor_sources AS
    SELECT 'message' AS kind, session, message, cast(revision AS TEXT) AS revision,
           text, coalesce((SELECT CASE WHEN project IN ('', 'global') THEN NULL ELSE project END
                  FROM sessions WHERE provider_session = session), 'session ' || session) AS scope
    FROM catalog_messages
    WHERE NOT EXISTS (SELECT 1 FROM forgotten_messages f
                      WHERE f.session = catalog_messages.session
                        AND f.message = catalog_messages.message)
    UNION ALL
    SELECT 'entry', '', id, updated, content,
           CASE WHEN project IN ('', 'global') THEN 'entry ' || id ELSE project END
    FROM entries WHERE status = 'active';
DELETE FROM anchors;
DELETE FROM catalog_checkpoints;
UPDATE catalog_generations SET visible = 0, staged = NULL, staged_epoch = NULL,
    epoch = epoch + 1;
";

/// Drop what only `scribe context` read: every row was derived from messages and entries, or
/// copied from a manifest the user keeps. The message triggers stay, without the stemmed index:
/// they retire coverage and advance the generation a listing cursor is bound to.
pub(super) const V33: &str = "
DROP TRIGGER IF EXISTS anchors_message_update;
DROP TRIGGER IF EXISTS anchors_message_delete;
DROP TRIGGER IF EXISTS anchors_message_insert;
DROP TRIGGER IF EXISTS anchors_entry_update;
DROP TRIGGER IF EXISTS anchors_entry_delete;
DROP TRIGGER IF EXISTS anchors_entry_insert;
DROP TRIGGER IF EXISTS anchors_session_update;
DROP TRIGGER IF EXISTS anchors_session_insert;
DROP TRIGGER IF EXISTS anchors_session_delete;
DROP VIEW IF EXISTS anchor_sources;
DROP TABLE IF EXISTS anchors;
DROP TABLE IF EXISTS declared_anchors;
DROP TABLE IF EXISTS declared_facts;
DROP TABLE IF EXISTS catalog_checkpoints;
DROP TABLE IF EXISTS catalog_tombstones;
DROP TABLE IF EXISTS catalog_generations;

DROP TRIGGER IF EXISTS catalog_message_ai;
DROP TRIGGER IF EXISTS catalog_message_ad;
DROP TRIGGER IF EXISTS catalog_message_au;
DROP TRIGGER IF EXISTS catalog_session_ai;
DROP TRIGGER IF EXISTS catalog_session_au;
DROP TABLE IF EXISTS messages_fts_stemmed;

CREATE TRIGGER catalog_message_ai AFTER INSERT ON messages
WHEN EXISTS (SELECT 1 FROM catalog_messages WHERE id = new.id)
BEGIN
    UPDATE meta SET message_generation = message_generation + 1;
END;
CREATE TRIGGER catalog_message_ad AFTER DELETE ON messages
WHEN old.group_only = 0
BEGIN
    DELETE FROM message_coverage WHERE session = old.session;
    UPDATE meta SET message_generation = message_generation + 1;
END;
CREATE TRIGGER catalog_message_au AFTER UPDATE ON messages
WHEN EXISTS (SELECT 1 FROM catalog_messages WHERE id = new.id)
    OR (old.group_only = 0 AND NOT EXISTS (
        SELECT 1 FROM sessions s WHERE s.provider_session = old.session
          AND (s.forgotten IS NOT NULL OR s.active = 0)
    ))
BEGIN
    DELETE FROM message_coverage
        WHERE session = old.session
          AND (new.group_only = 1 OR old.text <> new.text OR old.fidelity <> new.fidelity);
    UPDATE meta SET message_generation = message_generation + 1;
END;
CREATE TRIGGER catalog_session_ai AFTER INSERT ON sessions
WHEN new.active IS 0 OR new.forgotten IS NOT NULL
BEGIN
    DELETE FROM message_coverage WHERE session = new.provider_session;
    UPDATE meta SET message_generation = message_generation + 1;
END;
CREATE TRIGGER catalog_session_au AFTER UPDATE OF active, forgotten ON sessions
WHEN (old.active IS 0 OR old.forgotten IS NOT NULL) <>
     (new.active IS 0 OR new.forgotten IS NOT NULL)
BEGIN
    DELETE FROM message_coverage WHERE session = new.provider_session;
    UPDATE meta SET message_generation = message_generation + 1;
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

/// Recreate the anchor source view with isolated scopes and invalidate derived anchors.
pub(super) fn migrate_v28(
    tx: &cw_sqlite::rusqlite::Transaction<'_>,
) -> cw_sqlite::rusqlite::Result<()> {
    tx.execute_batch(V28)
}

/// Respell the isolated scopes so no valid project label equals one, and invalidate anchors.
pub(super) fn migrate_v29(
    tx: &cw_sqlite::rusqlite::Transaction<'_>,
) -> cw_sqlite::rusqlite::Result<()> {
    tx.execute_batch(V29)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use crate::driver::file;
    use crate::driver::sqlite::schema::MIGRATIONS;
    use crate::driver::sqlite::{self, DB_FILE};
    use crate::fixture::{T0, entry, session};
    use crate::testing::private_tempdir;
    use crate::{MessageListFilter, MessageReadScope, NewMessage, Redactor, Speaker, Store};

    /// Retained tables the removed index was derived from, or that share its triggers.
    const KEPT: [&str; 6] = [
        "messages",
        "entries",
        "sessions",
        "message_coverage",
        "forgotten_messages",
        "groups",
    ];

    fn turn(message: &str, text: &str) -> NewMessage {
        NewMessage {
            session: "s-1".parse().unwrap(),
            message: message.to_owned(),
            role: Speaker::User,
            at: T0,
            source_order: None,
            text: text.to_owned(),
        }
    }

    /// Project the current fixture onto the columns of the V32 destination.
    fn session_columns(conn: &cw_sqlite::rusqlite::Connection) -> String {
        conn.prepare("SELECT * FROM sessions")
            .unwrap()
            .column_names()
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Every row of `table` as one text, in key order.
    fn rows(conn: &cw_sqlite::rusqlite::Connection, table: &str) -> Vec<String> {
        let mut select = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2"))
            .unwrap();
        let columns = select.column_count();
        select
            .query_map([], |row| {
                (0..columns)
                    .map(|column| Ok(format!("{:?}", row.get_ref(column)?)))
                    .collect::<cw_sqlite::rusqlite::Result<Vec<_>>>()
                    .map(|values| values.join("|"))
            })
            .unwrap()
            .collect::<cw_sqlite::rusqlite::Result<_>>()
            .unwrap()
    }

    fn view(store: &Store) -> (String, String) {
        let messages = store.read().messages();
        let listed = messages
            .list_messages(
                &MessageListFilter::default(),
                &MessageReadScope::Catalog,
                NonZeroU32::MAX,
                None,
            )
            .unwrap();
        let found = messages.search(&["orchard".to_owned()]).unwrap();
        (
            format!("{:?}", listed.messages),
            format!("{:?}", found.matches),
        )
    }

    /// A V32 store with a built index: retained rows copied from a populated store.
    fn indexed_v32(root: &std::path::Path) {
        let source = private_tempdir();
        let seeded = Store::open(source.path());
        seeded
            .write(|tx| {
                tx.sessions().put(&session("s-1", T0))?;
                tx.entries().put(&entry("e-1", T0), true)?;
                tx.messages().put(
                    &[turn("one", "The orchard opens."), turn("two", "It closes.")],
                    &Redactor::default(),
                )
            })
            .unwrap();
        drop(seeded);
        let previous = cw_sqlite::Db::new(root.join(DB_FILE), &MIGRATIONS[..32]);
        let writer = previous.open_writer().unwrap();
        // ATTACH refuses a link anywhere in the name it is given, and macOS temp dirs sit
        // under the `/var` link, so name the resolved source directory.
        let source_root = file::resolve_root(source.path()).unwrap().unwrap();
        let columns = session_columns(&writer);
        writer
            .execute_batch(&format!(
                "ATTACH DATABASE '{}' AS source;
                 INSERT INTO sessions SELECT {columns} FROM source.sessions;
                 INSERT INTO entries SELECT * FROM source.entries;
                 INSERT INTO messages SELECT * FROM source.messages;
                 DETACH DATABASE source;
                 INSERT INTO message_coverage VALUES ('s-1', 0, 2, printf('%064d', 0), 0, 0);
                 INSERT INTO forgotten_messages VALUES ('s-1', 'gone');
                 INSERT INTO anchors VALUES
                     (1, 'task', 'ORB-1', 'g', 'message', 's-1', 'one', '1', 0, 5, 'w');
                 INSERT INTO declared_anchors VALUES
                     ('m', printf('%064d', 0), 'orchard', 'Orchard', 'g');
                 UPDATE catalog_generations SET visible = 1, next_generation = 2;",
                source_root.join(DB_FILE).display()
            ))
            .unwrap();
        assert_eq!(writer.version(), 32);
    }

    #[test]
    fn dropping_the_index_keeps_every_retained_row_and_read() {
        let directory = private_tempdir();
        indexed_v32(directory.path());
        let store = Store::open(directory.path());
        // Reads never migrate, so this is what the store answered before.
        let before = view(&store);
        let old = cw_sqlite::Db::new(directory.path().join(DB_FILE), &MIGRATIONS[..32]);
        let mut kept = {
            let read = old.read().unwrap();
            KEPT.map(|table| rows(&read, table))
        };
        // V42 appends the nullable override to every existing session.
        for row in &mut kept[2] {
            row.push_str("|Null");
        }
        assert_eq!(kept[3].len(), 1, "the fixture has coverage");

        let writer = sqlite::open_new_writer(directory.path(), sqlite::DEFAULT_LOCK_WAIT).unwrap();
        assert_eq!(writer.version(), sqlite::schema());
        assert_eq!(KEPT.map(|table| rows(&writer, table)), kept);
        assert_eq!(view(&store), before);
        let left: i64 = writer
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name LIKE '%anchor%'
                    OR name LIKE 'declared%' OR name LIKE '%stemmed%'
                    OR name IN ('catalog_generations', 'catalog_checkpoints',
                                'catalog_tombstones')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }

    /// The rewritten triggers keep what the listing depends on.
    #[test]
    fn message_and_session_changes_still_retire_coverage_and_cursors() {
        for (change, covered) in [
            (
                "INSERT INTO messages(session, message, role, at, text, sha256, group_only)
                 VALUES ('s-1', 'new', 'user', '2026-11-01T10:00:00Z', 'x', printf('%064d',0), 0)",
                true,
            ),
            (
                "UPDATE messages SET text = 'Edited.' WHERE message = 'one'",
                false,
            ),
            ("DELETE FROM messages WHERE message = 'two'", false),
            ("UPDATE sessions SET active = 0", false),
        ] {
            let directory = private_tempdir();
            indexed_v32(directory.path());
            let writer =
                sqlite::open_new_writer(directory.path(), sqlite::DEFAULT_LOCK_WAIT).unwrap();
            let store = Store::open(directory.path());
            let stamp = || store.read().messages().catalog_stamp().unwrap();
            let before = stamp();
            writer.execute_batch(change).unwrap();
            assert_ne!(stamp(), before, "{change}");
            assert_eq!(
                rows(&writer, "message_coverage").len(),
                usize::from(covered),
                "{change}"
            );
        }
    }
}
