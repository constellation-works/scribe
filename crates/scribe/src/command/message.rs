//! Inspect retained turns without a search query.

use clap::{Args, Subcommand};
use scribe_core::app::message::{self, Command, Filter, Start};
use scribe_core::composition::Context;
use scribe_core::{CommandError, Project, SessionId, Speaker, TagName, Topic};
use std::num::NonZeroUsize;

use super::search::program;
use crate::error::CliError;
use crate::output::Output;
use crate::output::common::replay::{flag_words, show_command};
use crate::output::message::Listing;

#[derive(Debug, Subcommand)]
pub(crate) enum MessageCommand {
    /// List visible turns once each in session and source order
    #[command(after_help = "Examples:\n  scribe message list --newest\n  \
                            scribe message list --tag decision --json")]
    List(List),
    /// Show one turn and optionally its visible neighbors
    #[command(
        override_usage = "scribe message show [OPTIONS] <MESSAGE_ID>",
        after_help = "Examples:\n  scribe message show message-id\n  \
                      scribe message show message-id --session session-id --around 2 --json"
    )]
    Show {
        /// Provider message id (deprecated: a session id before it; use --session)
        #[arg(num_args = 1..=2, required = true, value_name = "MESSAGE_ID")]
        ids: Vec<String>,
        /// Full session id, for a message id that several sessions hold
        #[arg(long)]
        session: Option<SessionId>,
        /// Retained context turns on each side
        #[arg(long, default_value_t = 0)]
        around: u32,
    },
}

#[derive(Debug, Args)]
pub(crate) struct List {
    /// Full session id
    #[arg(long)]
    session: Option<SessionId>,
    /// Topic on verified entry evidence
    #[arg(long)]
    topic: Option<Topic>,
    /// Tag of a visible citing entry
    #[arg(long)]
    tag: Option<TagName>,
    /// Whose words to show
    #[arg(long,value_parser=["user","assistant"])]
    speaker: Option<String>,
    /// Only this project
    #[arg(long)]
    project: Option<Project>,
    /// Which page to show, counted from 1; new messages can shift a page
    #[arg(long, value_name = "N", default_value = "1")]
    page: NonZeroUsize,
    /// Continuation from the same listing. Use `--page`.
    #[arg(long, hide = true, conflicts_with = "page")]
    cursor: Option<String>,
    /// Turns on a page
    #[arg(long, default_value = "20")]
    limit: NonZeroUsize,
    /// Removed in 0.9.0: matches nothing
    #[arg(long, hide = true)]
    anchor: Option<String>,
    /// Removed in 0.9.0: matches nothing
    #[arg(long, hide = true)]
    subject: Option<String>,
    /// Latest first by time, across sessions, instead of session by session
    #[arg(long)]
    newest: bool,
}

pub(super) fn run(command: MessageCommand, ctx: &Context) -> Result<Output, CliError> {
    match command {
        MessageCommand::List(args) => list(args, ctx),
        MessageCommand::Show {
            mut ids,
            mut session,
            around,
        } => {
            let mut notices = Vec::new();
            let message_id = ids.pop().unwrap_or_default();
            if let Some(older) = ids.pop() {
                if session.is_some() {
                    return Err(CliError::Usage(String::from(
                        "give one message id with --session",
                    )));
                }
                session = Some(older.parse().map_err(|error| {
                    CliError::Usage(format!("invalid session id '{older}': {error}"))
                })?);
                notices.push(String::from(
                    "warning: 'message show <session-id> <message-id>' is deprecated; \
                     use 'message show <message-id> --session <session-id>'",
                ));
            }
            let request = Command::Show(session, message_id, around);
            let page = message::exec(ctx, request)
                .map_err(|error| with_commands(error.into(), around, ctx))?;
            Ok(Output::Messages {
                page: Box::new(page),
                listing: None,
                notices,
            })
        }
    }
}

fn list(args: List, ctx: &Context) -> Result<Output, CliError> {
    let program = program(ctx);
    let limit = args.limit.get();
    // One `None` leaves the whole next-page command out.
    let mut next = vec![Some(format!("{program} message list"))];
    {
        let mut flag = |name: &str, value: Option<String>| {
            if let Some(value) = value {
                next.push(flag_words(name, &value));
            }
        };
        flag("--session", args.session.as_ref().map(ToString::to_string));
        flag("--topic", args.topic.as_ref().map(ToString::to_string));
        flag("--tag", args.tag.as_ref().map(ToString::to_string));
        flag("--speaker", args.speaker.clone());
        flag("--project", args.project.as_ref().map(ToString::to_string));
        flag("--limit", Some(args.limit.to_string()));
    }
    if args.newest {
        next.push(Some(String::from("--newest")));
    }
    let mut notices: Vec<_> = args
        .cursor
        .iter()
        .map(|_| String::from("warning: '--cursor' is deprecated; use '--page <N>'"))
        .collect();
    let mut removed = Vec::new();
    for (given, flag, warning) in [
        (&args.anchor, "--anchor", "anchor layer unavailable"),
        (&args.subject, "--subject", "subject layer unavailable"),
    ] {
        if given.is_some() {
            notices.push(format!(
                "warning: '{flag}' was removed in 0.9.0 and matches nothing; \
                 use 'scribe search <words> --kind message'"
            ));
            removed.push(warning);
        }
    }
    let request = Command::List(
        Filter {
            session: args.session,
            topic: args.topic,
            tag: args.tag,
            speaker: args.speaker.map(|value| {
                if value == "user" {
                    Speaker::User
                } else {
                    Speaker::Assistant
                }
            }),
            project: args.project,
            removed,
            newest: args.newest,
        },
        args.limit,
        args.cursor.map_or(Start::Page(args.page), Start::Cursor),
    );
    let page = message::exec(ctx, request)?;
    let ids: Vec<_> = page
        .messages
        .iter()
        .map(|turn| turn.record.message.as_str())
        .collect();
    let holders = message::holders(ctx, &ids)?;
    Ok(Output::Messages {
        listing: Some(Listing {
            program,
            holders,
            limit,
            next: next
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .filter(|_| page.remaining_pages > 0)
                .map(|next| format!("{} --page {}", next.join(" "), page.range[1] / limit + 1)),
        }),
        page: Box::new(page),
        notices,
    })
}

/// An ambiguous message id as the commands that would each show one.
fn with_commands(error: CliError, around: u32, ctx: &Context) -> CliError {
    let Some(CommandError::MessageAmbiguous { message, sessions }) = error.command_error() else {
        return error;
    };
    let program = program(ctx);
    CliError::MessageAmbiguous {
        message: message.clone(),
        commands: sessions
            .iter()
            .map(|session| {
                let session = session.as_str();
                show_command(&program, "message", Some(session), around, message)
                    .or_else(|| flag_words("--session", session))
                    .unwrap_or_else(|| session.to_owned())
            })
            .collect(),
    }
}
