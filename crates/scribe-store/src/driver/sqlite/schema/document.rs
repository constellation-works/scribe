//! The document family's steps: entries, claims, agent tags, marks and
//! pickups.

/// Version 5 (phase 7): entries, claims, agent tags, marks, pickups and
/// the audit log, which leave their files; `record_kinds` takes their
/// kinds. A list field is its JSON text; a time its RFC 3339 text.
pub(super) const V5: &str = "
CREATE TABLE entries (
    id                  TEXT    NOT NULL PRIMARY KEY CHECK (length(id) >= 3),
    tag                 TEXT    NOT NULL CHECK (length(tag) >= 1),
    n                   INTEGER NOT NULL CHECK (n >= 1),
    status              TEXT    NOT NULL
                                CHECK (status IN ('active', 'superseded', 'retired', 'forgotten')),
    project             TEXT    NOT NULL,
    topics              TEXT    NOT NULL CHECK (json_valid(topics) AND json_type(topics) = 'array'),
    related             TEXT    NOT NULL CHECK (json_valid(related) \
                                AND json_type(related) = 'array'),
    provider            TEXT    NOT NULL,
    host                TEXT    NOT NULL,
    author              TEXT    NOT NULL CHECK (json_valid(author)),
    updated_by          TEXT    CHECK (updated_by IS NULL OR json_valid(updated_by)),
    created             TEXT    NOT NULL,
    updated             TEXT    NOT NULL,
    inactive_since      TEXT,
    said                TEXT    NOT NULL,
    content_from        TEXT    NOT NULL CHECK (json_valid(content_from)),
    cite                TEXT    CHECK (cite IS NULL OR json_valid(cite)),
    retirement_reason   TEXT,
    superseded_by       TEXT,
    review_after        TEXT,
    quote               TEXT,
    \"window\"            TEXT    CHECK (\"window\" IS NULL OR json_valid(\"window\")),
    evidence            TEXT,
    as_of               TEXT,
    approved_by         TEXT    CHECK (approved_by IS NULL OR json_valid(approved_by)),
    instruction         TEXT    CHECK (instruction IS NULL OR json_valid(instruction)),
    removal_instruction TEXT    CHECK (removal_instruction IS NULL \
                                OR json_valid(removal_instruction)),
    stated_by           TEXT    CHECK (stated_by IS NULL OR json_valid(stated_by)),
    outcome             TEXT    CHECK (outcome IS NULL OR json_valid(outcome)),
    content             TEXT    NOT NULL,
    UNIQUE (tag, n)
) STRICT;

CREATE TABLE claims (
    n              INTEGER NOT NULL PRIMARY KEY CHECK (n >= 1),
    kind           TEXT    NOT NULL CHECK (kind IN ('supersedes', 'stale', 'candidate')),
    older          TEXT    NOT NULL,
    newer          TEXT,
    reason         TEXT    NOT NULL,
    quotes         TEXT    NOT NULL CHECK (json_valid(quotes) AND json_type(quotes) = 'array'),
    state          TEXT    NOT NULL CHECK (state IN ('open', 'approved', 'rejected')),
    opened_at      TEXT    NOT NULL,
    settled_at     TEXT,
    settled_by     TEXT    CHECK (settled_by IS NULL OR json_valid(settled_by)),
    author         TEXT    NOT NULL CHECK (json_valid(author)),
    updated_by     TEXT    CHECK (updated_by IS NULL OR json_valid(updated_by)),
    settled_author TEXT    CHECK (settled_author IS NULL OR json_valid(settled_author)),
    closed_reason  TEXT    CHECK (closed_reason IS NULL
                                  OR closed_reason IN ('tag_retired', 'instructed', 'covered')),
    instruction    TEXT    CHECK (instruction IS NULL OR json_valid(instruction)),
    has_candidate  INTEGER NOT NULL CHECK (has_candidate IN (0, 1)),
    c_tag          TEXT,
    c_role         TEXT    CHECK (c_role IS NULL OR c_role IN ('user', 'assistant')),
    c_quote        TEXT,
    c_context      TEXT,
    c_statement    TEXT,
    c_subject      TEXT,
    c_evidence     TEXT,
    c_cite         TEXT    CHECK (c_cite IS NULL OR json_valid(c_cite)),
    c_project      TEXT,
    c_provider     TEXT,
    c_host         TEXT,
    c_admitted     TEXT    CHECK (c_admitted IS NULL OR json_valid(c_admitted)),
    CHECK (has_candidate = 0 OR (c_tag IS NOT NULL AND c_role IS NOT NULL
        AND c_quote IS NOT NULL AND c_cite IS NOT NULL AND c_project IS NOT NULL
        AND c_provider IS NOT NULL AND c_host IS NOT NULL))
) STRICT;

CREATE TABLE agent_tags (
    name             TEXT    NOT NULL PRIMARY KEY CHECK (length(name) >= 1),
    aliases          TEXT    NOT NULL CHECK (json_valid(aliases) AND json_type(aliases) = 'array'),
    description      TEXT    NOT NULL,
    stale_after_days INTEGER CHECK (stale_after_days IS NULL OR stale_after_days >= 1),
    author           TEXT    NOT NULL CHECK (json_valid(author)),
    updated_by       TEXT    CHECK (updated_by IS NULL OR json_valid(updated_by)),
    created          TEXT    NOT NULL,
    updated          TEXT    NOT NULL
) STRICT;

CREATE TABLE marks (
    position      INTEGER NOT NULL PRIMARY KEY CHECK (position >= 0),
    session       TEXT    NOT NULL CHECK (length(session) BETWEEN 1 AND 128),
    message       TEXT    NOT NULL,
    prompt_sha256 TEXT    NOT NULL,
    marker        INTEGER NOT NULL CHECK (marker >= 0),
    outcome       TEXT    NOT NULL CHECK (outcome IN ('entry', 'none', 'refused', 'pending')),
    entry         TEXT,
    code          TEXT,
    attempts      INTEGER NOT NULL CHECK (attempts >= 0),
    at            TEXT    NOT NULL
) STRICT;

CREATE TABLE pickups (
    position INTEGER NOT NULL PRIMARY KEY CHECK (position >= 0),
    entry    TEXT    NOT NULL,
    author   TEXT    NOT NULL CHECK (json_valid(author)),
    at       TEXT    NOT NULL,
    result   TEXT,
    rejected INTEGER NOT NULL CHECK (rejected IN (0, 1))
) STRICT;

CREATE TABLE audit (
    id                  INTEGER PRIMARY KEY,
    format              INTEGER NOT NULL CHECK (format >= 1),
    at                  TEXT    NOT NULL,
    command             TEXT    NOT NULL,
    status              TEXT    NOT NULL CHECK (status IN ('success', 'failure')),
    target              TEXT,
    error_code          TEXT,
    author              TEXT,
    instruction_session TEXT,
    instruction_message TEXT,
    issue               TEXT    CHECK (issue IS NULL OR json_valid(issue)),
    duration_ms         INTEGER NOT NULL CHECK (duration_ms >= 0),
    spool               TEXT    UNIQUE
) STRICT;

CREATE TABLE record_kinds_v5 (
    kind     TEXT NOT NULL PRIMARY KEY
             CHECK (kind IN ('sessions', 'entries', 'claims', 'agent_tags', 'marks',
                             'pickups', 'audit')),
    moved_at TEXT NOT NULL,
    moved_to TEXT
) STRICT;
INSERT INTO record_kinds_v5 (kind, moved_at, moved_to)
    SELECT kind, moved_at, moved_to FROM record_kinds;
DROP TABLE record_kinds;
ALTER TABLE record_kinds_v5 RENAME TO record_kinds;
";

/// Version 7: optional handoff refresh mode.
pub(super) const V7: &str = "ALTER TABLE entries ADD COLUMN handoff_mode TEXT \
    CHECK (handoff_mode IS NULL OR handoff_mode IN ('continue', 'new'));";

/// Allow withdrawn claims and reserve the ids of erased handoff entries.
pub(super) const V14: &str = "
ALTER TABLE claims RENAME TO claims_v12;
CREATE TABLE claims (
    n              INTEGER NOT NULL PRIMARY KEY CHECK (n >= 1),
    kind           TEXT    NOT NULL CHECK (kind IN ('supersedes', 'stale', 'candidate')),
    older          TEXT    NOT NULL,
    newer          TEXT,
    reason         TEXT    NOT NULL,
    quotes         TEXT    NOT NULL CHECK (json_valid(quotes) AND json_type(quotes) = 'array'),
    state          TEXT    NOT NULL CHECK (state IN ('open', 'approved', 'rejected')),
    opened_at      TEXT    NOT NULL,
    settled_at     TEXT,
    settled_by     TEXT    CHECK (settled_by IS NULL OR json_valid(settled_by)),
    author         TEXT    NOT NULL CHECK (json_valid(author)),
    updated_by     TEXT    CHECK (updated_by IS NULL OR json_valid(updated_by)),
    settled_author TEXT    CHECK (settled_author IS NULL OR json_valid(settled_author)),
    closed_reason  TEXT    CHECK (closed_reason IS NULL
                                  OR closed_reason IN ('tag_retired', \
                                  'instructed', 'covered', 'withdrawn')),
    instruction    TEXT    CHECK (instruction IS NULL OR json_valid(instruction)),
    has_candidate  INTEGER NOT NULL CHECK (has_candidate IN (0, 1)),
    c_tag          TEXT,
    c_role         TEXT    CHECK (c_role IS NULL OR c_role IN ('user', 'assistant')),
    c_quote        TEXT,
    c_context      TEXT,
    c_statement    TEXT,
    c_subject      TEXT,
    c_evidence     TEXT,
    c_cite         TEXT    CHECK (c_cite IS NULL OR json_valid(c_cite)),
    c_project      TEXT,
    c_provider     TEXT,
    c_host         TEXT,
    c_admitted     TEXT    CHECK (c_admitted IS NULL OR json_valid(c_admitted)),
    CHECK (has_candidate = 0 OR (c_tag IS NOT NULL AND c_role IS NOT NULL
        AND c_quote IS NOT NULL AND c_cite IS NOT NULL AND c_project IS NOT NULL
        AND c_provider IS NOT NULL AND c_host IS NOT NULL))
) STRICT;
INSERT INTO claims SELECT * FROM claims_v12;
DROP TABLE claims_v12;

CREATE TABLE IF NOT EXISTS deleted_handoffs (
    id TEXT PRIMARY KEY NOT NULL
) STRICT;
";

/// Version 17 ships typed records and replaces the trial's tag registrations.
pub(super) const V17: &str = "
ALTER TABLE entries ADD COLUMN decision TEXT CHECK (decision IS NULL OR json_valid(decision));
ALTER TABLE entries ADD COLUMN item TEXT CHECK (item IS NULL OR json_valid(item));
DELETE FROM agent_tags WHERE name IN ('decision', 'open-item');
";

/// Version 21 drops the `audit` table: the kit's audit log replaced it.
pub(super) const V21: &str =
    "DROP TABLE IF EXISTS audit; DELETE FROM record_kinds WHERE kind = 'audit';";
