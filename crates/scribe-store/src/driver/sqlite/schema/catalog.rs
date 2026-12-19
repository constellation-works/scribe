//! Additive V27 anchor storage, generations and transactional invalidation, the V28 scope
//! correction for stores that already hold V27, and the V29 isolated-scope spelling.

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
    use std::collections::BTreeMap;
    use std::path::Path;

    use crate::catalog::{AnchorKey, AnchorSpan, CatalogPassage};
    use crate::driver::sqlite::schema::MIGRATIONS;
    use crate::driver::sqlite::{self, DB_FILE, db_error};
    use crate::fixture::{T0, entry, session};
    use crate::record::Project;
    use crate::testing::private_tempdir;
    use crate::{NewMessage, Redactor, Speaker, Store};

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
        assert_eq!(writer.version(), sqlite::schema());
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

    /// A V27 store initialized before the scope correction: the shared-scope view, retained
    /// records copied from a populated store, and anchors derived through that view.
    fn legacy_v27(source: &Path) -> String {
        format!(
            "DROP VIEW anchor_sources;
CREATE VIEW anchor_sources AS
    SELECT 'message' AS kind, session, message, cast(revision AS TEXT) AS revision,
           text, coalesce((SELECT nullif(project, '') FROM sessions
                  WHERE provider_session = session), 'session:' || session) AS scope
    FROM catalog_messages
    WHERE NOT EXISTS (SELECT 1 FROM forgotten_messages f
                      WHERE f.session = catalog_messages.session
                        AND f.message = catalog_messages.message)
    UNION ALL
    SELECT 'entry', '', id, updated, content, project FROM entries
    WHERE status = 'active';
ATTACH DATABASE '{}' AS source;
INSERT INTO sessions SELECT * FROM source.sessions;
INSERT INTO entries SELECT * FROM source.entries;
INSERT INTO messages SELECT * FROM source.messages;
DETACH DATABASE source;
INSERT INTO anchors VALUES (1, 'task', 'ORB-1', 'global', 'message', 's-1', 'one', '1', 0, 5, 'w');
INSERT INTO anchors VALUES (1, 'task', 'ORB-2', 'global', 'entry', '', 'e-1', 'x', 0, 5, 'w');
INSERT INTO catalog_checkpoints VALUES ('message', 's-1', 'one', '1', 'complete');
UPDATE catalog_generations SET visible = 1, next_generation = 2;",
            source.display()
        )
    }

    fn scopes(store: &Store) -> BTreeMap<String, String> {
        store
            .read()
            .catalog()
            .inventory()
            .unwrap()
            .sources
            .into_iter()
            .map(|source| (source.id, source.scope))
            .collect()
    }

    fn rebuild(store: &Store) -> Vec<(String, String)> {
        let inventory = store.read().catalog().inventory().unwrap();
        let passages = inventory
            .sources
            .iter()
            .map(|source| CatalogPassage {
                source: source.clone(),
                window_id: "w".to_owned(),
                anchors: vec![AnchorSpan {
                    key: AnchorKey {
                        kind: "task".to_owned(),
                        value: source.text.clone(),
                        scope: source.scope.clone(),
                    },
                    start: 0,
                    end: source.text.len(),
                }],
            })
            .collect::<Vec<_>>();
        let generation = store
            .write(|tx| tx.catalog().stage(&inventory, &passages))
            .unwrap()
            .unwrap();
        assert!(store.write(|tx| tx.catalog().publish(generation)).unwrap());
        let mut anchors = store
            .read()
            .catalog()
            .anchors()
            .unwrap()
            .into_iter()
            .map(|anchor| (anchor.message, anchor.span.key.scope))
            .collect::<Vec<_>>();
        anchors.sort();
        anchors
    }

    fn populate(store: &Store) {
        let mut recorded = session("s-1", T0);
        recorded.project = Project::sanitized("");
        let mut global = entry("e-1", T0);
        global.project = Project::sanitized("");
        global.content = "ORB-2".to_owned();
        let mut local = entry("e-2", T0);
        local.content = "ORB-3".to_owned();
        store
            .write(|tx| {
                tx.sessions().put(&recorded)?;
                tx.entries().put(&global, true)?;
                tx.entries().put(&local, true)?;
                tx.messages().put(
                    &[NewMessage {
                        session: "s-1".parse().unwrap(),
                        message: "one".to_owned(),
                        role: Speaker::User,
                        at: T0,
                        source_order: None,
                        text: "ORB-1".to_owned(),
                    }],
                    &Redactor::default(),
                )
            })
            .unwrap();
    }

    fn count(store: &Store, table: &str) -> i64 {
        store
            .with_conn(|conn, path| {
                conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .map_err(|error| db_error("count fixture rows in", path, error))
            })
            .unwrap()
    }

    #[test]
    fn upgrades_v27_with_the_shared_scope_view_to_isolated_scopes() {
        let fresh_directory = private_tempdir();
        let fresh = Store::open(fresh_directory.path());
        populate(&fresh);
        let expected = rebuild(&fresh);
        assert_eq!(scopes(&fresh)["one"], "session s-1");
        assert_eq!(scopes(&fresh)["e-1"], "entry e-1");

        // A store from the preceding build: V27 with the shared-scope view and anchors
        // derived through it.
        let source = private_tempdir();
        {
            let seeded = Store::open(source.path());
            populate(&seeded);
        }
        let directory = private_tempdir();
        {
            let previous = cw_sqlite::Db::new(directory.path().join(DB_FILE), &MIGRATIONS[..27]);
            let writer = previous.open_writer().unwrap();
            // ATTACH refuses a link anywhere in the name it is given (the connection
            // opens with SQLITE_OPEN_NOFOLLOW), and macOS temp dirs sit under the
            // `/var` link, so name the resolved source directory.
            let source_root = crate::driver::file::resolve_root(source.path())
                .unwrap()
                .unwrap();
            writer
                .execute_batch(&legacy_v27(&source_root.join(DB_FILE)))
                .unwrap();
            assert_eq!(writer.version(), 27);
            let shared: i64 = writer
                .query_row(
                    "SELECT count(*) FROM anchor_sources WHERE scope = 'global'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(shared, 2);
        }
        let store = Store::open(directory.path());
        assert_eq!(count(&store, "anchors"), 0);
        assert_eq!(count(&store, "catalog_checkpoints"), 0);
        assert_eq!(store.read().catalog().generation().unwrap(), None);
        assert_eq!(count(&store, "messages"), 1);
        assert_eq!(count(&store, "entries"), 2);
        assert_eq!(scopes(&store), scopes(&fresh));
        assert_eq!(rebuild(&store), expected);
    }
}
