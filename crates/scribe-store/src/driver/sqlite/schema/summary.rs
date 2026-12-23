//! The summary family's step: who summarises each provider's chats, and how
//! many calls Scribe's own worker made each day
//! (docs/design/worker/2_design.md §3, §9).

/// Version 33: one row for each provider whose switch was ever set, and one
/// for each UTC day on which the worker made a call. A provider without a
/// row was never set. `IF NOT EXISTS`, so a store set back to an earlier
/// version replays the step.
pub(super) const V33: &str = "
CREATE TABLE IF NOT EXISTS summary_switches (
    provider TEXT    NOT NULL PRIMARY KEY
        CHECK (provider IN ('claude-code', 'codex', 'antigravity')),
    state    TEXT    NOT NULL CHECK (state IN ('on', 'off')),
    changes  INTEGER NOT NULL CHECK (changes >= 1),
    changed  TEXT    NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS summary_calls (
    day   TEXT    NOT NULL PRIMARY KEY CHECK (length(day) = 10),
    calls INTEGER NOT NULL CHECK (calls >= 1)
) STRICT, WITHOUT ROWID;
";

/// The schema version that created `summary_switches`: in a database below
/// it no switch was ever set and no call was counted.
pub(crate) const SUMMARIES_VERSION: u32 = 33;
