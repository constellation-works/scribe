//! `search`: every stored record ranked for a few
//! words with BM25, with no model and no Orbit call
//! (docs/design/0-scribe/2_design.md §6.8). It reads only: no lock, no audit
//! line (STD-01 R31), and one load of the entries and the sessions.
//! `--kind message` searches the messages in `scribe.db` instead, ranked by
//! FTS5's `bm25()` (§15.7).

use clap::{Args, ValueEnum};
use scribe_core::app::message::Holders;
use scribe_core::app::search::Searched;
use scribe_core::composition::Context;
use scribe_core::search::{DEFAULT_LIMIT, RecordKind, SearchQuery};
use scribe_core::{Project, TagName, Topic, output_escapes, printf_word, replay_word, shell_word};
use std::num::NonZeroUsize;

use super::{DateArgs, ListNotice, list_output};
use crate::error::CliError;
use crate::help::one_of;
use crate::output::common::replay::flag_words;
use crate::output::{HitPayload, Output, Records};

pub(super) const SEARCH_EXAMPLES: &str = "\
Ranks each entry, each session header and each segment of a session's log
with BM25 and prints the best first; the user's own
entries weigh 1.5 times. An entry or session hit's cite is what entry show or
session show takes to open it, and a message hit opens with message show. On
a terminal the page ends with an Open one: command for each kind shown.
Superseded and retired entries and inactive sessions are left out unless
--include-hidden.

--kind message searches the user's stored turns from switched-on sessions
and group members, plus assistant turns a claim cites. SQLite FTS5 ranks
the turns and each cites its session.

--kind memory searches the user's memory: the now items still in now/ (open
or closed), the milestones, and the settled items whose text memory_history
keeps. A now item or milestone is opened by its id with scribe memory show;
a settled item kept only as history has no reader, so a terminal prints no
open command for it. Memory carries no tag, project, topic or group, so those
filters are refused with it.

Examples:
  scribe search \"merge queue\"
  scribe search release --kind session --since 2026-11-01
  scribe search \"merge queue\" --kind message
  scribe search \"merge queue\" --tag decisions
  scribe search \"store format\" --project scribe --topic store --limit 5
  scribe search \"api\" --json | jq -r '.hits[].cite'";

/// The record kinds a search can keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum KindArg {
    // Entries only.
    Entry,
    // Session headers and segments only.
    Session,
    // Stored messages only.
    Message,
    // Memory only: now items, milestones and the history of settled items.
    Memory,
}

/// Arguments to `search`.
#[derive(Debug, Args)]
pub(crate) struct SearchArgs {
    /// The words to look for; stopwords and words under three letters are ignored
    #[arg(value_name = "TERMS")]
    pub(crate) terms: String,

    #[arg(
        long,
        value_name = "KIND",
        value_enum,
        hide_possible_values = true,
        help = format!("{} [default: entries and sessions]", kind_values())
    )]
    pub(crate) kind: Option<KindArg>,

    /// Only entries under this tag or alias [default: any]
    #[arg(long, value_name = "TAG")]
    pub(crate) tag: Option<TagName>,

    /// Only records in this project slug or global [default: any]
    #[arg(long, value_name = "PROJECT")]
    pub(crate) project: Option<Project>,

    /// Only records from this group (id, prefix or slug)
    #[arg(long, value_name = "ID")]
    pub(crate) group: Option<String>,

    /// Require topic; repeatable (all must match) [default: any]
    #[arg(long, value_name = "TOPIC")]
    pub(crate) topic: Vec<Topic>,

    /// Only entries created, and sessions and segments running, on a day in the range
    #[command(flatten)]
    pub(crate) dates: DateArgs,

    /// Include superseded and retired entries and inactive sessions
    #[arg(long)]
    pub(crate) include_hidden: bool,

    /// Max hits to show, 1 or more [default: 20]
    #[arg(long, value_name = "N")]
    pub(crate) limit: Option<NonZeroUsize>,
}

/// The allowed `--kind` names, derived from [`KindArg`] (STD-01 R25).
fn kind_values() -> String {
    let names: Vec<String> = KindArg::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|value| value.get_name().to_owned())
        .collect();
    one_of(&names)
}

/// Run `search`.
pub(super) fn run(args: SearchArgs, ctx: &Context) -> Result<Output, CliError> {
    check_filters(&args)?;
    let limit = args
        .limit
        .or(NonZeroUsize::new(DEFAULT_LIMIT))
        .unwrap_or(NonZeroUsize::MIN);
    let query = SearchQuery {
        terms: args.terms,
        kind: args.kind.map(|kind| match kind {
            KindArg::Entry => RecordKind::Entry,
            KindArg::Session => RecordKind::Session,
            KindArg::Message => RecordKind::Message,
            KindArg::Memory => RecordKind::Memory,
        }),
        tag: args.tag,
        project: args.project,
        topics: args.topic,
        dates: args.dates.range()?,
        include_hidden: args.include_hidden,
        limit,
    };
    let root = ctx.root();
    let command = scribe_core::app::search::Command {
        query: &query,
        group: args.group.as_deref(),
    };
    let scribe_core::app::search::Outcome::Searched(searched) =
        scribe_core::app::search::exec(ctx, command)?;
    let found = &searched.found;
    let group = searched.group.as_ref().map(|group| group.id.as_str());
    let (criteria, empty) = criteria_and_empty(&query, group, &args.dates, root);
    let notice = ListNotice {
        noun: "records",
        criteria,
        empty: &empty,
    };
    let messages: Vec<_> = found
        .hits
        .iter()
        .filter_map(|hit| hit.message.as_deref())
        .collect();
    let records = Records::Hits {
        holders: match &messages[..] {
            [] => Holders::new(),
            messages => scribe_core::app::message::holders(ctx, messages)?,
        },
        items: found.hits.iter().map(HitPayload::from).collect(),
        program: program(ctx),
    };
    let mut output = list_output(records, found.total, &searched.skipped, &notice);
    if let Output::List {
        notices,
        message_matches,
        ..
    } = &mut output
    {
        notices.extend(search_notices(
            &searched,
            &query,
            args.group.as_deref(),
            &args.dates,
            root,
        ));
        *message_matches = searched.message_matches;
    }
    Ok(output)
}

/// Refuse a filter that the asked kind of record cannot match.
fn check_filters(args: &SearchArgs) -> Result<(), CliError> {
    // A tag names an entry, so a session or message kind can never match it.
    if args.tag.is_some() && matches!(args.kind, Some(KindArg::Session | KindArg::Message)) {
        return Err(CliError::Usage(String::from(
            "--tag filters entries only: sessions and messages carry no tag; drop --kind session or --kind message",
        )));
    }
    if matches!(args.kind, Some(KindArg::Memory)) {
        for (given, flag) in [
            (args.tag.is_some(), "--tag"),
            (args.project.is_some(), "--project"),
            (args.group.is_some(), "--group"),
            (!args.topic.is_empty(), "--topic"),
        ] {
            if given {
                return Err(CliError::Usage(format!(
                    "{flag} filters entries and sessions: memory carries no tag, project, topic or group; drop {flag} or --kind memory"
                )));
            }
        }
    }
    Ok(())
}

/// The filters applied, as the flags that set them, and the line for a store
/// with nothing to search. `group` is the id of the group searched.
fn criteria_and_empty(
    query: &SearchQuery,
    group: Option<&str>,
    dates: &DateArgs,
    root: &std::path::Path,
) -> (Vec<String>, String) {
    let mut criteria = vec![format!("{:?}", query.terms)];
    if let Some(kind) = query.kind {
        criteria.push(format!("--kind {}", kind.as_str()));
    }
    if let Some(tag) = &query.tag {
        criteria.push(format!("--tag {tag}"));
    }
    if let Some(project) = &query.project {
        criteria.push(format!("--project {project}"));
    }
    if let Some(group) = group {
        criteria.push(format!("--group {group}"));
    }
    for topic in &query.topics {
        criteria.push(format!("--topic {topic}"));
    }
    criteria.extend(dates.criteria());
    let empty = if query.kind == Some(RecordKind::Memory) {
        format!(
            "no memory in {}; memory comes from sessions switched on with /scribe on, and the weekly refresh",
            root.display()
        )
    } else {
        format!(
            "no records in {}; entries come from #scribe lines, and sessions from /scribe on",
            root.display()
        )
    };
    (criteria, empty)
}

/// The notices a search adds to its list, in the order printed. `group` is
/// `--group` as typed, for the command the message-match line gives.
fn search_notices(
    searched: &Searched,
    query: &SearchQuery,
    group: Option<&str>,
    dates: &DateArgs,
    root: &std::path::Path,
) -> Vec<String> {
    let found = &searched.found;
    let mut notices = Vec::new();
    if found.hits.iter().all(|hit| hit.term_coverage < 0.5) {
        notices.push(String::from(
            "weak match: no returned hit covers at least half of the searchable query terms",
        ));
    }
    if found.hidden_matches > 0 {
        notices.push(format!(
            "{} hidden record(s) also match: superseded or retired entries, or inactive sessions; --include-hidden shows them",
            found.hidden_matches
        ));
    }
    if searched.read_only_copy {
        let missing = if query.kind == Some(RecordKind::Memory) {
            "memory history a live writer has not checkpointed is not shown"
        } else {
            "messages a live writer has not checkpointed are not shown"
        };
        notices.push(format!(
            "read-only copy: {} has no -wal or -shm file and its directory is read-only, so it was opened immutable; {missing}",
            root.join(scribe_core::DB_FILE).display()
        ));
    }
    if searched.memory_pending {
        notices.push(String::from(concat!(
            "memory_pending: a memory write was interrupted; memory search may be incomplete ",
            "until the next memory write completes it"
        )));
    }
    if searched.memory_unmigrated > 0 {
        notices.push(format!(
            "{} format-24 memory item(s) not read; the next store write archives them",
            searched.memory_unmigrated
        ));
    }
    // Last, so it ends the output: the stderr line and the JSON count. When
    // hidden records also matched, the hint names only the visible entries and
    // sessions, since the hidden-record line above already names the others.
    if let Some(count) = searched.message_matches {
        let scope = if found.hidden_matches > 0 {
            "visible "
        } else {
            ""
        };
        let lists = message_command(root, query, group, dates)
            .unwrap_or_else(|| String::from("the same search with --kind message"));
        notices.push(format!(
            "{count} stored message(s) match, and no {scope}entry or session does: {lists} lists them"
        ));
    }
    notices
}

/// The `scribe search` command that lists the messages a hint counts: the
/// effective store root, the same filters as shell words, then the literal
/// terms after `--`. It replays in a POSIX shell as the search ran; `None`
/// when a value has no word ([`replay_word`]).
pub(super) fn message_command(
    root: &std::path::Path,
    query: &SearchQuery,
    group: Option<&str>,
    dates: &DateArgs,
) -> Option<String> {
    let mut words = vec![
        format!("scribe --root={}", shell_root(root)),
        String::from("search --kind message"),
    ];
    if let Some(project) = &query.project {
        words.push(flag_words("--project", project.as_str())?);
    }
    if let Some(group) = group {
        words.push(flag_words("--group", group)?);
    }
    words.extend(query.topics.iter().map(|topic| format!("--topic {topic}")));
    words.extend(dates.criteria());
    if query.include_hidden {
        words.push(String::from("--include-hidden"));
    }
    words.push(String::from("--"));
    words.push(replay_word(&query.terms)?);
    Some(words.join(" "))
}

/// Encode a root that is not UTF-8, or holds a character the output sink
/// escapes, as bytes reconstructed by POSIX printf. Appending `/.` keeps
/// trailing newlines from being stripped by command substitution while still
/// naming the same directory.
fn shell_root(root: &std::path::Path) -> String {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        root.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = root.to_string_lossy().as_bytes().to_vec();

    if let Ok(text) = std::str::from_utf8(&bytes)
        && !text.chars().any(output_escapes)
    {
        return shell_word(text);
    }
    printf_word(&bytes, "/.")
}

/// `scribe`, with the data directory when `--root` named it: a command this
/// prints must read the same store.
pub(super) fn program(ctx: &Context) -> String {
    if ctx.root_flagged() {
        format!("scribe --root={}", shell_root(ctx.root()))
    } else {
        String::from("scribe")
    }
}
