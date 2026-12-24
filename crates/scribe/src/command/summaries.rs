//! `scribe summaries on` and `scribe summaries off`: who summarises the
//! chats of one provider (docs/design/worker/2_design.md §6, §9). Turning
//! them on sends chat text to the provider, so only a yes does it: the
//! user's answer at a terminal, or `--yes`.

use clap::{Args, Subcommand};
use scribe_core::app::work::{self, Command, Outcome, exec};
use scribe_core::composition::Context;

use crate::error::CliError;
use crate::output::{Output, Record, ask};

pub(super) const EXAMPLES: &str = "\
Each provider has its own switch; --provider names it (claude-code by default).
Summaries are available for Claude Code only.

Examples:
  scribe summaries on
  scribe summaries off
  scribe summaries off --provider codex";

/// What `summaries on` says, before it asks and among its notices, on a
/// store that holds a summary of one of the provider's chats: the worker
/// sends a chat's earlier summary on with it, and the store does not say
/// who wrote one (docs/design/worker/2_design.md §6).
const EARLIER: &str = "\
Summaries that Orbit's plugin wrote earlier are sent on with their chat. If
the plugin was ever set to another provider's crew for these chats, they may
hold words of other providers' chats.";

/// What `summaries on` tells the user before it asks. It says only what
/// this build does.
const NOTICE: &str = "\
Scribe can summarise the chats you record with /scribe on. It sends their
text to Anthropic with a sign-in you create for Scribe, using a small model,
up to 200 times a day. It counts toward your plan. Chats are summarised when
`scribe work` is run. Turn it off any time with `scribe summaries off`.";

/// The question itself, after the notice.
const QUESTION: &str = "Summarise recorded chats? [y/N] ";

/// What `summaries off` says about a request already on its way.
const OFF_NOTICE: &str = "\
summaries are off: nothing more is prepared or sent. A request that Orbit already holds \
may still go out, and text already sent cannot be recalled";

const ON_NOTICE: &str = "summaries are on: recorded chats are summarised when `scribe work` runs";

/// What `summaries off` says when it could not remove what a run left in
/// the temporary folder.
const FOLDER_LEFT: &str = "\
the working folder of a run is left in the temporary folder: a worker was still running, or \
the folder could not be removed. `scribe work` removes it once it is 30 minutes old";

/// What a no says on a store where nobody has set the switch.
const NEVER_SET_NOTICE: &str = "\
summaries were never set: Scribe summarises nothing itself, and Orbit's plugin, where it is \
installed, goes on as before";

/// What `summaries on` says when it ended the pause after a refused
/// sign-in.
const PAUSE_ENDED: &str = "\
the pause after a refused sign-in is ended: the next worker calls again, and pauses again if \
the sign-in is still refused";

const STAYS_ON: &str = "summaries stay on; `scribe summaries off` turns them off";

const STAYS_OFF: &str = "summaries stay off: nobody summarises this provider's chats";

#[derive(Debug, Subcommand)]
pub(crate) enum SummariesCommand {
    /// Let Scribe summarise the chats you record, after asking
    ///
    /// Says what is sent and where, and asks. Only a yes turns summaries on; without a terminal
    /// to ask on it changes nothing unless --yes is passed.
    #[command(after_help = EXAMPLES)]
    On(OnArgs),
    /// Stop summaries: nothing more is prepared or sent
    ///
    /// Also stops Orbit's plugin from summarising this provider's chats. A request Orbit already
    /// holds may still go out.
    #[command(after_help = EXAMPLES)]
    Off,
}

#[derive(Debug, Args)]
pub(crate) struct OnArgs {
    /// Answer yes without being asked: the user has read what is sent and agreed
    #[arg(long)]
    yes: bool,
}

pub(super) fn run(command: &SummariesCommand, ctx: &Context) -> Result<Output, CliError> {
    let provider = ctx.provider();
    // What holds for summaries written earlier is read once, before the
    // question and before the switch: it only words a text, and a read
    // error after the switch would hide that the switch was set.
    let (on, earlier) = match command {
        SummariesCommand::Off => (false, false),
        // A provider Scribe cannot summarise is refused below, with its
        // line in the audit log: nothing is read for it and nobody is asked.
        SummariesCommand::On(_) if !work::available(provider) => (true, false),
        SummariesCommand::On(args) => {
            let earlier = earlier(ctx)?;
            if !args.yes && !agreed(earlier)? {
                return unchanged(ctx);
            }
            (true, earlier)
        }
    };
    let Outcome::Switched(switched) = exec(ctx, Command::Summaries { provider, on })? else {
        unreachable!("a switch returns its own outcome")
    };
    // After the switch's own write has returned: a worker in a call sees
    // the switch only now, and ends.
    let folder_left = !on && work::folder_left_after_off(ctx);
    Ok(Output::Written {
        changed: switched.changed || switched.pause_ended,
        notices: notices(on, earlier, folder_left, &switched),
        record: Record::Summaries(Box::new(switched)),
    })
}

/// What a switch says after it was set: where it stands, and what the
/// command found on the way. `folder_left` is whether an off could not
/// remove the working folder of a run.
pub(super) fn notices(
    on: bool,
    earlier: bool,
    folder_left: bool,
    switched: &work::Switched,
) -> Vec<String> {
    let said = if on { ON_NOTICE } else { OFF_NOTICE };
    let mut notices = vec![String::from(said)];
    if folder_left {
        notices.push(String::from(FOLDER_LEFT));
    }
    if earlier {
        notices.push(EARLIER.replace('\n', " "));
    }
    if switched.pause_ended {
        notices.push(String::from(PAUSE_ENDED));
    } else if !switched.changed {
        notices.insert(0, String::from("nothing changed"));
    }
    notices
}

/// Whether the store holds a summary of one of this provider's chats.
fn earlier(ctx: &Context) -> Result<bool, CliError> {
    Ok(work::summarised(ctx, ctx.provider())?)
}

/// What is printed before the answer is read: the notice, what holds for
/// summaries written `earlier` where the store has one, and the question.
pub(super) fn question(earlier: bool) -> String {
    if earlier {
        format!("{NOTICE}\n{EARLIER}\n{QUESTION}")
    } else {
        format!("{NOTICE}\n{QUESTION}")
    }
}

/// Ask, and return whether the answer was a yes. With no terminal to ask on
/// nothing is asked and the command is refused, naming the flag that
/// answers (STD-01 R27).
fn agreed(earlier: bool) -> Result<bool, CliError> {
    let answer = ask(&question(earlier))
        .map_err(|source| CliError::Read {
            what: "the answer".into(),
            source,
        })?
        .ok_or_else(|| {
            CliError::Usage(String::from(
                "summaries on asks before it sends chat text anywhere, and there is no terminal \
                 to ask on; nothing changed. Pass --yes once the user has agreed",
            ))
        })?;
    Ok(is_yes(&answer))
}

/// Whether `answer` is a yes: `y` or `yes`, in any case. Anything else,
/// an empty line included, is a no.
pub(super) fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// The reply to a no: where the switch stands, unchanged. A switch that
/// was never set is reported as that, not as off: Orbit's plugin may still
/// be summarising.
pub(super) fn unchanged(ctx: &Context) -> Result<Output, CliError> {
    let provider = ctx.provider();
    let summaries = work::summaries(ctx, provider)?;
    let stands = match summaries {
        "on" => STAYS_ON,
        "off" => STAYS_OFF,
        _ => NEVER_SET_NOTICE,
    };
    Ok(Output::Written {
        changed: false,
        record: Record::Summaries(Box::new(work::Switched {
            provider: provider.as_str(),
            summaries,
            changed: false,
            pause_ended: false,
        })),
        notices: vec![String::from("nothing changed"), String::from(stands)],
    })
}
