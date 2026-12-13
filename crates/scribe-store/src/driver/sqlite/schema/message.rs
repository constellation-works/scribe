//! Message catalog coverage, revision and the derived stemmed index.

use cw_sqlite::rusqlite::{self, Transaction};

pub(crate) const CATALOG_VERSION: u32 = 26;

const V26: &str = "
ALTER TABLE messages ADD COLUMN source_order INTEGER CHECK (source_order >= 0);
ALTER TABLE messages ADD COLUMN revision INTEGER NOT NULL DEFAULT 1 CHECK (revision >= 1);
ALTER TABLE messages ADD COLUMN fidelity TEXT NOT NULL DEFAULT 'stored'
    CHECK (fidelity IN ('stored', 'masked', 'unknown'));
CREATE UNIQUE INDEX messages_source_order ON messages(session, source_order)
    WHERE source_order IS NOT NULL;
CREATE INDEX catalog_messages_unknown_order ON messages(session)
    WHERE source_order IS NULL AND group_only = 0;

ALTER TABLE meta ADD COLUMN message_generation INTEGER NOT NULL DEFAULT 0
    CHECK (message_generation >= 0);

CREATE TABLE message_coverage (
    session TEXT NOT NULL PRIMARY KEY CHECK (length(session) BETWEEN 1 AND 128),
    start INTEGER NOT NULL CHECK (start >= 0),
    end INTEGER NOT NULL CHECK (end > start),
    source_revision TEXT NOT NULL CHECK (length(source_revision) = 64),
    order_unavailable INTEGER NOT NULL CHECK (order_unavailable IN (0, 1)),
    text_unavailable INTEGER NOT NULL CHECK (text_unavailable IN (0, 1))
) STRICT;

CREATE TABLE forgotten_messages (
    session TEXT NOT NULL CHECK (length(session) BETWEEN 1 AND 128),
    message TEXT NOT NULL CHECK (length(message) >= 1),
    PRIMARY KEY (session, message)
) STRICT;

CREATE VIEW catalog_messages AS
    SELECT m.* FROM messages m
    WHERE m.group_only = 0
      AND NOT EXISTS (
          SELECT 1 FROM sessions s WHERE s.provider_session = m.session
            AND (s.forgotten IS NOT NULL OR s.active = 0)
      );

CREATE VIRTUAL TABLE messages_fts_stemmed USING fts5(
    text,
    content = 'catalog_messages',
    content_rowid = 'id',
    tokenize = 'porter unicode61 remove_diacritics 2'
);
INSERT INTO messages_fts_stemmed (messages_fts_stemmed, rank) VALUES ('secure-delete', 1);
INSERT INTO messages_fts_stemmed (messages_fts_stemmed) VALUES ('rebuild');

CREATE TRIGGER catalog_message_ai AFTER INSERT ON messages
WHEN EXISTS (SELECT 1 FROM catalog_messages WHERE id = new.id)
BEGIN
    INSERT INTO messages_fts_stemmed (rowid, text) VALUES (new.id, new.text);
    UPDATE meta SET message_generation = message_generation + 1;
END;
CREATE TRIGGER catalog_message_ad AFTER DELETE ON messages
WHEN old.group_only = 0
BEGIN
    INSERT INTO messages_fts_stemmed (messages_fts_stemmed, rowid, text)
        SELECT 'delete', old.id, old.text WHERE NOT EXISTS (
            SELECT 1 FROM sessions s WHERE s.provider_session = old.session
              AND (s.forgotten IS NOT NULL OR s.active = 0)
        );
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
    INSERT INTO messages_fts_stemmed (messages_fts_stemmed, rowid, text)
        SELECT 'delete', old.id, old.text
        WHERE old.group_only = 0 AND NOT EXISTS (
            SELECT 1 FROM sessions s WHERE s.provider_session = old.session
              AND (s.forgotten IS NOT NULL OR s.active = 0)
        ) AND (new.group_only = 1 OR old.text <> new.text
               OR old.id <> new.id OR old.session <> new.session);
    INSERT INTO messages_fts_stemmed (rowid, text)
        SELECT id, text FROM catalog_messages WHERE id = new.id
          AND (old.group_only = 1 OR old.text <> new.text
               OR old.id <> new.id OR old.session <> new.session);
    DELETE FROM message_coverage
        WHERE session = old.session
          AND (new.group_only = 1 OR old.text <> new.text OR old.fidelity <> new.fidelity);
    UPDATE meta SET message_generation = message_generation + 1;
END;

CREATE TRIGGER catalog_session_ai AFTER INSERT ON sessions
WHEN new.active IS 0 OR new.forgotten IS NOT NULL
BEGIN
    INSERT INTO messages_fts_stemmed (messages_fts_stemmed, rowid, text)
        SELECT 'delete', id, text FROM messages
        WHERE session = new.provider_session AND group_only = 0;
    INSERT INTO messages_fts_stemmed (messages_fts_stemmed) VALUES ('optimize');
    DELETE FROM message_coverage WHERE session = new.provider_session;
    UPDATE meta SET message_generation = message_generation + 1;
END;
CREATE TRIGGER catalog_session_au AFTER UPDATE OF active, forgotten ON sessions
WHEN (old.active IS 0 OR old.forgotten IS NOT NULL) <>
     (new.active IS 0 OR new.forgotten IS NOT NULL)
BEGIN
    INSERT INTO messages_fts_stemmed (messages_fts_stemmed, rowid, text)
        SELECT 'delete', id, text FROM messages
        WHERE session = new.provider_session AND group_only = 0
          AND (new.active IS 0 OR new.forgotten IS NOT NULL);
    INSERT INTO messages_fts_stemmed (rowid, text)
        SELECT id, text FROM catalog_messages WHERE session = new.provider_session;
    INSERT INTO messages_fts_stemmed (messages_fts_stemmed) VALUES ('optimize');
    DELETE FROM message_coverage WHERE session = new.provider_session;
    UPDATE meta SET message_generation = message_generation + 1;
END;
";

/// Version 26: preserve the legacy search surface and index only catalog
/// eligible messages in the new stemmed index. A developer fixture that
/// resets user_version with the catalog still present can replay this step.
pub(super) fn migrate_v26(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let installed = tx.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM pragma_table_info('messages') WHERE name = 'source_order'
         )",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !installed {
        tx.execute_batch(V26)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::CATALOG_VERSION;
    use crate::driver::sqlite::schema::MIGRATIONS;
    use crate::driver::sqlite::{self, DB_FILE};
    use crate::testing::private_tempdir;
    use crate::{MessageListFilter, MessageReadScope, OrderCertainty, Store};

    #[test]
    fn appends_to_v25_and_backfills_only_catalog_eligible_text() {
        let dir = private_tempdir();
        let path = dir.path().join(DB_FILE);
        let previous = cw_sqlite::Db::new(&path, &MIGRATIONS[..25]);
        let writer = previous.open_writer().unwrap();
        writer
            .execute_batch(
                "INSERT INTO messages(session, message, role, at, text, sha256, group_only)
             VALUES
               ('s-1', 'pass', 'user', '2026-11-01T10:00:00Z', 'running', printf('%064d',0), 0),
               ('s-2', 'group', 'user', '2026-11-01T10:00:00Z', 'running', printf('%064d',0), 1);
             INSERT INTO pass_failures(session, code, at)
             VALUES ('s-1', 'model_timeout', '2026-11-01T10:00:00Z');",
            )
            .unwrap();
        assert_eq!(writer.version(), 25);
        drop(writer);

        let store = Store::open(dir.path());
        let snapshot = store.read();
        let messages = snapshot.messages();
        let list = || {
            messages
                .list_messages(
                    &MessageListFilter::default(),
                    &MessageReadScope::Catalog,
                    NonZeroU32::MIN,
                    None,
                )
                .unwrap()
        };
        assert_eq!(list().messages[0].order, OrderCertainty::Uncertain);
        assert_eq!(previous.read().unwrap().version(), 25);
        assert!(matches!(
            messages.search_stemmed(&["runs".to_owned()], &MessageReadScope::Catalog),
            Err(crate::Error::MessageIndexUnavailable)
        ));

        let writer = sqlite::open_new_writer(dir.path(), sqlite::DEFAULT_LOCK_WAIT).unwrap();
        assert_eq!(writer.version(), CATALOG_VERSION);
        assert_eq!(list().messages[0].source_order, None);
        assert_eq!(list().messages[0].revision, 1);
        assert_eq!(
            messages
                .search_stemmed(&["runs".to_owned()], &MessageReadScope::Catalog)
                .unwrap()
                .matches
                .len(),
            1
        );
        assert_eq!(
            messages
                .search(&["running".to_owned()])
                .unwrap()
                .matches
                .len(),
            2
        );
        let failures: i64 = writer
            .query_row("SELECT count(*) FROM pass_failures", [], |row| row.get(0))
            .unwrap();
        assert_eq!(failures, 1);
        writer
            .execute(
                "INSERT INTO messages_fts_stemmed(messages_fts_stemmed, rank)
             VALUES ('integrity-check', 1)",
                [],
            )
            .unwrap();
    }
}
