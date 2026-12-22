//! The init-target family's step: `init_targets`, the projects `scribe init`
//! set up through this store's root.

/// Version 31: one row for each provider and project directory `scribe init`
/// scaffolded through this root, which `scribe update` converges. `target`
/// holds the canonical directory's path bytes, compared exactly.
pub(super) const V31: &str = "
CREATE TABLE IF NOT EXISTS init_targets (
    provider TEXT NOT NULL CHECK (provider IN ('claude-code', 'codex', 'antigravity')),
    target   BLOB NOT NULL CHECK (length(target) >= 1),
    PRIMARY KEY (provider, target)
) STRICT;
";

/// The schema version that created `init_targets`: a database below it has
/// recorded no project.
pub(crate) const INIT_TARGETS_VERSION: u32 = 31;
