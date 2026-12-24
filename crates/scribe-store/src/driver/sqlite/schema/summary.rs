//! The summary family's steps: who summarises each provider's chats, how
//! many calls Scribe's own worker made each day, and which provider refused
//! Scribe's sign-in (docs/design/worker/2_design.md §3, §4, §9).

/// Version 34: one row for each provider whose switch was ever set, and one
/// for each UTC day on which the worker made a call. A provider without a
/// row was never set. `IF NOT EXISTS`, so a store set back to an earlier
/// version replays the step.
pub(super) const V34: &str = "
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
pub(crate) const SUMMARIES_VERSION: u32 = 34;

/// Version 35: one row for a provider that refused Scribe's sign-in. `file`
/// names the sign-in file that was refused by where and when it was written,
/// never by anything in it: the provider is paused while that same file is
/// in place. `IF NOT EXISTS`, so a store set back to an earlier version
/// replays the step.
pub(super) const V35: &str = "
CREATE TABLE IF NOT EXISTS summary_refusals (
    provider TEXT NOT NULL PRIMARY KEY
        CHECK (provider IN ('claude-code', 'codex', 'antigravity')),
    refused  TEXT NOT NULL,
    file     TEXT NOT NULL CHECK (length(file) >= 1)
) STRICT, WITHOUT ROWID;
";

/// The schema version that created `summary_refusals`: in a database below
/// it no sign-in was ever refused.
pub(crate) const REFUSALS_VERSION: u32 = 35;
