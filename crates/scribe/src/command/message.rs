//! Inspect retained turns without a search query.

use clap::{Args, Subcommand};
use scribe_core::app::message::{self, Command, Filter};
use scribe_core::composition::Context;
use scribe_core::{Project, SessionId, Speaker, TagName, Topic};
use std::num::NonZeroUsize;

use crate::error::CliError;
use crate::output::Output;

#[derive(Debug, Subcommand)]
pub(crate) enum MessageCommand {
    /// List visible turns once each in session and source order
    #[command(after_help = "Examples:\n  scribe message list --tag decision --json")]
    List(List),
    /// Show one turn and optionally its visible neighbors
    #[command(
        after_help = "Examples:\n  scribe message show session-id message-id --around 2 --json"
    )]
    Show {
        /// Full session id
        session_id: SessionId,
        /// Provider message id
        message_id: String,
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
    /// Continuation from the same listing
    #[arg(long)]
    cursor: Option<String>,
    /// Maximum number of turns
    #[arg(long, default_value = "20")]
    limit: NonZeroUsize,
    /// Exact normalized kind:value from the last anchor rebuild
    #[arg(long)]
    anchor: Option<String>,
    /// Subject filter (layer unavailable)
    #[arg(long)]
    subject: Option<String>,
}

pub(super) fn run(command: MessageCommand, ctx: &Context) -> Result<Output, CliError> {
    let request = match command {
        MessageCommand::List(args) => Command::List(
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
                anchor: args.anchor,
                subject: args.subject,
            },
            args.limit,
            args.cursor,
        ),
        MessageCommand::Show {
            session_id,
            message_id,
            around,
        } => Command::Show(session_id, message_id, around),
    };
    Ok(Output::Messages(Box::new(message::exec(ctx, request)?)))
}
