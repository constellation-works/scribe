//! The schema of `scribe.db`: [`MIGRATIONS`], the one ordered list of steps,
//! and each step in the file of the table family it creates or alters
//! (docs/design/0-scribe/specs/store-layout.md, "Schema steps"). A statement that
//! changes the schema appears only here (scripts/check-dependency-direction.sh).

mod archive;
mod documents;
pub(crate) mod groups;
mod memory;
mod meta;
mod sessions;

use cw_sqlite::Step;

use archive::{V6, V16};
use documents::{V5, V7, V17};
use groups::V13;
use memory::V2;
use meta::migrate_v1;
use sessions::{V3, V4, V8, V10};

/// The schema, one step per `user_version`: step `n` (1-based) moves the
/// database from version `n - 1` to `n`. Append only; never edit a shipped
/// step.
pub(super) const MIGRATIONS: &[Step] = &[
    Step::function(migrate_v1),
    Step::sql(V2),
    Step::sql(V3),
    Step::sql(V4),
    Step::sql(V5),
    Step::sql(V6),
    Step::sql(V7),
    Step::sql(V8),
    // Versions 8 and 9 may have committed the deletion in V8 without
    // finishing its physical WAL cleanup. Checkpoint outside the transaction
    // before advancing past either version; V10 is the durable completion marker.
    Step::sql(groups::V9).checkpoint_truncate_before(),
    Step::sql(V10).checkpoint_truncate_before(),
    Step::sql(groups::V11),
    Step::sql(groups::V12),
    Step::sql(V13),
    Step::sql(documents::V14),
    Step::sql(groups::V15),
    Step::sql(V16),
    Step::sql(V17),
    Step::sql(groups::V18),
    Step::sql(groups::V19),
    Step::sql(archive::V20),
    Step::sql(documents::V21),
    Step::function(memory::migrate_v22),
    Step::function(meta::migrate_v23),
];
