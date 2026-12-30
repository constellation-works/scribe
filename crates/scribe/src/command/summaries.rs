//! `scribe summary on` and `scribe summary off`: who summarises the
//! chats of one provider (docs/design/worker/2_design.md §6, §9). Turning
//! them on sends chat text to the provider, so only a yes does it: the
//! user's answer at a terminal, or `--yes`.
//!
//! `scribe summary profile`: which provider's run writes the profile,
//! which is rebuilt from all recorded chats (§6). It sends one provider
//! what the user said to another, so only the user's own answer chooses:
//! at a terminal, or `--writer`.
//!
//! What `scribe init` does about summaries after its own work is here too:
//! it asks the question of `summary on`, once, and a yes turns them on
//! through the same command.

use clap::{Args, Subcommand};
use scribe_core::Provider;
use scribe_core::app::work::{self, Command, Outcome, ProfileWriter, exec};
use scribe_core::composition::Context;

use super::init::{self, InitArgs};
use crate::error::{CliError, format_chain};
use crate::output::{Hidden, InitSummaries, Output, Record, ask, ask_hidden};

pub(super) const EXAMPLES: &str = "\
Each provider has its own switch; --provider names it (claude-code by default).
Summaries are available for Claude Code only.

Examples:
  scribe summary on
  scribe summary off
  scribe summary off --forget-sign-in
  scribe summary off --provider codex";

pub(super) const PROFILE_EXAMPLES: &str = "\
The profile is rebuilt once a week from all your recorded chats, so whoever
writes it reads chats you had with the other provider. With none, chats are
still summarised and the profile stays as it is. --provider has no meaning
here and does not choose the writer.

Examples:
  scribe summary profile
  scribe summary profile --writer claude-code
  scribe summary profile --writer none";

/// What `summary profile` asks, word for word as the design has it
/// (docs/design/worker/2_design.md §6). An empty answer is none.
pub(super) const PROFILE_QUESTION: &str = "\
Your profile is written from all your recorded chats. Whoever writes it sees
your current profile, saved preferences, and summaries and some messages from
chats you had with the other company. Who should write it?
[claude/codex/none] ";

/// What `summary profile` says once nobody writes the profile.
const NOBODY_WRITES: &str = "\
nobody writes the profile: it stays as it is, and chats are still summarised";

/// What `summary on` says, before it asks and among its notices, on a
/// store that holds a summary of one of the provider's chats: the worker
/// sends a chat's earlier summary on with it, and the store does not say
/// who wrote one (docs/design/worker/2_design.md §6).
const EARLIER: &str = "\
Summaries that Orbit's plugin wrote earlier are sent on with their chat. If
the plugin was ever set to another provider's crew for these chats, they may
hold words of other providers' chats.";

/// The question itself, after the notice.
const QUESTION: &str = "Summarise recorded chats? [y/N] ";

/// What `summary off` says about a request already on its way.
const OFF_NOTICE: &str =
    "A request that Orbit already holds may still go out, and text already sent cannot be recalled";

const ON_NOTICE: &str = "summaries are on: a timer starts `scribe summary run` every five minutes";

/// What `summary on` says where no timer starts the worker; why and what
/// to do instead follow it.
const ON_NO_TIMER: &str =
    "summaries are on, and no timer starts `scribe summary run` for this store";

/// What `summary on` says on Linux for an account that does not linger.
const STOPS_AT_LOGOUT: &str = "\
the timer stops when your last session on this machine ends, and starts again when you log in: \
this account does not linger. `loginctl enable-linger` keeps it running while you are logged out";

/// What `summary off` says when it could not remove what a run left in
/// the temporary folder.
const FOLDER_LEFT: &str = "\
the working folder of a run is left in the temporary folder: a worker was still running, or \
the folder could not be removed. `scribe summary run` removes it once it is 30 minutes old";

/// What a no says on a store where nobody has set the switch.
const NEVER_SET_NOTICE: &str = "\
summaries were never set: Scribe summarises nothing itself, and Orbit's plugin, where it is \
installed, goes on as before";

/// What `summary on` says when it ended the pause after a refused
/// sign-in.
const PAUSE_ENDED: &str = "\
the pause after a refused sign-in is ended: the next worker calls again, and pauses again if \
the sign-in is still refused";

/// What `summary on` says before it asks for the token (§4). The place
/// of the file and what is there now follow it.
const TOKEN_NOTICE: &str = "\
Scribe signs in to Claude Code with a token of its own. Run `claude setup-token`
in another terminal and paste the token here. What you paste is not shown.
The token is valid for a year, and we know of no documented way to cancel it
early. It needs a paid Claude plan. An API key is not accepted.";

/// The way out, and the prompt itself, after the notice and the place.
const TOKEN_PROMPT: &str = "Ctrl-C stops here and changes nothing.\nToken: ";

const STAYS_ON: &str = "summaries stay on; `scribe summary off` turns them off";

const STAYS_OFF: &str = "summaries stay off: nobody summarises this provider's chats";

/// What `init` says where the provider's summaries were turned off.
const INIT_OFF: &str = "summaries are off for this provider; `scribe summary on` turns them on";

/// What `init` says on a store that holds a summary of one of the
/// provider's chats: it does not ask there, since an Enter must not
/// change what works (docs/design/worker/2_design.md §9).
const INIT_EARLIER: &str = "\
init did not ask about summaries: this store holds summaries of this provider's chats already, \
and nothing about them changed. `scribe summary on` asks";

/// What `init` says where it asked before and the answer was not a yes.
const INIT_ASKED: &str = "\
summaries are not turned on; init asked once and does not ask again. `scribe summary on` asks";

/// What `init` says where it asks nobody.
const INIT_NOBODY: &str = "\
init did not ask about summaries, and nothing about them changed: it asks only at a terminal \
and without --json. `scribe summary on` asks; a script passes --summaries once the user has \
agreed";

/// What `init` says where the notice cannot be worded; why follows it.
const INIT_UNREADY: &str = "init did not ask about summaries, and nothing about them changed";

/// What `init` says after an answer that was not a yes.
const INIT_NO: &str = "\
summaries are not turned on, and init does not ask again; `scribe summary on` asks any time";

#[derive(Debug, Subcommand)]
pub(crate) enum SummariesCommand {
    /// Let Scribe summarise the chats you record, after asking
    ///
    /// Says what is sent and where, and asks. Only a yes turns summaries on; without a terminal
    /// to ask on it changes nothing unless --yes is passed.
    #[command(after_help = EXAMPLES)]
    On(OnArgs),
    /// Stop summarising a provider's chats
    ///
    /// Also stops Orbit's plugin from summarising this provider's chats. A request Orbit already
    /// holds may still go out.
    #[command(after_help = EXAMPLES)]
    Off(OffArgs),
    /// Choose which provider writes your profile, after asking
    ///
    /// Says what the writer reads, and asks: claude, codex or none. Without a terminal to ask
    /// on it changes nothing unless --writer is passed. No other provider ever writes the
    /// profile in the chosen one's place.
    #[command(after_help = PROFILE_EXAMPLES)]
    Profile(ProfileArgs),
}

#[derive(Debug, Args)]
pub(crate) struct ProfileArgs {
    /// The user's answer, without asking: claude-code, codex or none
    #[arg(long, value_name = "WRITER", value_parser = writer_parser)]
    pub(super) writer: Option<ProfileWriter>,
}

#[derive(Debug, Args)]
pub(crate) struct OffArgs {
    /// Also delete Scribe's sign-in copy (does not cancel the token)
    #[arg(long)]
    pub(super) forget_sign_in: bool,
}

#[derive(Debug, Args)]
pub(crate) struct OnArgs {
    /// Answer yes without being asked: the user has read what is sent and agreed
    #[arg(long)]
    pub(super) yes: bool,
}

/// `claude-code`, `codex` or `none`, and `claude` as the question says it;
/// anything else is a usage error (exit 2).
fn writer_parser(text: &str) -> Result<ProfileWriter, String> {
    writer_of(text).ok_or_else(|| String::from("expected claude-code, codex or none"))
}

/// The writer an answer names, in any case: `claude` or `claude-code`,
/// `codex`, or `none`.
pub(super) fn writer_of(answer: &str) -> Option<ProfileWriter> {
    match answer.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude-code" => Some(ProfileWriter::Provider(Provider::ClaudeCode)),
        "codex" => Some(ProfileWriter::Provider(Provider::Codex)),
        "none" => Some(ProfileWriter::Nobody),
        _ => None,
    }
}

pub(super) fn run(command: &SummariesCommand, ctx: &Context) -> Result<Output, CliError> {
    run_asking(command, ctx, &ask, &ask_hidden)
}

/// [`run`], with who is asked: `ask` gets the question and returns the
/// answer, or `None` when there is nobody to ask; `ask_token` does the
/// same for the token, which it reads without showing it. The question,
/// the reading of its answer and the write are joined here, so this is
/// what a test of a yes and a no goes through.
pub(super) fn run_asking(
    command: &SummariesCommand,
    ctx: &Context,
    ask: &dyn Fn(&str) -> std::io::Result<Option<String>>,
    ask_token: &dyn Fn(&str) -> std::io::Result<Option<Hidden>>,
) -> Result<Output, CliError> {
    if let SummariesCommand::Profile(args) = command {
        return profile(args, ctx, ask);
    }
    let provider = ctx.provider();
    // What holds for summaries written earlier is read once, before the
    // question and before the switch: it only words a text, and a read
    // error after the switch would hide that the switch was set.
    let forget_sign_in = matches!(command, SummariesCommand::Off(args) if args.forget_sign_in);
    let (on, earlier, sign_in) = match command {
        SummariesCommand::Off(_) | SummariesCommand::Profile(_) => (false, false, None),
        // A provider Scribe cannot summarise is refused below, with its
        // line in the audit log: nothing is read for it and nobody is asked.
        SummariesCommand::On(_) if !work::available(provider) => (true, false, None),
        SummariesCommand::On(args) => {
            let earlier = earlier(ctx)?;
            if !args.yes && !agreed(&question(earlier, work::daily_limit(ctx)?), ask)? {
                return unchanged(ctx);
            }
            (true, earlier, token_after_yes(ctx, ask_token)?)
        }
    };
    let (switched, notices) = set(ctx, on, earlier, forget_sign_in, sign_in)?;
    Ok(Output::Written {
        changed: changed(&switched),
        notices,
        record: Record::Summaries(Box::new(switched)),
    })
}

/// The token to save with the switch, asked for after the yes and after
/// everything that can refuse the switch by reading: nobody pastes a token
/// into a command that then refuses. What would refuse it does so in the
/// switch's own command, with its line in the audit log.
fn token_after_yes(
    ctx: &Context,
    ask_token: &dyn Fn(&str) -> std::io::Result<Option<Hidden>>,
) -> Result<Option<work::Typed>, CliError> {
    match work::token_to_ask_for(ctx, ctx.provider()) {
        Ok(Some((fault, file))) => token(&token_question(&fault, &file), ask_token),
        Ok(None) | Err(_) => Ok(None),
    }
}

/// Set the provider's switch, and say what it returned and what to tell
/// the user of it.
fn set(
    ctx: &Context,
    on: bool,
    earlier: bool,
    forget_sign_in: bool,
    sign_in: Option<work::Typed>,
) -> Result<(work::Switched, Vec<String>), CliError> {
    let provider = ctx.provider();
    let command = Command::Summaries {
        provider,
        on,
        forget_sign_in,
        sign_in,
    };
    let Outcome::Switched(switched) = exec(ctx, command)? else {
        unreachable!("a switch returns its own outcome")
    };
    // After the switch's own write has returned: a worker in a call sees
    // the switch only now, and ends.
    let folder_left = !on && work::folder_left_after_off(ctx);
    let reader = if on {
        Ok(None)
    } else {
        work::profile_reader(ctx, provider).map_err(|error| format_chain(&CliError::from(error)))
    };
    let notices = notices(on, earlier, folder_left, reader, &switched);
    Ok((switched, notices))
}

/// Whether a switch changed anything. A sign-in that was saved or removed
/// is a change, also where the switch stood as it stands: it is audited
/// with the switch.
fn changed(switched: &work::Switched) -> bool {
    switched.changed
        || switched.pause_ended
        || switched
            .sign_in
            .as_ref()
            .is_some_and(|sign_in| matches!(sign_in.state, "removed" | "saved"))
}

/// `scribe init`: its own work, and its report. In `--json` the report
/// says what init did about summaries, and nobody is asked anything; else
/// [`after_init`] follows once the report is out.
///
/// What `--summaries` cannot do is refused before anything is installed.
pub(super) fn init(args: &InitArgs, ctx: &Context, json: bool) -> Result<Output, CliError> {
    if args.summaries {
        let provider = ctx.provider();
        if !work::available(provider) {
            return Err(CliError::Usage(format!(
                "summaries are not available for {provider} chats yet, so --summaries cannot \
                 turn them on; nothing was installed. Run init without it"
            )));
        }
        // Reads everything that can refuse the switch.
        work::token_to_ask_for(ctx, provider)?;
    }
    let report = init::run(args, ctx)?;
    let summaries = if json {
        let nobody = init_asking(ctx, args.summaries, &|_| Ok(None), &|_| Ok(None))?;
        Some(Box::new(nobody))
    } else {
        None
    };
    Ok(Output::Init { report, summaries })
}

/// What `scribe init` does about summaries once its report is out and its
/// audit line is settled: whatever becomes of the question, also Ctrl-C,
/// init's own work stands and is on record.
///
/// # Errors
///
/// The answer's read error, or what `summary on` fails with.
pub(crate) fn after_init(yes: bool, ctx: &Context) -> Result<Output, CliError> {
    let summaries = init_asking(ctx, yes, &ask, &ask_hidden)?;
    Ok(Output::InitSummaries(Box::new(summaries)))
}

/// What `scribe init` does about summaries (docs/design/worker/2_design.md
/// §6, §9), with who is asked as [`run_asking`] has it. Only a yes turns
/// them on: `yes` is the script's, `--summaries`, and otherwise the user is
/// asked, with the notice of `summary on`. Nobody is asked for a provider
/// Scribe cannot summarise, where the switch was set before, where the
/// store holds a summary of one of the provider's chats, or where init
/// asked before. Enter, any other word and the end of input are an answer
/// that is not a yes: the switch stays as it was, and the store keeps that
/// init asked. An answer that never came, as after Ctrl-C, is not kept.
pub(super) fn init_asking(
    ctx: &Context,
    yes: bool,
    ask: &dyn Fn(&str) -> std::io::Result<Option<String>>,
    ask_token: &dyn Fn(&str) -> std::io::Result<Option<Hidden>>,
) -> Result<InitSummaries, CliError> {
    let provider = ctx.provider();
    let state = work::summaries(ctx, provider)?;
    let left = |asked, said: Option<String>| InitSummaries {
        asked,
        state,
        changed: false,
        switch: None,
        notices: said.into_iter().collect(),
    };
    if !work::available(provider) {
        let said = format!("summaries are not available for {provider} chats yet");
        return Ok(left(false, Some(said)));
    }
    let earlier = earlier(ctx)?;
    let mut asked = false;
    if !yes {
        let said = match state {
            "on" => return Ok(left(false, None)),
            "off" => Some(INIT_OFF),
            _ if earlier => Some(INIT_EARLIER),
            _ if work::asked_at_init(ctx, provider)? => Some(INIT_ASKED),
            _ => None,
        };
        if let Some(said) = said {
            return Ok(left(false, Some(String::from(said))));
        }
        // Init's own work does not depend on this setting, so a limit that
        // is none is said and not init's error.
        let limit = match work::daily_limit(ctx) {
            Ok(limit) => limit,
            Err(error) => {
                let why = format_chain(&CliError::from(error));
                return Ok(left(false, Some(format!("{INIT_UNREADY}: {why}"))));
            }
        };
        let answer = match ask(&question(false, limit)) {
            Ok(Some(answer)) => answer,
            Ok(None) => return Ok(left(false, Some(String::from(INIT_NOBODY)))),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => String::new(),
            Err(source) => {
                return Err(CliError::Read {
                    what: "the answer".into(),
                    source,
                });
            }
        };
        if !is_yes(&answer) {
            exec(ctx, Command::AskedAtInit { provider })?;
            return Ok(left(true, Some(String::from(INIT_NO))));
        }
        asked = true;
    }
    let sign_in = token_after_yes(ctx, ask_token)?;
    let (switched, notices) = set(ctx, true, earlier, false, sign_in)?;
    Ok(InitSummaries {
        asked,
        state: switched.summaries,
        changed: changed(&switched),
        switch: Some(Box::new(switched)),
        notices,
    })
}

/// `summary profile`: the answer of `--writer`, or the one `ask` gets,
/// recorded as the profile's writer. The provider the command line names
/// has no part in it.
fn profile(
    args: &ProfileArgs,
    ctx: &Context,
    ask: &dyn Fn(&str) -> std::io::Result<Option<String>>,
) -> Result<Output, CliError> {
    let writer = match args.writer {
        Some(writer) => writer,
        None => answered(ask)?,
    };
    let Outcome::Chosen(chosen) = exec(ctx, Command::Profile { writer })? else {
        unreachable!("a choice returns its own outcome")
    };
    let mut notices = Vec::new();
    if !chosen.changed {
        notices.push(String::from("nothing changed"));
    }
    notices.push(match (&chosen.detail, writer) {
        (Some(detail), _) => detail.clone(),
        (None, ProfileWriter::Nobody) => String::from(NOBODY_WRITES),
        (None, ProfileWriter::Provider(provider)) => format!(
            "{provider}'s worker writes the profile, once a week, and no other provider does"
        ),
    });
    Ok(Output::Written {
        changed: chosen.changed,
        notices,
        record: Record::ProfileWriter(Box::new(chosen)),
    })
}

/// Ask who writes the profile and return the answer. An empty line is
/// none, the default. With no terminal to ask on nothing is asked and the
/// command is refused, naming the flag that answers (STD-01 R27). An
/// answer that names none of the three changes nothing either: it is not
/// taken for none, which would be recorded as the user's choice.
fn answered(
    ask: &dyn Fn(&str) -> std::io::Result<Option<String>>,
) -> Result<ProfileWriter, CliError> {
    let answer = ask(PROFILE_QUESTION)
        .map_err(|source| CliError::Read {
            what: "the answer".into(),
            source,
        })?
        .ok_or_else(|| {
            CliError::Usage(String::from(
                "summary profile asks before one provider reads chats you had with another, \
                 and there is no terminal to ask on; nothing changed. Pass --writer \
                 claude-code, codex or none once the user has chosen",
            ))
        })?;
    if answer.trim().is_empty() {
        return Ok(ProfileWriter::Nobody);
    }
    writer_of(&answer).ok_or_else(|| {
        CliError::Usage(String::from(
            "the answer was not claude, codex or none; nothing changed",
        ))
    })
}

/// What an off says: what stops for `provider`'s chats, and what goes on.
/// The profile is written from all recorded chats, so where another
/// provider, `reader`, writes it, it still reads these. When the profile
/// writer cannot be read, report the uncertainty instead of promising
/// that nobody reads them.
fn off_notice(provider: &str, reader: &Result<Option<Provider>, String>) -> String {
    let stops = match reader {
        Ok(None) => String::from("nothing more is prepared or sent for its chats"),
        Ok(Some(reader)) => format!(
            "its chats are no longer summarised, but {reader} still reads some of their text: it \
             writes your weekly profile from all recorded chats. `scribe summary profile \
             --writer none` stops that"
        ),
        Err(why) => format!(
            "its chats are no longer summarised, but Scribe could not check whether another \
             provider still reads some of their text for your weekly profile ({why}). Run \
             `scribe summary profile --writer none` to stop profile reads"
        ),
    };
    format!(
        "summaries are off for {provider}: {stops}. Other providers go on as their own switches \
         say. {OFF_NOTICE}"
    )
}

/// What a switch says after it was set: where it stands, what became of
/// the timer's job, and what the command found on the way. `folder_left`
/// is whether an off could not remove the working folder of a run, and
/// `reader` the provider that writes the profile from these chats too,
/// after an off (or why that could not be checked).
pub(super) fn notices(
    on: bool,
    earlier: bool,
    folder_left: bool,
    reader: Result<Option<Provider>, String>,
    switched: &work::Switched,
) -> Vec<String> {
    let timer = &switched.timer;
    let mut notices = vec![match (on, timer.state) {
        (false, _) => off_notice(switched.provider, &reader),
        (true, "loaded") => String::from(ON_NOTICE),
        // A load that failed is the error this command ends with, so the
        // notice says only where the switch stands.
        (true, _) if timer.failed => String::from("summaries are on"),
        (true, _) => format!("{ON_NO_TIMER}: {}", why(timer)),
    }];
    if !on && timer.code.is_some() && !timer.failed {
        notices.push(format!("the timer's job was not unloaded: {}", why(timer)));
    }
    if let Some(recorded) = &switched.recorded {
        notices.push(recorded_notice(recorded));
    }
    if timer.state == "loaded" && !switched.timer_lacks.is_empty() {
        notices.push(lacks_notice(&switched.timer_lacks));
    }
    if switched.timer_stops_at_logout {
        notices.push(String::from(STOPS_AT_LOGOUT));
    }
    if folder_left {
        notices.push(String::from(FOLDER_LEFT));
    }
    if earlier {
        notices.push(EARLIER.replace('\n', " "));
    }
    let state = switched.sign_in.as_ref().map(|sign_in| sign_in.state);
    if switched.pause_ended {
        notices.push(String::from(PAUSE_ENDED));
    } else if !switched.changed && !matches!(state, Some("removed" | "saved")) {
        notices.insert(0, String::from("nothing changed"));
    }
    if let Some(sign_in) = &switched.sign_in {
        notices.push(sign_in_notice(switched.provider, sign_in, timer.failed));
    }
    notices
}

/// What a switch says of Scribe's own sign-in. After `summary on`: that
/// the pasted token is saved and how to try it, or that there is no usable
/// sign-in, with its code and the step. After `summary off
/// --forget-sign-in`: what became of the file, and that the token itself is
/// not cancelled.
fn sign_in_notice(provider: &str, sign_in: &work::OwnSignIn, timer_failed: bool) -> String {
    let said = |text: &Option<String>| text.clone().unwrap_or_default();
    let file = match sign_in.state {
        "saved" => {
            return format!(
                "{}, as Scribe's own sign-in: `scribe status --check` tries it with one call",
                said(&sign_in.detail)
            );
        }
        "unusable" => {
            let base = format!(
                "Scribe has no usable sign-in, so no worker summarises ({}): {}",
                sign_in.code.unwrap_or_default(),
                said(&sign_in.detail)
            );
            match sign_in.fix.as_deref() {
                Some(fix) if !fix.is_empty() => {
                    return format!("{base}; {fix}");
                }
                _ => {
                    return base;
                }
            }
        }
        "removed" => "Scribe's copy of the sign-in is deleted",
        // The timer error takes precedence at exit. Give the removal step here
        // only when the final error will not give it.
        "left" if timer_failed => {
            return format!(
                "Scribe's copy of the sign-in is not deleted ({}): {}. {}. {}",
                sign_in.code.unwrap_or_default(),
                said(&sign_in.detail),
                said(&sign_in.fix),
                work::NOT_CANCELLED
            );
        }
        "left" => "Scribe's copy of the sign-in is not deleted",
        // There is no token of this provider to speak of: another
        // provider's sign-in may lie there, untouched.
        _ if provider != scribe_core::Provider::ClaudeCode.as_str() => {
            return format!("Scribe keeps no sign-in for {provider}, so none was deleted");
        }
        _ => "Scribe holds no sign-in, so none was deleted",
    };
    format!("{file}. {}", work::NOT_CANCELLED)
}

/// What stands in a timer's way and what to do, in one line.
fn why(timer: &work::TimerState) -> String {
    match (timer.detail.as_deref(), timer.fix.as_deref()) {
        (Some(detail), Some(fix)) => format!("{detail}; {fix}"),
        (Some(text), None) | (None, Some(text)) => text.to_owned(),
        (None, None) => String::new(),
    }
}

/// What `summary on` recorded for the worker's runs: the command may be
/// run from a shell with other settings than the user's usual one, so it
/// names each path it took.
fn recorded_notice(recorded: &work::Recorded) -> String {
    let launcher = recorded.launcher.as_deref().map_or_else(
        || {
            String::from(
                "no `claude` program is on PATH by a full path here, so a worker ends with \
                 provider_missing",
            )
        },
        |launcher| format!("`claude` at {launcher}"),
    );
    let paths: String = recorded
        .paths
        .iter()
        .map(|found| format!("; {}={}", found.name, found.path))
        .collect();
    format!(
        "recorded for the worker's runs: {launcher}{paths}. The timer's job has these and no \
         other setting of this shell; run `scribe summary on` again to record them anew"
    )
}

/// What the timer's worker will lack of `[redact] env`, and the three ways
/// out, the one without a price first.
fn lacks_notice(names: &[String]) -> String {
    let give = if cfg!(target_os = "macos") {
        "launchctl setenv <NAME> <value>"
    } else {
        "systemctl --user set-environment <NAME>=<value>"
    };
    format!(
        "[redact] env names {}, which the timer's worker does not have: it stores nothing and \
         ends with redact_env_unset. Run `scribe summary run` yourself from a shell that has every \
         name; or give them to the service manager (`{give}`), where every program of your \
         session can read them; or take them out of [redact] env, and Scribe no longer masks \
         their values",
        names.join(", ")
    )
}

/// Whether the store holds a summary of one of this provider's chats.
fn earlier(ctx: &Context) -> Result<bool, CliError> {
    Ok(work::summarised(ctx, ctx.provider())?)
}

/// What `summary on` tells the user before it asks, with the daily
/// limit in force. It says only what this build does.
fn notice(daily_limit: u32) -> String {
    format!(
        "\
Scribe can summarise the chats you record with /scribe on. It sends their
text to Anthropic with a sign-in you create for Scribe, using a small model,
up to {daily_limit} times a day. It counts toward your plan. Once a week it also sends
your profile, saved preferences and recent summaries, with some of your
messages. A timer that Scribe installs for your account starts `scribe summary run`
every five minutes. Turn it off any time with `scribe summary off`."
    )
}

/// What is printed before the answer is read: the notice, what holds for
/// summaries written `earlier` where the store has one, and the question.
pub(super) fn question(earlier: bool, daily_limit: u32) -> String {
    let notice = notice(daily_limit);
    if earlier {
        format!("{notice}\n{EARLIER}\n{QUESTION}")
    } else {
        format!("{notice}\n{QUESTION}")
    }
}

/// What is printed before the token is read: the notice, where the token
/// is saved or what it replaces at `file`, the way out, and the prompt. `fault` is why
/// there is no sign-in yet.
pub(super) fn token_question(fault: &work::SignInFault, file: &std::path::Path) -> String {
    let place = if fault.code == "signin_missing" {
        format!("It is saved in {}", file.display())
    } else {
        format!("{}: the token you paste replaces it", fault.detail)
    };
    format!("{TOKEN_NOTICE}\n{place}.\n{TOKEN_PROMPT}")
}

/// Ask for the token without showing it. `None` where there is nobody to
/// ask: nothing is printed and nothing is read, and the switch goes on
/// without a sign-in, which its notices then name with the step by hand.
/// No flag takes the token (§4), so there is none to name (STD-01 R27).
fn token(
    question: &str,
    ask_token: &dyn Fn(&str) -> std::io::Result<Option<Hidden>>,
) -> Result<Option<work::Typed>, CliError> {
    let answer = ask_token(question).map_err(|source| CliError::Read {
        what: "the token".into(),
        source,
    })?;
    Ok(answer.map(|hidden| match hidden {
        Hidden::Line(line) => work::Typed::line(line),
        Hidden::MoreThanOneLine => work::Typed::more_than_one_line(),
    }))
}

/// Ask, and return whether the answer was a yes. With no terminal to ask on
/// nothing is asked and the command is refused, naming the flag that
/// answers (STD-01 R27).
fn agreed(
    question: &str,
    ask: &dyn Fn(&str) -> std::io::Result<Option<String>>,
) -> Result<bool, CliError> {
    let answer = ask(question)
        .map_err(|source| CliError::Read {
            what: "the answer".into(),
            source,
        })?
        .ok_or_else(|| {
            CliError::Usage(String::from(
                "summary on asks before it sends chat text anywhere, and there is no terminal \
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
            timer: work::TimerState::read(ctx),
            recorded: None,
            timer_lacks: Vec::new(),
            timer_stops_at_logout: false,
            sign_in: None,
        })),
        notices: vec![String::from("nothing changed"), String::from(stands)],
    })
}
