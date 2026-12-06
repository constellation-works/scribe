//! The archive family's steps: the pending archive forgets, the issue
//! erasure guard and the archive tables.

/// Version 6: durable post-commit archive-erasure obligations for forgotten
/// entries (STD-03 R8–R9). Holds only the entry id, a per-obligation salt
/// and salted SHA-256 digests (`{len, sha256}`) of erased texts — never the
/// entry's cleartext — so a restarted write after a crash finishes cleaning
/// `pre-sqlite-*` archives without keeping the forgotten text in cleartext.
pub(super) const V6: &str = "
CREATE TABLE pending_archive_forgets (
    id      INTEGER PRIMARY KEY,
    entry   TEXT    NOT NULL CHECK (length(entry) >= 3),
    salt    TEXT    NOT NULL CHECK (length(salt) = 64),
    digests TEXT    NOT NULL CHECK (json_valid(digests) AND json_type(digests) = 'array'),
    created TEXT    NOT NULL
) STRICT;
";

/// Protect legacy issue erasure obligations from older writers. They can
/// read the digest rows but would discard them without erasing pre-issue
/// sources. No table shape changes.
pub(super) const V16: &str = "SELECT 1;";

/// Version 20 (phase 8): `archives`, one row per imported directory, and
/// `archive_records`, one row per archived file (one per line of an
/// `audit.jsonl`). The record is JSON: a Markdown file as
/// `{"front": {...}, "body": "..."}`, a JSON document or an audit line as
/// itself, and anything else as `{"text": "..."}` (or `{"hex": "..."}` for
/// bytes that are not UTF-8). `IF NOT EXISTS`, so a step replayed on a
/// database an older build set back finds its tables kept.
pub(super) const V20: &str = "
CREATE TABLE IF NOT EXISTS archives (
    name     TEXT    PRIMARY KEY NOT NULL
             CHECK (name GLOB 'pre-sqlite-*' OR name GLOB 'pre-issue-*'),
    imported TEXT    NOT NULL,
    files    INTEGER NOT NULL CHECK (files >= 0)
) STRICT;

CREATE TABLE IF NOT EXISTS archive_records (
    id      INTEGER PRIMARY KEY,
    archive TEXT    NOT NULL,
    path    TEXT    NOT NULL CHECK (length(path) >= 1),
    line    INTEGER NOT NULL CHECK (line >= 0),
    kind    TEXT    NOT NULL CHECK (kind IN ('session', 'checkpoint', 'entry', 'issue',
                'claims', 'control', 'tags', 'marks', 'pickups', 'audit', 'other')),
    record  TEXT    NOT NULL CHECK (json_valid(record)),
    UNIQUE (archive, path, line)
) STRICT;

CREATE INDEX IF NOT EXISTS archive_records_kind ON archive_records (kind);
";
