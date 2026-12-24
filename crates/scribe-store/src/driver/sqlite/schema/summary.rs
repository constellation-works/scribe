//! The summary family's steps: who summarises each provider's chats, how
//! many calls Scribe's own worker made each day, which provider refused
//! Scribe's sign-in, what the timer's job is written from and how the worker
//! last ended (docs/design/worker/2_design.md §2, §3, §4, §7, §9).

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

/// Version 36: what `scribe summaries on` found on the machine for the
/// worker's runs, and how a provider's worker last ended. `summary_setups`
/// holds the full path of a provider's launcher, `NULL` where none was
/// found. `summary_setup_paths` holds each folder or file a run is told of
/// by an environment variable, by the variable's name: the timer's one job
/// is written from these rows, never from the environment of whoever runs a
/// command, so they are the user's and not one provider's. Neither table
/// holds a value that is not a path. `summary_ends` holds the code of the
/// worker's last end, `NULL` for an end without one, since when ends have
/// had it, and the switch's counter then. `IF NOT EXISTS`, so a store set
/// back to an earlier version replays the step.
pub(super) const V36: &str = "
CREATE TABLE IF NOT EXISTS summary_setups (
    provider TEXT NOT NULL PRIMARY KEY
        CHECK (provider IN ('claude-code', 'codex', 'antigravity')),
    launcher TEXT CHECK (launcher IS NULL OR length(launcher) >= 1),
    recorded TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS summary_setup_paths (
    name TEXT NOT NULL PRIMARY KEY CHECK (length(name) >= 1),
    path TEXT NOT NULL CHECK (length(path) >= 1)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS summary_ends (
    provider TEXT    NOT NULL PRIMARY KEY
        CHECK (provider IN ('claude-code', 'codex', 'antigravity')),
    code     TEXT    CHECK (code IS NULL OR length(code) >= 1),
    since    TEXT    NOT NULL,
    changes  INTEGER NOT NULL CHECK (changes >= 1)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS summary_looks (
    provider TEXT NOT NULL PRIMARY KEY
        CHECK (provider IN ('claude-code', 'codex', 'antigravity')),
    looked   TEXT NOT NULL
) STRICT, WITHOUT ROWID;
";

/// The schema version that created the worker's tables: in a database below
/// it nothing was recorded for a run and no end was kept.
pub(crate) const WORKER_VERSION: u32 = 36;
