//! `scribe session catalog`: switch a never-switched session on by name;
//! its windows run as the `scribe-session-catalog` Orbit job
//! (docs/design/0-scribe/2_design.md §5.8, §19.3.3).
//!
//! A session that already has a record or a `/scribe on` switch is refused
//! `session_cataloged`, unless its catalog switch is still on and due; that
//! catalog resumes even when a partial record exists. One `#scribe forget`
//! erased is refused `session_forgotten` first. A catalog that failed stays
//! due, and running the job again resumes it without resetting `since` or
//! `cataloged_by`.
//! The transcript's age is its last message, not the file's mtime: a day
//! old, the last window marks the record final and the switch off; newer,
//! the switch stays on and due. The CLI switch writes no entries; its
//! windows can save entries through a configured write catcher.
//!
//! Who cataloged it is a channel, like every `author`. The CLI records
//! `kind: agent` under the caller's `--author` and refuses the reserved
//! names (`user`, its pre-format-23 spelling `daniel`, `scribe`,
//! `consistency`, `session-pass` and `tag-retired`, the set
//! `AuthorName::is_reserved` names) `reserved_author`, with or without a
//! terminal: the user catalogs by typing `/scribe catalog <id>` in their
//! prompt, which the hook turns into a catalog switch with
//! `cataloged_by: {kind: user}` ([`begin`]); the job, or the next
//! `session pass`, then runs its windows and keeps that attribution
//! (4_decisions.md "The user writes only through their typed prompt").

use clap::Args;
#[cfg(test)]
use scribe_core::Author;
#[cfg(test)]
use scribe_core::app::session as app;
use scribe_core::app::session::{CatalogInput, Command, exec};
use scribe_core::composition::Context;
use scribe_core::{AuthorName, Project, SessionId};

use super::passed;
use crate::error::CliError;
use crate::output::Output;

/// A catalog begun: its switch, whether this run wrote it, and the bytes.
#[cfg(test)]
pub(in crate::command) use scribe_core::app::session::Begun;

pub(super) const EXAMPLES: &str = "\
Switches one past session on with cataloged_by and names who runs every
window: while the provider's summaries were never turned on or off, the
Orbit job below, with no deadline; once they are on, `scribe summary run`,
within its limits; while they are off, nobody. Refuses a session that
already has a record or a /scribe on switch, unless its catalog switch is
still on and due; that run resumes even with a partial record. A transcript
whose last message is at least a day old is marked final and switched off;
a newer one stays on and due. A failed catalog stays due; run the job again
to resume, or let the next session pass finish it. The CLI switch writes no
entries; its windows can save entries through a configured write catcher.

A new catalog is recorded as kind agent under --author; the reserved names
user (and its name in older stores), scribe, consistency, session-pass and
tag-retired are refused. The user catalogs as themselves by typing
/scribe catalog <id> in their prompt; the job run on that session afterwards
runs its windows and keeps cataloged_by user.

Examples:
  scribe session catalog <id> --author opus
  scribe session catalog <id> --author opus --project scribe
  orbit run job scribe-session-catalog --input session=<id> --input author=opus";

/// Arguments to `session catalog`.
#[derive(Debug, Args)]
pub(crate) struct CatalogArgs {
    /// The transcript's id, or a unique prefix of it (at least four characters)
    #[arg(value_name = "ID")]
    pub(crate) id: SessionId,

    /// Caller name (1-40 lowercase chars, digits, '.', '_' or '-')
    #[arg(long, value_name = "NAME")]
    pub(crate) author: AuthorName,

    /// Project (omitted: saved choice on retry, else transcript attribution)
    #[arg(long, value_name = "PROJECT")]
    pub(crate) project: Option<Project>,
}

/// Write the catalog switch and name the job.
pub(super) fn run(args: &CatalogArgs, ctx: &Context) -> Result<Output, CliError> {
    run_audited(args, ctx, exec)
}

/// [`run`] unaudited, as the tests drive it.
#[cfg(test)]
pub(in crate::command) fn run_unaudited(
    args: &CatalogArgs,
    ctx: &Context,
) -> Result<Output, CliError> {
    run_audited(args, ctx, app::exec_unaudited)
}

/// [`run`], run by `exec`: the session app's audited `exec`, or the
/// unaudited one the tests drive.
fn run_audited(args: &CatalogArgs, ctx: &Context, exec: super::Exec) -> Result<Output, CliError> {
    let input = CatalogInput {
        id: &args.id,
        author: &args.author,
        project: args.project.clone(),
        provider: ctx.provider(),
    };
    Ok(passed(exec(ctx, Command::Catalog(input))?, ctx))
}

/// Begin a catalog of `input` by `by` (the session app's `begin_catalog`).
#[cfg(test)]
pub(in crate::command) fn begin(
    ctx: &Context,
    input: &SessionId,
    by: Author,
) -> Result<Begun, CliError> {
    Ok(app::begin_catalog(ctx, ctx.provider(), input, by)?)
}
