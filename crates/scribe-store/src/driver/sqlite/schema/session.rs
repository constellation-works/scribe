//! The session family's steps: sessions, segments, links, terms, Codex
//! cursors, rebuild checkpoints and `record_kinds`.

use cw_sqlite::rusqlite::{self, Transaction};

use super::column::add_column;

/// Version 3 (phase 6): sessions, their segments, links and terms, the
/// switch fields `control.json` held, Codex cursors, rebuild checkpoints,
/// and which record kinds have moved in from files.
pub(super) const V3: &str = "
CREATE TABLE sessions (
    id                      INTEGER PRIMARY KEY AUTOINCREMENT,
    provider_session        TEXT    NOT NULL UNIQUE
                                    CHECK (length(provider_session) BETWEEN 1 AND 128),
    has_record              INTEGER NOT NULL CHECK (has_record IN (0, 1)),
    status                  TEXT    CHECK (status IN ('open', 'final')),
    active                  INTEGER CHECK (active IN (0, 1)),
    keep_active             INTEGER CHECK (keep_active IN (0, 1)),
    active_change           TEXT    CHECK (active_change IS NULL OR json_valid(active_change)),
    cataloged_by            TEXT    CHECK (cataloged_by IS NULL OR json_valid(cataloged_by)),
    rebuilt_by              TEXT    CHECK (rebuilt_by IS NULL OR json_valid(rebuilt_by)),
    project                 TEXT,
    topics                  TEXT    CHECK (topics IS NULL OR json_valid(topics)),
    related                 TEXT    CHECK (related IS NULL OR json_valid(related)),
    provider                TEXT,
    host                    TEXT,
    created                 TEXT,
    updated                 TEXT,
    title                   TEXT,
    cwd                     TEXT,
    started                 TEXT,
    on_since                TEXT,
    scribed_through         TEXT,
    passes                  INTEGER CHECK (passes >= 0),
    next_open               INTEGER CHECK (next_open >= 0),
    summary                 TEXT,
    goals                   TEXT,
    next                    TEXT,
    has_switch              INTEGER NOT NULL CHECK (has_switch IN (0, 1)),
    sw_provider             TEXT,
    sw_on                   INTEGER CHECK (sw_on IN (0, 1)),
    sw_since                TEXT,
    sw_due                  INTEGER CHECK (sw_due IN (0, 1)),
    sw_final                INTEGER CHECK (sw_final IN (0, 1)),
    sw_consecutive_failures INTEGER CHECK (sw_consecutive_failures >= 0),
    sw_retry_after          TEXT,
    sw_pending_links        TEXT    CHECK (sw_pending_links IS NULL \
                                    OR json_valid(sw_pending_links)),
    sw_cataloged_by         TEXT    CHECK (sw_cataloged_by IS NULL OR json_valid(sw_cataloged_by)),
    CHECK (has_record = 0 OR (status IS NOT NULL AND active IS NOT NULL
        AND keep_active IS NOT NULL AND project IS NOT NULL AND topics IS NOT NULL
        AND related IS NOT NULL AND provider IS NOT NULL AND host IS NOT NULL
        AND created IS NOT NULL AND updated IS NOT NULL AND title IS NOT NULL
        AND cwd IS NOT NULL AND started IS NOT NULL AND on_since IS NOT NULL
        AND passes IS NOT NULL AND next_open IS NOT NULL AND summary IS NOT NULL
        AND goals IS NOT NULL AND next IS NOT NULL)),
    CHECK (has_switch = 0 OR (sw_provider IS NOT NULL AND sw_on IS NOT NULL
        AND sw_due IS NOT NULL AND sw_final IS NOT NULL
        AND sw_consecutive_failures IS NOT NULL AND sw_pending_links IS NOT NULL))
) STRICT;

CREATE TABLE segments (
    session       INTEGER NOT NULL,
    n             INTEGER NOT NULL CHECK (n >= 1),
    heading       TEXT    NOT NULL CHECK (length(heading) >= 1),
    first_message TEXT,
    last_message  TEXT,
    \"from\"        TEXT    NOT NULL,
    \"to\"          TEXT    NOT NULL,
    state         TEXT    NOT NULL CHECK (state IN ('open', 'sealed')),
    windows       INTEGER NOT NULL CHECK (windows >= 1),
    origin        TEXT    NOT NULL CHECK (origin IN ('pass', 'rebuild', 'catalog', 'upgrade')),
    topics        TEXT    NOT NULL CHECK (json_valid(topics) AND json_type(topics) = 'array'),
    related       TEXT    NOT NULL CHECK (json_valid(related) AND json_type(related) = 'array'),
    text          TEXT    NOT NULL,
    PRIMARY KEY (session, n)
) STRICT;

CREATE TABLE session_links (
    session  INTEGER NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    type     TEXT    NOT NULL CHECK (type IN ('spawned_from', 'continues')),
    target   TEXT    NOT NULL CHECK (length(target) BETWEEN 1 AND 128),
    PRIMARY KEY (session, position)
) STRICT;

CREATE TABLE session_terms (
    session  INTEGER NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    term     TEXT    NOT NULL,
    said     TEXT    NOT NULL,
    message  TEXT    NOT NULL,
    PRIMARY KEY (session, position)
) STRICT;

CREATE TABLE codex_cursors (
    session TEXT NOT NULL PRIMARY KEY CHECK (length(session) BETWEEN 1 AND 128),
    message TEXT NOT NULL CHECK (length(message) >= 1)
) STRICT;

CREATE TABLE rebuild_checkpoints (
    session INTEGER NOT NULL PRIMARY KEY,
    record  TEXT    NOT NULL,
    created TEXT    NOT NULL
) STRICT;

CREATE TABLE record_kinds (
    kind     TEXT NOT NULL PRIMARY KEY CHECK (kind IN ('sessions')),
    moved_at TEXT NOT NULL,
    moved_to TEXT
) STRICT;
";

/// Version 4: when `#scribe forget s-<n>` erased a session (§15.7). The
/// row stays, so its id is never reused; NULL for every other session.
pub(super) const V4: &str = "
ALTER TABLE sessions ADD COLUMN forgotten TEXT;
";

/// Version 8: drop rebuild checkpoints an older build could write after
/// `#scribe forget` (STD-03 R26). No table changes. A forgotten session's
/// checkpoint is plaintext the forget was supposed to delete; checkpoints
/// of sessions that were not forgotten stay. JSONL export omits the same
/// rows even before this step runs.
pub(super) const V8: &str = "
DELETE FROM rebuild_checkpoints
WHERE session IN (SELECT id FROM sessions WHERE forgotten IS NOT NULL);
";

/// Version 10 marks completion of the schema-8 WAL cleanup barrier.
pub(super) const V10: &str = "SELECT 1;";

/// Permit the empty Antigravity start sentinel while preserving existing cursors.
pub(super) const V24: &str = r"
ALTER TABLE codex_cursors RENAME TO codex_cursors_v23;
CREATE TABLE codex_cursors (
    session TEXT NOT NULL PRIMARY KEY CHECK (length(session) BETWEEN 1 AND 128),
    message TEXT NOT NULL
) STRICT;
INSERT INTO codex_cursors SELECT session, message FROM codex_cursors_v23;
DROP TABLE codex_cursors_v23;
";

/// Version 25: the code and time of each switched-on session's latest failed
/// pass, so `session list` and `session show` can say why a session is
/// waiting for its retry. Diagnostic state beside the switch: it is not
/// exported, a later failure replaces it, and it is shown only while the
/// switch counts failures. `IF NOT EXISTS`, so a store set back to an
/// earlier version replays the step.
pub(super) const V25: &str = r"
CREATE TABLE IF NOT EXISTS pass_failures (
    session TEXT NOT NULL PRIMARY KEY CHECK (length(session) BETWEEN 1 AND 128),
    code    TEXT NOT NULL CHECK (length(code) BETWEEN 1 AND 64),
    at      TEXT NOT NULL
) STRICT;
";

/// Version 38: when a pass first found an ended chat unread, and when such
/// a chat stopped waiting for its transcript
/// (docs/design/worker/2_design.md §3). A chat without a row was never
/// found so. Diagnostic state beside the switch: it is not exported, a pass
/// that reads the chat removes it, and forgetting the chat does. `IF NOT
/// EXISTS`, so a store set back to an earlier version replays the step.
pub(super) const V38: &str = "
CREATE TABLE IF NOT EXISTS session_unread (
    session TEXT NOT NULL PRIMARY KEY CHECK (length(session) BETWEEN 1 AND 128),
    since   TEXT NOT NULL,
    ended   TEXT
) STRICT;
";

/// The schema version that created `session_unread`: in a database below it
/// no ended chat was found unread.
pub(crate) const UNREAD_VERSION: u32 = 38;

/// First schema with a project on the catalog switch.
pub(crate) const CATALOG_PROJECT_VERSION: u32 = 42;

/// The project requested for a catalog's first record. Earlier switches
/// have no override and keep using transcript attribution.
pub(super) fn migrate_v42(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    add_column(tx, "sessions", "sw_catalog_project", "TEXT")
}
