//! The saved-place family's step: how far each recorded Claude chat has been
//! read by the hooks that save its typed messages.

/// Version 32: one row for each recorded chat, and the hashed message ids its
/// read has met. Both are rebuilt by reading the transcript again.
/// `IF NOT EXISTS`, so a store set back to an earlier version replays the step.
pub(super) const V32: &str = "
CREATE TABLE IF NOT EXISTS message_places (
    session  TEXT    NOT NULL PRIMARY KEY CHECK (length(session) BETWEEN 1 AND 128),
    reader   INTEGER NOT NULL CHECK (reader >= 1),
    file_id  TEXT    NOT NULL,
    offset   INTEGER NOT NULL CHECK (offset > 0),
    modified TEXT    NOT NULL,
    boundary TEXT    NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS message_seen (
    session   TEXT    NOT NULL CHECK (length(session) BETWEEN 1 AND 128),
    id_hash   TEXT    NOT NULL,
    permitted INTEGER CHECK (permitted IN (0, 1)),
    message   INTEGER NOT NULL CHECK (message IN (0, 1)),
    PRIMARY KEY (session, id_hash)
) STRICT, WITHOUT ROWID;
";

/// The schema version that created `message_places`: a database below it has
/// read no chat this way.
pub(crate) const PLACES_VERSION: u32 = 32;
