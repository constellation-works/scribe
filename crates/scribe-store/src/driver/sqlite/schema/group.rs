//! The group family's steps: groups, seats, members, their summaries and
//! slugs, ancestry checks and Claude capture.

use cw_sqlite::rusqlite::{self, Transaction};

pub(crate) const V9: &str = "
CREATE TABLE groups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    kind TEXT NOT NULL CHECK (length(trim(kind)) > 0),
    project TEXT NOT NULL,
    opened TEXT NOT NULL,
    closed TEXT,
    opener TEXT NOT NULL CHECK (length(opener) BETWEEN 1 AND 128),
    related TEXT NOT NULL CHECK (json_valid(related) AND json_type(related) = 'array')
) STRICT;
CREATE TABLE group_seats (
    group_id INTEGER NOT NULL REFERENCES groups(id),
    name TEXT NOT NULL,
    role TEXT NOT NULL,
    PRIMARY KEY (group_id, name)
) STRICT;
CREATE TABLE group_members (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    group_id INTEGER NOT NULL,
    seat TEXT NOT NULL,
    session TEXT NOT NULL UNIQUE CHECK (length(session) BETWEEN 1 AND 128),
    author TEXT NOT NULL,
    FOREIGN KEY (group_id, seat) REFERENCES group_seats(group_id, name)
) STRICT;
CREATE INDEX group_chain ON group_members(group_id, seat, position);
";

pub(super) const V11: &str = "
ALTER TABLE groups ADD COLUMN summary TEXT;
ALTER TABLE group_members ADD COLUMN joined TEXT;
ALTER TABLE group_members ADD COLUMN turn_cursor TEXT;
UPDATE group_members SET joined = strftime('%Y-%m-%dT%H:%M:%fZ', 'now');
ALTER TABLE messages ADD COLUMN group_only INTEGER NOT NULL DEFAULT 0 CHECK (group_only IN (0, 1));
CREATE TRIGGER messages_clear_group_summary AFTER DELETE ON messages
BEGIN
    UPDATE groups SET summary = NULL
    WHERE summary IS NOT NULL \
    AND id = (SELECT group_id FROM group_members WHERE session = old.session);
END;
CREATE TRIGGER handoffs_clear_group_summary AFTER UPDATE OF status ON entries
WHEN old.tag = 'handoff' AND old.status <> 'forgotten' AND new.status = 'forgotten'
BEGIN
    UPDATE groups SET summary = NULL WHERE summary IS NOT NULL AND id IN (
        SELECT gm.group_id FROM group_members gm JOIN json_each(old.related) r
        ON r.value = 'session:' || gm.session
    );
END;
";

pub(super) const V12: &str = "
ALTER TABLE groups ADD COLUMN slug TEXT;
CREATE UNIQUE INDEX group_open_slug ON groups(slug) WHERE slug IS NOT NULL AND closed IS NULL;
";

/// Pending first-prompt ancestry checks for starts before transcript creation.
pub(super) const V13: &str =
    "CREATE TABLE deferred_ancestry (session TEXT PRIMARY KEY NOT NULL) STRICT;";

pub(super) const V15: &str = "
CREATE TABLE group_claude_progress (
    position INTEGER PRIMARY KEY REFERENCES group_members(position) ON DELETE CASCADE,
    file_id TEXT NOT NULL,
    offset INTEGER NOT NULL CHECK (offset > 0),
    modified TEXT NOT NULL,
    boundary TEXT NOT NULL
) STRICT;
CREATE TABLE group_claude_seen (
    position INTEGER NOT NULL REFERENCES group_claude_progress(position) ON DELETE CASCADE,
    id_hash TEXT NOT NULL,
    permitted INTEGER CHECK (permitted IN (0, 1)),
    message INTEGER NOT NULL CHECK (message IN (0, 1)),
    PRIMARY KEY (position, id_hash)
) STRICT, WITHOUT ROWID;
";

/// Version 18 marks a holder whose seat was restored after a displacement, so
/// an explicit backfill keeps its restarted consent window.
pub(crate) const V18: &str = "
ALTER TABLE group_members ADD COLUMN restarted INTEGER NOT NULL DEFAULT 0 \
CHECK (restarted IN (0, 1));
";

/// Version 19 repairs the version 18 default. A holder restored before its
/// store reached version 18 has a reset `joined` but `restarted = 0`, and the
/// rows cannot be told apart from a holder that never was displaced. Mark
/// conservatively: a seat holder with a vanished `position` after its own was
/// possibly restored, since `AUTOINCREMENT` never reuses a position and the
/// departed displacer's row is gone. A holder with no such gap cannot have
/// been restored, because its displacer's row would still hold a later
/// position. A false positive only narrows an explicit backfill to turns
/// dated since `joined`; a miss would store a turn typed during displacement.
pub(crate) const V19: &str = "
UPDATE group_members SET restarted = 1
WHERE position IN (
    SELECT ranked.position
    FROM (
        SELECT position, COUNT(*) OVER (
            ORDER BY position ROWS BETWEEN 1 FOLLOWING AND UNBOUNDED FOLLOWING
        ) AS later_count
        FROM group_members
    ) ranked
    JOIN group_members holder ON holder.position = ranked.position
    WHERE holder.position = (
        SELECT MAX(m2.position) FROM group_members m2
        WHERE m2.group_id = holder.group_id AND m2.seat = holder.seat
    )
    AND ranked.later_count
        < COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'group_members'), 0) \
          - ranked.position
);
";

/// The schema version that added `group_members.ended`: in a database below
/// it a member stops capturing only while a later row stands in its chain.
pub(crate) const ENDED_VERSION: u32 = 40;

/// The schema version that added `groups.formation_handoff` and
/// `group_members.cleared`.
pub(crate) const LINKED_CLOSE_VERSION: u32 = 41;

/// Restore the schema-10 shape before exercising migrations from an older version.
#[cfg(any(test, feature = "test-support"))]
pub const REMOVE_GROUP_CAPTURE_SCHEMA: &str = "
DROP TRIGGER catalog_session_au;
DROP TRIGGER catalog_session_ai;
DROP TRIGGER catalog_message_au;
DROP TRIGGER catalog_message_ad;
DROP TRIGGER catalog_message_ai;
DROP VIEW catalog_messages;
DROP INDEX catalog_messages_unknown_order;
DROP INDEX messages_source_order;
DROP TABLE message_coverage;
DROP TABLE forgotten_messages;
ALTER TABLE meta DROP COLUMN message_generation;
ALTER TABLE messages DROP COLUMN fidelity;
ALTER TABLE messages DROP COLUMN revision;
ALTER TABLE messages DROP COLUMN source_order;
DROP TABLE group_claude_seen;
DROP TABLE group_claude_progress;
DROP TABLE deferred_ancestry;
DROP INDEX group_open_slug;
ALTER TABLE groups DROP COLUMN slug;
DROP TRIGGER handoffs_clear_group_summary;
DROP TRIGGER messages_clear_group_summary;
ALTER TABLE messages DROP COLUMN group_only;
ALTER TABLE groups DROP COLUMN formation_handoff;
ALTER TABLE group_members DROP COLUMN cleared;
ALTER TABLE group_members DROP COLUMN ended;
ALTER TABLE group_members DROP COLUMN restarted;
ALTER TABLE group_members DROP COLUMN turn_cursor;
ALTER TABLE group_members DROP COLUMN joined;
ALTER TABLE groups DROP COLUMN summary;
";

/// Version 40: when a member's capture ended because its session was
/// continued by another (docs/design/0-scribe/specs/session-labels.md §3).
/// Rows from an older build keep a null: a later row in the chain says it for
/// them. A replay after a schema-version reset keeps the column.
pub(super) fn migrate_v40(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    add_column(tx, "group_members", "ended", "TEXT")
}

/// Version 41: the Formation handoff a linked close recorded, and whether a
/// member's session was proved to continue the row before it after a clear
/// (docs/design/0-scribe/specs/session-labels.md §2 and §3). An older build
/// kept no difference between a clear and `join --replace`, so its rows keep
/// 0, and no old group gets a reference.
pub(super) fn migrate_v41(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    add_column(tx, "groups", "formation_handoff", "TEXT")?;
    add_column(
        tx,
        "group_members",
        "cleared",
        "INTEGER NOT NULL DEFAULT 0 CHECK (cleared IN (0, 1))",
    )
}

/// Add a column unless a replay after a schema-version reset finds it there.
fn add_column(tx: &Transaction<'_>, table: &str, name: &str, kind: &str) -> rusqlite::Result<()> {
    let exists = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, name],
        |row| row.get::<_, bool>(0),
    )?;
    if !exists {
        tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {kind};"))?;
    }
    Ok(())
}
