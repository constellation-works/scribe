//! The memory family's steps: the journal, the cited messages, the pass's
//! signals and the history reason.

use cw_sqlite::rusqlite::{self, Transaction};

/// Version 2 (phase 5): the memory journal of §15.6, the messages each
/// memory item cites (so a forget deletes them, §15.7), and the pass's
/// signal per window.
pub(super) const V2: &str = "
CREATE TABLE memory_journal (
    id       INTEGER PRIMARY KEY,
    created  TEXT    NOT NULL,
    ops      TEXT    NOT NULL CHECK (json_valid(ops) AND json_type(ops) = 'array'),
    done     INTEGER NOT NULL DEFAULT 0 CHECK (done IN (0, 1)),
    revision INTEGER REFERENCES profile_revisions (n)
) STRICT;
CREATE INDEX memory_journal_open ON memory_journal (done) WHERE done = 0;

CREATE TABLE memory_messages (
    item    TEXT NOT NULL CHECK (length(item) >= 1),
    session TEXT NOT NULL CHECK (length(session) BETWEEN 1 AND 128),
    message TEXT NOT NULL CHECK (length(message) >= 1),
    PRIMARY KEY (item, session, message)
) STRICT;

CREATE TABLE pass_signals (
    session TEXT    NOT NULL CHECK (length(session) BETWEEN 1 AND 128),
    through TEXT    NOT NULL CHECK (length(through) >= 1),
    signal  INTEGER NOT NULL CHECK (signal BETWEEN 0 AND 3),
    PRIMARY KEY (session, through)
) STRICT;
";

/// Add the history reason used by format 33. A database whose version
/// was reset can already have the column.
pub(super) fn migrate_v22(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let has_reason = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('memory_history') WHERE name = 'reason')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_reason {
        tx.execute_batch(
            "ALTER TABLE memory_history ADD COLUMN reason TEXT CHECK (length(reason) >= 1);",
        )?;
    }
    Ok(())
}
