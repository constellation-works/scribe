//! Command dispatch: the noun enum, the one chokepoint every command runs
//! through, and one module per noun.
//!
//! [`run`] is where cross-cutting behaviour attaches, once, for every command
//! (STD-02 R24): today the audit declaration each app's `exec` audits under.
//! Each noun lives in its own module with its subcommands, flags, help and
//! handlers (`brief.rs`, `store.rs`, `export.rs`, `plugin.rs`). Nouns with four
//! or more verbs use a directory with
//! `<noun>/mod.rs` and one file per verb, as `entry/`, `group/`, `memory/`,
//! `proposal/` and `tag/` do. `hook/` is different: `hook/mod.rs` declares
//! and dispatches all four event verbs; its sibling files provide helpers
//! rather than one file per verb (STD-02 R18, R49).

pub(in crate::command) mod brief;
mod entry;
mod export;
mod group;
mod hook;
mod init;
mod instruction;
mod mark;
pub(in crate::command) mod memory;
mod message;
mod plugin;
mod proposal;
mod search;
mod session;
mod status;
mod store;
mod summaries;
mod transcript;
mod update;
mod work;

use clap::{Args, Subcommand};
use scribe_core::composition::Context;
use scribe_core::{AuthorKind, DateRange, Skipped};
use std::io::{self, Read};
use time::Date;

use crate::error::CliError;
use crate::output::{Output, Records, WarningPayload};

pub(crate) use entry::EntryCommand;
pub(crate) use hook::HookCommand;
pub(crate) use memory::MemoryCommand;
pub(crate) use plugin::PluginCommand;
pub(crate) use proposal::ProposalCommand;
pub(crate) use session::SessionCommand;
pub(crate) use store::StoreCommand;

/// Top-level nouns.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Set up Scribe: install its skill and provider hooks
    ///
    /// Requires --provider, preserves existing edits, and never trusts hooks. Records the project
    /// in the data directory, so scribe update converges it. At a terminal it then asks once
    /// whether Scribe may summarise recorded chats; only a yes, or --summaries, turns summaries on.
    #[command(after_help = init::EXAMPLES)]
    Init(init::InitArgs),
    /// Install a Scribe release and bring its files up to date
    ///
    /// Installs the newest published release, or the one --version names, over the running scribe,
    /// then reruns the new binary's init for every project directory whose scribe init receipt it
    /// finds and that scribe init recorded in the data directory. A receipt with no record is
    /// reported with the init that records it, and the project is left as it is. Without
    /// --version it refuses a newest release older than the running scribe; name that release
    /// with --version to install it.
    ///
    /// Scribe verifies the signed release checksums before replacing the binary. For npm-owned
    /// installs it verifies the versioned package archive and installs that file offline with npm.
    /// A missing npm or a failed verification stops the update before project changes.
    /// Projects converge as init converges them: your edits stop it with a conflict, and hooks are
    /// never trusted for you. Rerunning update is idempotent and finishes a run that did not.
    #[command(disable_version_flag = true, after_help = update::EXAMPLES)]
    Update(update::UpdateArgs),
    /// Preferences, decisions, notes and open items
    #[command(subcommand, after_help = entry::ENTRY_EXAMPLES)]
    Entry(EntryCommand),
    /// The chats that worked together on one piece of work
    #[command(subcommand, after_help = group::EXAMPLES)]
    Group(group::GroupCommand),
    /// What happened in each chat recorded with /scribe on
    ///
    /// Lists and shows cataloged session records, and writes them with pass and catalog.
    #[command(subcommand, after_help = session::SESSION_EXAMPLES)]
    Session(SessionCommand),
    /// Chats Scribe has not recorded, from the provider's own files
    #[command(subcommand, after_help = transcript::EXAMPLES)]
    Transcript(transcript::TranscriptCommand),
    /// Moved to `scribe entry mark`
    #[command(subcommand, hide = true, after_help = mark::EXAMPLES)]
    Mark(mark::MarkCommand),
    /// Suggested entries and changes waiting for a decision
    #[command(subcommand, after_help = proposal::PROPOSAL_EXAMPLES)]
    Proposal(ProposalCommand),
    /// What Scribe has noticed about you
    ///
    /// Shows what scribe has noticed about the user from switched-on sessions, and lets you
    /// acknowledge, retire or forget an item.
    #[command(subcommand, after_help = memory::MEMORY_EXAMPLES)]
    Memory(MemoryCommand),
    /// Read stored chat messages word for word
    #[command(subcommand, after_help = "Examples:\n  scribe message list --json")]
    Message(message::MessageCommand),
    /// Removed in 0.9.0: use `scribe search`
    #[command(hide = true)]
    Context {
        /// Whatever an older caller passes
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        rest: Vec<std::ffi::OsString>,
    },
    /// Search entries and sessions by words, or messages with --kind message
    ///
    /// Ranks entries, session headers and segments for words, best first, with no model call.
    #[command(after_help = search::SEARCH_EXAMPLES)]
    Search(search::SearchArgs),
    /// Import archives left by versions that kept records in files
    ///
    /// Imports the pre-sqlite-<date>/ and pre-issue-<date>/ archives into scribe.db's archive
    /// tables now, then removes them; every write does it on its own.
    #[command(subcommand, after_help = store::EXAMPLES)]
    Store(StoreCommand),
    /// Save a copy of every session as Markdown or JSONL
    ///
    /// Writes every session to a directory you name, as Markdown in the old record files' shape or
    /// as JSONL, one line per row; the backup and the way out, writing nothing to the store.
    #[command(after_help = export::EXAMPLES)]
    Export(export::ExportArgs),
    /// Moved: use `scribe entry tag`
    #[command(subcommand, hide = true, after_help = entry::tag::TAG_EXAMPLES)]
    Tag(entry::tag::TagCommand),
    /// What a new chat is told: memory, open items and recent sessions
    ///
    /// Shows the session-start page the hook injects: the memory page, the open items across
    /// projects (an open question of this project names the open proposals it links), and the last
    /// sessions (this project's first); --json adds every open claim; model-free, writing nothing.
    #[command(after_help = brief::EXAMPLES)]
    Brief(brief::BriefArgs),
    /// Whether chats are still being summarised, and what to do if not
    ///
    /// Shows the chats waiting for a summary, the last one that succeeded, recent failures, when a
    /// hook last ran and the next step. It reads only and starts nothing. With --check it makes
    /// one small confined run with Scribe's own sign-in instead and reports that.
    #[command(after_help = status::EXAMPLES)]
    Status(status::StatusArgs),
    /// Manage summaries of recorded chats and run the worker
    ///
    /// Each provider has its own switch. Turning it on sends chat text to the provider and needs
    /// your consent. Turning it off also stops Orbit's plugin from summarising those chats.
    #[command(subcommand)]
    Summary(SummaryCommand),
    /// Moved to `scribe summary`
    #[command(subcommand, hide = true)]
    Summaries(summaries::SummariesCommand),
    /// Moved to `scribe summary run`
    #[command(hide = true, after_help = work::EXAMPLES)]
    Work(work::WorkArgs),
    /// Called by Claude Code, Codex and Antigravity as you chat
    ///
    /// Runs a provider hook to record #scribe lines and settle proposals, switch /scribe on and
    /// off, mark session passes due, and report open proposals.
    #[command(subcommand, after_help = hook::HOOK_EXAMPLES)]
    Hook(HookCommand),
    /// Called by Orbit to run Scribe's tools
    #[command(subcommand, after_help = plugin::PLUGIN_EXAMPLES)]
    Plugin(PluginCommand),
}

/// What a list needs to say on stderr beside its records.
pub(super) struct ListNotice<'a> {
    /// The plural noun, such as `entries`.
    pub(super) noun: &'static str,
    /// The filters applied, as the flags that set them (`--tag preferences`).
    pub(super) criteria: Vec<String>,
    /// The line for an empty store with no filters.
    pub(super) empty: &'a str,
}

impl ListNotice<'_> {
    /// The stderr line for a list, if it needs one: nothing matched (STD-01
    /// R16, naming what was searched), or the limit cut the list (R34). A
    /// full, non-empty list has none.
    pub(super) fn line(&self, shown: usize, total: usize) -> Option<String> {
        if total == 0 && self.criteria.is_empty() {
            Some(self.empty.to_owned())
        } else if total == 0 {
            Some(format!(
                "no {} match {}",
                self.noun,
                self.criteria.join(" ")
            ))
        } else if shown < total {
            Some(format!(
                "showing {shown} of {total} matching {}; raise or drop --limit to see the rest",
                self.noun
            ))
        } else {
            None
        }
    }
}

/// `--since` and `--until`, shared by every list and the search.
#[derive(Debug, Args)]
pub(crate) struct DateArgs {
    /// Records on or after YYYY-MM-DD [default: no lower bound]
    #[arg(long, value_name = "DATE", value_parser = day_parser)]
    pub(crate) since: Option<Date>,

    /// Records on or before YYYY-MM-DD [default: no upper bound]
    #[arg(long, value_name = "DATE", value_parser = day_parser)]
    pub(crate) until: Option<Date>,
}

impl DateArgs {
    /// The range, or a usage error when it ends before it starts.
    pub(crate) fn range(&self) -> Result<DateRange, CliError> {
        DateRange::checked(self.since, self.until).map_err(CliError::Usage)
    }

    /// The flags that set the range, for a list's "no match" line.
    pub(crate) fn criteria(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(since) = self.since {
            out.push(format!("--since {}", scribe_core::DateRange::day(since)));
        }
        if let Some(until) = self.until {
            out.push(format!("--until {}", scribe_core::DateRange::day(until)));
        }
        out
    }
}

/// The channel an entry was written through, or a proposal opened through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(in crate::command) enum AuthorKindArg {
    // The user, through a typed #scribe line or an approval.
    User,
    // An agent, through a CLI write verb.
    Agent,
    // scribe itself, through its session pass or consistency routine.
    Scribe,
}

impl From<AuthorKindArg> for AuthorKind {
    fn from(kind: AuthorKindArg) -> Self {
        match kind {
            AuthorKindArg::User => Self::User,
            AuthorKindArg::Agent => Self::Agent,
            AuthorKindArg::Scribe => Self::Scribe,
        }
    }
}

/// Why a bounded read of stdin gave no bytes.
enum StdinError {
    /// More than the cap was on stdin.
    Overrun,
    /// Reading stdin failed.
    Read(io::Error),
}

/// The old switch verbs and the worker now share one command page.
#[derive(Debug, Subcommand)]
pub(crate) enum SummaryCommand {
    #[command(flatten)]
    Settings(summaries::SummariesCommand),
    /// Summarise the recorded chats that are due, then stop
    #[command(after_help = work::EXAMPLES)]
    Run(work::WorkArgs),
    /// Write the timer's job again if it is not this scribe's
    ///
    /// scribe update runs this with the binary it has just installed. It loads the job again only
    /// where the one installed for this store differs while summaries are on. It never installs a
    /// job where there is none, or takes over another store's.
    #[command(hide = true, after_help = work::REFRESH_EXAMPLES)]
    Refresh,
}

/// What follows a command once its output is out and its audit line is
/// settled: only `init` has something, its question about summaries.
pub(crate) struct After {
    /// Whether `--summaries` said yes, so that nobody is asked.
    summaries: bool,
}

impl After {
    /// What follows `command`. Nothing does where the reply is one JSON
    /// document, which then says it all.
    pub(crate) fn of(command: &Command, json: bool) -> Option<Self> {
        let Command::Init(args) = command else {
            return None;
        };
        (!json).then_some(Self {
            summaries: args.summaries,
        })
    }

    /// Do it.
    pub(crate) fn run(&self, ctx: &Context) -> Result<Output, CliError> {
        summaries::after_init(self.summaries, ctx)
    }
}

/// Display names for session ids in non-JSON output, unique across stored
/// sessions, group members and local transcripts. Cataloged sessions use their
/// stable aliases; others use prefixes. Failed reads leave full ids available.
pub(crate) fn short_ids(output: &Output, ctx: &Context) -> scribe_core::ShortIds {
    use crate::output::Record;
    let prints_sessions = match output {
        Output::List { records, .. } => matches!(
            records,
            Records::Sessions { .. }
                | Records::SessionTree { .. }
                | Records::Transcripts(_)
                | Records::Marks(_)
                | Records::Groups(_)
                | Records::Hits { .. }
                | Records::Proposals(_)
        ),
        Output::Pass(_) => true,
        Output::Messages { .. } => true,
        Output::Show { record } | Output::Written { record, .. } => {
            matches!(
                record,
                Record::Group(_)
                    | Record::Entry(_)
                    | Record::Proposal(_)
                    | Record::Session(_)
                    | Record::SessionHandoffs(_)
                    | Record::Transcript(_)
            )
        }
        Output::Init { .. }
        | Output::InitSummaries(_)
        | Output::Update(_)
        | Output::TimerRefresh(_)
        | Output::Hook(_)
        | Output::AntigravityHook(_)
        | Output::Plugin(_)
        | Output::PassStep(_)
        | Output::CaughtUp(_)
        | Output::GroupEvidence(_) => false,
    };
    if !prints_sessions {
        return scribe_core::ShortIds::default();
    }
    let mut extra = Vec::new();
    if let Output::Show {
        record: Record::Group(group),
    }
    | Output::Written {
        record: Record::Group(group),
        ..
    } = output
    {
        extra.extend(group.members().iter().map(|id| id.to_string()));
        extra.push(group.opener.clone());
    }
    if let Output::Messages { page, .. } = output {
        extra.extend(
            page.messages
                .iter()
                .map(|turn| turn.record.session.to_string()),
        );
    }
    if let Output::List {
        records: Records::Groups(groups),
        ..
    } = output
    {
        extra.extend(
            groups
                .iter()
                .flat_map(|group| group.members().into_iter().map(|id| id.to_string())),
        );
        extra.extend(groups.iter().map(|group| group.opener.clone()));
    }
    ctx.short_ids(extra)
}

/// Run one command: its arguments mapped to its app's command, whose `exec`
/// declares whether it is audited and runs it inside the audit guard.
/// `json` is whether the reply is one JSON document: `init` then says in it
/// what [`After`] would do.
pub(crate) fn run(command: Command, ctx: &Context, json: bool) -> Result<Output, CliError> {
    match command {
        Command::Init(args) => summaries::init(&args, ctx, json),
        Command::Update(args) => update::run(args, ctx),
        Command::Group(command) => group::run(command, ctx),
        Command::Entry(command) => entry::run(command, ctx),
        Command::Session(command) => session::run(command, ctx),
        Command::Transcript(command) => transcript::run(command, ctx),
        Command::Mark(command) => {
            crate::output::warn("Use `scribe entry mark` in place of `scribe mark list`.");
            mark::run(command, ctx)
        }
        Command::Proposal(command) => proposal::run(command, ctx),
        Command::Memory(command) => memory::run(command, ctx),
        Command::Message(args) => message::run(args, ctx),
        Command::Context { .. } => Err(CliError::Usage(String::from(
            "'scribe context' was removed in 0.9.0; use 'scribe search <words>', \
             with --kind message for messages",
        ))),
        Command::Search(args) => search::run(args, ctx),
        Command::Store(command) => store::run(command, ctx),
        Command::Export(args) => export::run(&args, ctx),
        Command::Tag(command) => {
            scribe_core::app::tag::warn_moved();
            entry::tag::run(command, ctx)
        }
        Command::Hook(command) => hook::run(command, ctx),
        Command::Status(args) => status::run(&args, ctx),
        Command::Summary(SummaryCommand::Settings(command)) => summaries::run(&command, ctx),
        Command::Summary(SummaryCommand::Run(args)) => work::run(&args, ctx),
        Command::Summary(SummaryCommand::Refresh) => work::refresh(ctx),
        Command::Summaries(command) => {
            crate::output::warn("Use `scribe summary` in place of `scribe summaries`.");
            summaries::run(&command, ctx)
        }
        Command::Work(args) => {
            crate::output::warn("Use `scribe summary run` in place of `scribe work`.");
            work::run(&args, ctx)
        }
        Command::Brief(args) => brief::run(&args, ctx),
        Command::Plugin(command) => plugin::run(command),
    }
}

/// `YYYY-MM-DD`; anything else is a usage error (exit 2).
pub(crate) fn day_parser(text: &str) -> Result<Date, String> {
    scribe_core::parse_day(text)
}

/// Read the whole of stdin, refusing more than `cap` bytes rather than
/// handing a truncated prefix to a parser. Each caller maps the two failures
/// to its own error.
fn read_stdin_bounded(cap: u64) -> Result<Vec<u8>, StdinError> {
    let mut raw = Vec::new();
    io::stdin()
        .lock()
        .take(cap.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(StdinError::Read)?;
    if u64::try_from(raw.len()).unwrap_or(u64::MAX) > cap {
        return Err(StdinError::Overrun);
    }
    Ok(raw)
}

/// A list's output: the records, the files skipped, and its notice.
pub(super) fn list_output(
    records: Records,
    total: usize,
    skipped: &[Skipped],
    notice: &ListNotice<'_>,
) -> Output {
    Output::List {
        notices: notice.line(records.len(), total).into_iter().collect(),
        records,
        total,
        warnings: skipped.iter().map(WarningPayload::from).collect(),
        message_matches: None,
    }
}

#[cfg(test)]
mod tests;
