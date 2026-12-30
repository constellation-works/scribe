//! The schema of `scribe.db`: [`MIGRATIONS`], the one ordered list of steps,
//! and each step in the file of the table family it creates or alters
//! (docs/design/0-scribe/specs/store-layout.md, "Schema steps"). A statement that
//! changes the schema appears only here (scripts/check-dependency-direction.sh).

mod archive;
mod catalog;
mod column;
mod document;
pub(crate) mod group;
mod init_target;
mod memory;
mod message;
mod meta;
mod place;
mod session;
mod summary;

use cw_sqlite::Step;

use archive::{V6, V16};
use document::{V5, V7, V17};
use group::V13;
use memory::V2;
use message::migrate_v26;
use meta::migrate_v1;
use session::{V3, V4, V8, V10, V25};

pub(crate) use group::{ENDED_VERSION, LINKED_CLOSE_VERSION};
pub(crate) use init_target::INIT_TARGETS_VERSION;
pub(crate) use message::CATALOG_VERSION;
pub(crate) use place::PLACES_VERSION;
pub(crate) use session::{CATALOG_PROJECT_VERSION, UNREAD_VERSION};
pub(crate) use summary::{
    PROFILE_VERSION, QUESTIONS_VERSION, REFUSALS_VERSION, SUMMARIES_VERSION, WORKER_VERSION,
};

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
    Step::sql(group::V9).checkpoint_truncate_before(),
    Step::sql(V10).checkpoint_truncate_before(),
    Step::sql(group::V11),
    Step::sql(group::V12),
    Step::sql(V13),
    Step::sql(document::V14),
    Step::sql(group::V15),
    Step::sql(V16),
    Step::sql(V17),
    Step::sql(group::V18),
    Step::sql(group::V19),
    Step::sql(archive::V20),
    Step::sql(document::V21),
    Step::function(memory::migrate_v22),
    Step::function(meta::migrate_v23),
    Step::sql(session::V24),
    Step::sql(V25),
    Step::function(migrate_v26),
    Step::function(catalog::migrate_v27),
    Step::function(catalog::migrate_v28),
    Step::function(catalog::migrate_v29),
    Step::function(meta::migrate_v30),
    Step::sql(init_target::V31),
    Step::sql(place::V32),
    Step::sql(catalog::V33),
    Step::sql(summary::V34),
    Step::sql(summary::V35),
    Step::sql(summary::V36),
    Step::sql(summary::V37),
    Step::sql(session::V38),
    Step::sql(summary::V39),
    Step::function(group::migrate_v40),
    Step::function(group::migrate_v41),
    Step::function(session::migrate_v42),
];
