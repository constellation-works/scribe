//! Antigravity lifecycle adapter (ORB-29934). Antigravity's native plugin
//! runs `scribe --provider antigravity hook <event>` for `SessionStart`,
//! `PreInvocation` (the `user-prompt-submit` verb) and `Stop`, each with a
//! camelCase payload ([`AntigravityPayload`]).
//!
//! The payload is a claim, not authority (STD-05 R1). `lastUserInput` is
//! never acted on: a `PreInvocation` turn counts only once the checked
//! conversation log's last host-attributed `<USER_REQUEST>` has the same
//! text, and the words applied are the log's. An unverified prompt that
//! carries a scribe line is refused and left to `Stop`, which replays the
//! log's typed turns, as the Codex adapter does.
//!
//! `PreInvocation` runs once per model invocation of a turn. The session's
//! ingestion cursor (the id of the last typed turn processed, ids only)
//! makes every turn apply once: a later invocation of the same turn finds
//! the cursor on it and replies with nothing. `Stop` hands off the turn's
//! `#scribe` markers only when `continuationActive` is false, so the
//! continuation it asks for never asks for another.
//!
//! A typed input whose step number stands on more than one row of the log
//! is kept and is no proof of what the user typed
//! ([`transcript::antigravity::read`]). The cursor walks it like a turn and
//! runs no line of it; the hook that passes the last such text of a step
//! tells the agent, once. A `Stop` that may not ask (`continuationActive`)
//! stops before that text, so the next hook tells it.
//!
//! A typed input the log holds shortened is kept the same way: what was cut
//! out is not known, so no line of it is run and it is not saved. The hook
//! that passes it says so once if the chat is recorded or the retained
//! text contains a Scribe line. A Scribe line in the claimed prompt also
//! counts, at `PreInvocation` and at `Stop` alike, when that prompt
//! corresponds to the last user input in the log and that input is
//! shortened.
//!
//! When a repeated step closes, the hook combines its notice with any
//! qualifying shortening, including one skipped before the replay boundary
//! ([`skipped_shortening`]). A skipped input qualifies if the chat is
//! recorded or the retained text contains a Scribe line.
//! `repeated_and_shortened_step` says no text of the step counts as typed
//! from now on, the shortened text is not recorded, and what mattered is
//! to be sent again in shorter messages. `PreInvocation` populates both
//! `HookReply.message` and `HookReply.context`, or appends the notice to
//! `block` when a scribe line ends the prompt; `Stop` populates
//! `HookReply.context` only. A `Stop` that may not ask also breaks before
//! passing a qualifying shortened row of a step that is still open, so
//! the next hook sees both rows together.
//!
//! A transcript that cannot be read is passed over in silence, with no
//! audit failure, when the chat is not recorded and the prompt asks
//! nothing of scribe: `PreInvocation` runs at every model step, so telling
//! such a chat at every step would bury a real failure. A prompt with a
//! scribe line, and any recorded chat, still hears the reason. When the
//! named `transcript_full.jsonl` is past the 64 MiB bound and the
//! `transcript.jsonl` in the same folder passes the same checks within
//! the bound, that log is read instead; a plain log that fails a check is
//! refused and never read.

use scribe_tools::marker::control::{command_text, is_control};
use scribe_tools::origin::{PromptClaims, prompt_agent_originated};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;

use super::ReadPast;
use super::codex::{applies, needs_scribe};
use super::reply::{HookPortError, HookReply, PROVENANCE_FAILED};
use super::stop::{self, StopInput};
use super::user_prompt_submit::{self, EVENT, PromptInput, mark_echoes};
use crate::app::group;
use crate::app::group::{HookError, LostTurn};
use crate::app::session::typed;
use crate::runtime::audit::HookOutcome;
use crate::runtime::{Ctx, Unreadable};
use crate::store::NewMessage;
use crate::transcript::Message;
use crate::transcript::antigravity::{Input, Unproven};
use crate::{Label, Provider, SessionId, Speaker};

/// The fields of an Antigravity hook payload scribe uses; the rest
/// (`artifactDirectoryPath`, `modelName`, `invocationNum`, ...) are ignored.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntigravityPayload {
    /// The conversation, as the session id.
    #[serde(default)]
    pub conversation_id: Option<String>,
    /// The workspace roots, the first standing in for a missing `cwd`.
    #[serde(default)]
    pub workspace_paths: Vec<String>,
    /// The conversation log.
    #[serde(default)]
    pub transcript_path: Option<PathBuf>,
    /// The user's last input, as the host claims it.
    #[serde(default)]
    pub last_user_input: Option<String>,
    /// The hook event the payload names.
    #[serde(default)]
    pub hook_event_name: Option<String>,
    /// The working directory.
    #[serde(default)]
    pub cwd: Option<String>,
    /// `Stop`: whether this stop ends a continuation a hook asked for.
    #[serde(default)]
    pub continuation_active: bool,
}

impl AntigravityPayload {
    /// The working directory: `cwd`, else the first workspace path.
    #[must_use]
    pub fn cwd(&self) -> Option<&str> {
        self.cwd
            .as_deref()
            .filter(|cwd| !cwd.trim().is_empty())
            .or_else(|| self.workspace_paths.first().map(String::as_str))
    }
}

/// What the adapter runs on: `PreInvocation` or `Stop`.
pub struct AntigravityInput<'i, E> {
    /// `Stop`, else `PreInvocation` (the `UserPromptSubmit` verb).
    pub stop: bool,
    /// The decoded payload.
    pub payload: &'i AntigravityPayload,
    /// The provider whose hook this is.
    pub provider: Provider,
    /// This host, as records name it.
    pub host: Label,
    /// Reads a named session's past transcript for `/scribe group add`.
    pub read_past: ReadPast<'i, E>,
}

/// A refusal: nothing recorded, `reason` told to the user. A prompt's
/// refusal also reaches the agent; a `Stop` refusal never asks it to
/// continue.
#[must_use]
pub fn refused(event: &'static str, reason: &str) -> HookReply {
    let text = format!("scribe: not recorded — {reason}");
    HookReply {
        event,
        message: Some(text.clone()),
        context: (event == EVENT).then_some(text),
        block: None,
        outcomes: vec![HookOutcome {
            target: None,
            error_code: Some(PROVENANCE_FAILED),
        }],
    }
}

fn silent(event: &'static str, outcomes: Vec<HookOutcome>) -> HookReply {
    HookReply {
        event,
        message: None,
        context: None,
        block: None,
        outcomes,
    }
}

/// What the agent is told when the cursor passes the last text of step
/// `step` that is kept without standing. It names no text of the chat.
fn repeated_step(step: u64) -> String {
    format!(
        "scribe: step {step} of this chat was written more than once, so no text of that step \
         counts as typed by the user from now on. What Scribe did for a text of that step before \
         stays done. A text it had not handled by then did nothing: no approval, instruction or \
         /scribe line in it had an effect. If it mattered, it has to be typed again."
    )
}

/// The notice when the cursor passes a typed input the log holds shortened. It
/// names no text of the chat. One reply sends it to one destination: the user
/// as the blocking reply when a Scribe line ends the prompt, the agent as a
/// nonblocking system message when the prompt passes, or the agent as the
/// `Stop` continuation reason.
fn shortened_step(step: u64) -> String {
    format!(
        "scribe: the message at step {step} of this chat is not recorded. Antigravity keeps it \
         shortened in the log Scribe can read, so its text there is not all the user typed. No \
         approval, instruction or /scribe line in it had an effect. If it mattered, send it \
         again in shorter messages."
    )
}

/// The notice when the cursor passes the last text of a step that was written
/// more than once and holds a qualifying shortened input. It names no text of
/// the chat. One reply sends it to one destination: the user as the blocking
/// reply when a Scribe line ends the prompt, the agent as a nonblocking system
/// message when the prompt passes, or the agent as the `Stop` continuation
/// reason.
fn repeated_and_shortened_step(step: u64) -> String {
    format!(
        "scribe: step {step} of this chat was written more than once and holds a message \
         Antigravity keeps shortened in the log Scribe can read, so no text of that step counts \
         as typed by the user from now on and the shortened text is not recorded. What Scribe \
         did for a text of that step before stays done. A text it had not handled by then did \
         nothing: no approval, instruction or /scribe line in it had an effect. If it mattered, \
         send it again in shorter messages."
    )
}

/// Whether scribe saves this chat's turns now: its switch is on, or it is
/// an active member of an open group.
fn recorded<E: HookPortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
) -> Result<bool, HookError<E>> {
    Ok(typed::recorded(ctx.store, provider, session)? || group::records_turns(ctx.store, session)?)
}

/// Whether the prompt the host claims is the input the log holds shortened
/// as `kept`: longer, with the same start.
fn shortens(kept: &Unproven, claimed: &str) -> bool {
    let (kept_text, claimed) = (kept.text.trim(), claimed.trim());
    let start: String = kept_text.chars().take(256).collect();
    kept.shortened && claimed.len() > kept_text.len() && claimed.starts_with(&start)
}

/// Whether the prompt the host claims corresponds to the last input the log
/// holds as `kept`: the same text, or the full form of the shortened text.
fn corresponds(kept: &Unproven, claimed: &str) -> bool {
    kept.text.trim() == claimed.trim() || shortens(kept, claimed)
}

/// Consult only the closing step's skipped inputs. With no cursor the
/// entire prefix is history. With a cursor, include an earlier cut in
/// the first repeat, but never reopen a step already repeated before the
/// cursor or a cut at the cursor itself. A startup anchor there looks
/// exactly like a hook that just gave the shortening notice.
fn skipped_shortening<E: HookPortError>(
    skipped: &[Input<'_>],
    cursor: Option<&str>,
    step: u64,
    recorded: impl FnOnce() -> Result<bool, HookError<E>>,
) -> Result<bool, HookError<E>> {
    let rows = skipped.iter().filter_map(|input| match input {
        Input::Unproven(row) if row.step == step => Some(*row),
        Input::Typed(_) | Input::Unproven(_) => None,
    });
    let mut shortened = false;
    let mut has_line = false;
    for (index, row) in rows.enumerate() {
        if cursor.is_some_and(|id| row.id == id || index > 0) {
            return Ok(false);
        }
        if row.shortened {
            shortened = true;
            // The outer newlines of a wrapped request are not part of its lines.
            has_line |= needs_scribe(row.text.trim());
        }
    }
    Ok(shortened && (has_line || recorded()?))
}

/// What the hook saves of the texts kept without standing: the user's words
/// under the save's own exclusions. A saved text proves nothing. A shortened
/// one is not the user's whole words and is not saved.
fn kept_messages(session: &SessionId, kept: &[Unproven]) -> Vec<NewMessage> {
    let texts: Vec<Message> = kept
        .iter()
        .filter(|kept| !kept.shortened)
        .map(|kept| Message {
            uuid: kept.id.clone(),
            role: Speaker::User,
            at: kept.at,
            blocks: vec![kept.text.clone()],
            provider: Provider::Antigravity,
        })
        .collect();
    group::group_messages(session, texts.iter())
}

/// Move the session's cursor to the typed input `input`.
fn pass<E: HookPortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    input: &str,
    outcomes: &mut Vec<HookOutcome>,
) -> Result<(), HookError<E>> {
    ctx.store.write(|tx| {
        tx.sessions().change_control(|state| {
            if let Some(switch) = state.sessions.get_mut(session) {
                switch.provider = provider;
            }
            state
                .codex_cursors
                .insert(session.clone(), input.to_owned());
        })
    })?;
    outcomes.push(HookOutcome {
        target: Some(format!("session:{session}")),
        error_code: None,
    });
    Ok(())
}

/// Ingest an Antigravity `PreInvocation` or `Stop` hook.
///
/// # Errors
///
/// [`HookError`]: a store error, an unreadable transcript, or a port.
pub fn run<E: HookPortError>(
    ctx: &Ctx<'_, E>,
    input: AntigravityInput<'_, E>,
) -> Result<HookReply, HookError<E>> {
    let AntigravityInput {
        stop,
        payload,
        provider,
        host,
        read_past,
    } = input;
    let name = if stop { "Stop" } else { EVENT };
    let claimed = payload.last_user_input.as_deref().unwrap_or_default();
    let Some(id) = payload
        .conversation_id
        .as_deref()
        .and_then(|id| id.parse::<SessionId>().ok())
    else {
        return Ok(refused(
            name,
            "Antigravity hook requires a valid conversationId; nothing changed",
        ));
    };
    let Some(path) = payload.transcript_path.as_deref() else {
        return Ok(refused(
            name,
            "Antigravity supplied no transcriptPath; recording is unavailable",
        ));
    };
    let checked = match ctx.transcripts.antigravity_hook(path, &id) {
        Ok(Some(checked)) => checked,
        unavailable => {
            // A prompt that asks nothing of Scribe needs no notice unless
            // the session or its current group seat would record turns.
            if !needs_scribe(claimed) && !recorded(ctx, provider, &id)? {
                return Ok(silent(name, Vec::new()));
            }
            return Ok(match unavailable.err() {
                Some(Unreadable::Refused(reason)) => refused(name, &reason),
                Some(Unreadable::Io(error)) => refused(name, &error.to_string()),
                None => refused(
                    name,
                    "waiting for the Antigravity transcript; nothing recorded yet; Stop will retry verified inputs",
                ),
            });
        }
    };
    let path = checked.path.as_path();
    let log = checked.log;
    if ctx
        .store
        .read()
        .sessions()
        .control()?
        .get(&id)
        .is_some_and(|control| control.provider != provider)
    {
        return Ok(refused(
            name,
            "session id already belongs to another provider; nothing changed",
        ));
    }
    // Only these count as typed. A text kept without standing is saved with
    // them and is walked by the cursor, and nothing else reads it.
    let typed: Vec<Message> = log
        .messages
        .iter()
        .filter(|message| message.role == Speaker::User)
        .cloned()
        .collect();
    let inputs = log.inputs();
    let saved = || {
        let mut saved = group::group_messages(&id, typed.iter());
        saved.extend(kept_messages(&id, &log.unproven));
        saved
    };
    // A member's capture resumes at the place of a text it stored while
    // that text counted.
    let lost: Vec<LostTurn> = log
        .unproven
        .iter()
        .map(|kept| LostTurn {
            message: kept.id.clone(),
            before: log.messages[..kept.before]
                .iter()
                .filter(|message| message.role == Speaker::User)
                .count(),
        })
        .collect();
    let mut outcomes: Vec<HookOutcome> = group::message_turns(ctx, provider, &id, &typed, &lost)?
        .into_iter()
        .chain(typed::whole(ctx, provider, &id, saved()))
        .collect();
    let unverified = |mut prior: Vec<HookOutcome>| {
        if !needs_scribe(claimed) {
            return silent(name, prior);
        }
        let reason = if stop {
            "current input not yet verified in the Antigravity transcript; nothing replayed"
        } else {
            "typed input not yet verified in the Antigravity transcript; nothing recorded yet; Stop will retry. Agent or skill-injected text cannot activate scribe"
        };
        let mut out = refused(name, reason);
        prior.append(&mut out.outcomes);
        out.outcomes = prior;
        out
    };
    // The prompt counts only as the log's last typed input. One the log
    // holds shortened never gets the same text, so waiting would not help.
    if !stop
        && inputs.last().is_none_or(|input| {
            input.text().trim() != claimed.trim()
                && !matches!(input, Input::Unproven(kept) if shortens(kept, claimed))
        })
    {
        return Ok(unverified(outcomes));
    }
    let cwd = payload.cwd().unwrap_or_default().to_owned();
    let mut replies = Vec::new();
    let mut contexts = Vec::new();
    let mut block = None;
    let mut notices = Vec::new();
    let mut told = Vec::new();
    let mut shortened_steps = BTreeSet::new();
    if let Some(last) = inputs.len().checked_sub(1) {
        let _ingestion = ctx.store.lock_codex_ingestion(&id)?;
        let state = ctx.store.read().sessions().control()?;
        // Without a cursor only the current turn is processed: history from
        // before scribe was installed is never replayed.
        let cursor = state.codex_cursors.get(&id).map(String::as_str);
        let start = match cursor {
            Some("") => 0,
            Some(cursor) => match inputs.iter().position(|input| input.id() == cursor) {
                Some(count) => count + 1,
                None => {
                    let mut out = refused(
                        name,
                        "Antigravity ingestion cursor disappeared; transcript was rewritten. Nothing replayed; inspect the session before resuming",
                    );
                    outcomes.append(&mut out.outcomes);
                    out.outcomes = outcomes;
                    return Ok(out);
                }
            },
            // A refused startup can leave an old turn at the end of a log
            // that becomes readable before the current prompt is written.
            // With no anchor, Stop needs the same match as PreInvocation.
            None if stop
                && matches!(inputs[last], Input::Typed(_))
                && inputs[last].text().trim() != claimed.trim() =>
            {
                return Ok(unverified(outcomes));
            }
            None => last,
        };
        for (index, input) in inputs.iter().enumerate().skip(start) {
            let turn = match input {
                Input::Typed(turn) => turn,
                // No line of it is run or echoed; the cursor moves past it.
                Input::Unproven(kept) => {
                    // The claim's line counts only when the claim is the
                    // last input the log holds, shortened or in full, at
                    // `PreInvocation` and `Stop` alike.
                    let qualifies_shortened = kept.shortened
                        && (needs_scribe(kept.text.trim())
                            || (index == last
                                && needs_scribe(claimed)
                                && corresponds(kept, claimed))
                            || recorded(ctx, provider, &id)?);
                    let notice = if kept.repeated {
                        if qualifies_shortened {
                            shortened_steps.insert(kept.step);
                        }
                        if !log.closes_step(kept) {
                            // A Stop that may not ask leaves a qualifying
                            // shortened text of an open repeated step to the
                            // next hook so it is reported when the step closes.
                            if qualifies_shortened && stop && payload.continuation_active {
                                break;
                            }
                            None
                        } else if shortened_steps.remove(&kept.step)
                            || skipped_shortening(&inputs[..start], cursor, kept.step, || {
                                recorded(ctx, provider, &id)
                            })?
                        {
                            Some((true, repeated_and_shortened_step(kept.step)))
                        } else {
                            Some((false, repeated_step(kept.step)))
                        }
                    } else {
                        qualifies_shortened.then(|| (true, shortened_step(kept.step)))
                    };
                    if let Some((tell_user, notice)) = notice {
                        // A Stop that may not ask leaves it to the next hook.
                        if stop && payload.continuation_active {
                            break;
                        }
                        // The user can send a shortened message again; Stop has
                        // no user channel.
                        if tell_user && !stop {
                            told.push(notice.clone());
                        }
                        notices.push(notice);
                    }
                    pass(ctx, provider, &id, &kept.id, &mut outcomes)?;
                    continue;
                }
            };
            let text = turn.text();
            // Antigravity surrounds USER_REQUEST content with newlines. Strip
            // that outer whitespace for control parsing, keeping inner lines.
            let prompt = text.trim();
            if applies(prompt) {
                let typed_source = Value::from("typed");
                let claims = PromptClaims {
                    source: Some(&typed_source),
                    ..PromptClaims::default()
                };
                let command = command_text(prompt);
                let reply = user_prompt_submit::run(
                    ctx,
                    &PromptInput {
                        session: &id,
                        transcript_path: path,
                        cwd: &cwd,
                        prompt: &command,
                        agent_originated: prompt_agent_originated(&claims, &command),
                        provider,
                        host: host.clone(),
                    },
                    &mut *read_past,
                )?;
                let failed = reply.outcomes.iter().any(|outcome| {
                    matches!(
                        outcome.error_code,
                        Some("io_error" | "store_locked" | "redact_env_unset" | "config_invalid")
                    )
                });
                replies.extend(reply.message);
                contexts.extend(reply.context);
                // Only the prompt being submitted is terminated; a replayed
                // turn's control answer is reported instead.
                match reply.block {
                    Some(reason) if !stop && index == last => block = Some(reason),
                    Some(reason) => replies.push(reason),
                    None => {}
                }
                outcomes.extend(reply.outcomes);
                if failed {
                    break;
                }
            }
            // Stop skips a control turn, so echoing its markers here would
            // promise a hand-off that never happens.
            if !stop && index == last && !is_control(prompt) {
                for (echo, context) in mark_echoes(&text) {
                    replies.push(echo);
                    contexts.push(context);
                }
            }
            pass(ctx, provider, &id, &turn.uuid, &mut outcomes)?;
        }
    }
    // The replayed turns may have switched the chat on.
    outcomes.extend(typed::whole(ctx, provider, &id, saved()));
    // A prompt that a Scribe line ends never reaches the agent, so the user
    // reads the notice there.
    match block.as_mut() {
        Some(reason) if !notices.is_empty() => {
            *reason = format!("{reason}\n{}", notices.join("\n"));
        }
        Some(_) => {}
        None => replies.extend(told),
    }
    contexts.extend(notices.iter().cloned());
    let mut context = (!contexts.is_empty()).then(|| contexts.join("\n"));
    if stop {
        let reply = stop::run(
            ctx,
            StopInput {
                session: &id,
                transcript_path: path,
                cwd: Some(cwd).filter(|cwd| !cwd.is_empty()),
                provider,
                host,
                hand_off: !payload.continuation_active,
            },
        )?;
        replies.extend(reply.message);
        // Only the hand-over and an input without standing that is told ask
        // the agent to continue.
        let asked: Vec<String> = notices.into_iter().chain(reply.context).collect();
        context = (!asked.is_empty()).then(|| asked.join("\n"));
        outcomes.extend(reply.outcomes);
    }
    Ok(HookReply {
        event: name,
        message: (!replies.is_empty()).then(|| replies.join("\n")),
        context,
        block,
        outcomes,
    })
}
