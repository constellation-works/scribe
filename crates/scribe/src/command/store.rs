//! `scribe store migrate`: import the archives a file store left into
//! `scribe.db` now (docs/design/0-scribe/2_design.md §15.7, §15.9 phase 8).
//! Every write makes the same import on its own; this verb lets the user
//! choose the moment. An archive import is refused (`migrate_blocked`) while
//! a session is switched on or a rebuild checkpoint waits, and that refuses
//! the whole command. With none of an archive, an unverified now item or an
//! open memory journal pending, the command is refused (`migrate_blocked`)
//! and writes nothing.
//! The `store` app's outcomes as output, `export`'s included.

use clap::{Args, Subcommand};
use scribe_core::ExportFormat;
use scribe_core::app::store::{Command, Outcome, exec};
use scribe_core::composition::Context;

use crate::error::CliError;
use crate::output::{ExportPayload, MigratePayload, Output, Record};

pub(super) const EXAMPLES: &str = "\
Examples:
  scribe store migrate
  scribe store migrate --json";

const MIGRATE_EXAMPLES: &str = "\
Examples:
  scribe store migrate
  scribe store migrate --json | jq .archived";

/// `store` verbs.
#[derive(Debug, Subcommand)]
pub(crate) enum StoreCommand {
    /// Import the file store's archives into scribe.db now, then remove them
    ///
    /// Imports every pre-sqlite-<date>/ and pre-issue-<date>/ directory in the data directory, and
    /// any file an interrupted move left, into scribe.db's archive tables in one transaction that
    /// checks the record count of each kind, then removes the files. Every write makes this import
    /// on its own. Importing archives is refused (migrate_blocked) while a session is switched on
    /// or a rebuild checkpoint waits, and that refuses the whole command. A store whose records
    /// never moved into scribe.db cannot import archives here: migrate it with an earlier scribe
    /// build first.
    ///
    /// Also moves unverified now items to memory history and replaces known user names in their
    /// text, and finishes an open memory journal. With no archive pending, these two memory steps
    /// can run while sessions are switched on. The command is refused (migrate_blocked) when
    /// there is no work pending: no archive to import, no unverified now item and no open memory
    /// journal. It then writes nothing. An open memory journal alone completes and reports zero
    /// legacy now items.
    #[command(after_help = MIGRATE_EXAMPLES)]
    Migrate(MigrateArgs),
}

/// Arguments to `store migrate`: none.
#[derive(Debug, Args)]
pub(crate) struct MigrateArgs {}

/// Run one `store` verb.
pub(super) fn run(command: StoreCommand, ctx: &Context) -> Result<Output, CliError> {
    match command {
        StoreCommand::Migrate(MigrateArgs {}) => {
            let command = Command::Migrate;
            Ok(output(exec(ctx, command)?))
        }
    }
}

/// A `store` outcome as its output: `store migrate`'s records written, and
/// `export`'s directory and counts.
pub(in crate::command) fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Migrated(moved) => {
            let moved = *moved;
            Output::written(
                Record::StoreMigrate(Box::new(MigratePayload {
                    sessions: moved.sessions,
                    switches: moved.switches,
                    cursors: moved.cursors,
                    moved_to: moved.moved_to,
                    entries: moved.entries,
                    claims: moved.claims,
                    tags: moved.tags,
                    marks: moved.marks,
                    pickups: moved.pickups,
                    audit_lines: moved.audit_lines,
                    audit_torn: moved.audit_torn,
                    archives: moved.archives,
                    archived: moved.archived,
                    legacy_now: moved.legacy_now,
                })),
                true,
            )
        }
        Outcome::Exported(written) => {
            let written = *written;
            let exported = written.exported;
            Output::Show {
                record: Record::Export(Box::new(ExportPayload {
                    dir: written.dir.display().to_string(),
                    format: match written.format {
                        ExportFormat::Markdown => "markdown",
                        ExportFormat::Jsonl => "jsonl",
                    },
                    sessions: exported.sessions,
                    entries: exported.entries,
                    claims: exported.claims,
                    audit_lines: exported.audit_lines,
                    files: exported.files,
                    skipped: exported
                        .skipped
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect(),
                })),
            }
        }
    }
}
