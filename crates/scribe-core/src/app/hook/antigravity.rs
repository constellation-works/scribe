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
//! that passes it says so, once, where the chat is recorded or a scribe line
//! was in it.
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

use scribe_tools::marker::control::command_text;
use scribe_tools::origin::{PromptClaims, prompt_agent_originated};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

use super::ReadPast;
use super::codex::{applies, needs_scribe};
use super::reply::{HookPortError, HookReply, PROVENANCE_FAILED};
use super::stop::{self, StopInput};
use super::user_prompt_submit::{self, EVENT, PromptInput, mark_echoes};
use crate::app::group;
use crate::app::group::{HookError, LostTurn};
use crate::app::session::typed;
use crate::runtime::audit::HookOutcome;
use crate::runtime::{Ctx, TranscriptState};
use crate::store::NewMessage;
use crate::transcript::antigravity::{Input, Unproven};
use crate::transcript::{self, Message};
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

/// [`typed::whole`] saves a switched-on chat. An open group can also
/// capture its member's turns independently of the session switch.
fn recorded<E: HookPortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
) -> Result<bool, HookError<E>> {
    let read = ctx.store.read();
    let switched_on = read
        .sessions()
        .control()?
        .get(session)
        .is_some_and(|control| control.on && control.provider == provider);
    Ok(switched_on
        || read
            .groups()
            .read_rows(|rows| Ok(rows.capture_state(session)?.is_some()))?)
}

/// The `transcript.jsonl` beside a named `transcript_full.jsonl`, in the
/// same folder the payload named.
fn plain_sibling(path: &Path) -> Option<PathBuf> {
    (path.file_name().and_then(|name| name.to_str()) == Some("transcript_full.jsonl"))
        .then(|| path.with_file_name("transcript.jsonl"))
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

/// What the user and the agent are told when the cursor passes a typed input
/// the log holds shortened. It names no text of the chat.
fn shortened_step(step: u64) -> String {
    format!(
        "scribe: the message at step {step} of this chat is not recorded. Antigravity keeps it \
         shortened in the log Scribe can read, so its text there is not all the user typed. No \
         approval, instruction or /scribe line in it had an effect. If it mattered, send it \
         again in shorter messages."
    )
}

/// Whether the prompt the host claims is the input the log holds shortened
/// as `kept`: longer, with the same start.
fn shortens(kept: &Unproven, claimed: &str) -> bool {
    let (kept_text, claimed) = (kept.text.trim(), claimed.trim());
    let start: String = kept_text.chars().take(256).collect();
    kept.shortened && claimed.len() > kept_text.len() && claimed.starts_with(&start)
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
    // A chat that asks nothing of scribe and is not recorded is passed
    // over in silence when its transcript cannot be read, as a missing
    // transcript already is at `PreInvocation`: no reply, no audit
    // failure. A scribe line, or a recorded chat, still hears the reason.
    let passed_over = |ctx: &Ctx<'_, E>| -> Result<bool, HookError<E>> {
        Ok(!needs_scribe(claimed) && !recorded(ctx, provider, &id)?)
    };
    let mut fallback: Option<PathBuf> = None;
    match ctx.transcripts.check(provider, path, &id) {
        Ok(TranscriptState::Present) => {}
        Ok(TranscriptState::Missing) => {
            if !needs_scribe(claimed) && (!stop || !recorded(ctx, provider, &id)?) {
                return Ok(silent(name, Vec::new()));
            }
            return Ok(refused(
                name,
                "waiting for the Antigravity transcript; nothing recorded yet; Stop will retry verified inputs",
            ));
        }
        Err(reason) => {
            // Past the bound, the plain log in the same folder is read
            // instead when it passes the same checks within the bound.
            if reason == transcript::ANTIGRAVITY_TOO_LARGE
                && let Some(sibling) = plain_sibling(path)
            {
                match ctx.transcripts.check(provider, &sibling, &id) {
                    Ok(TranscriptState::Present) => fallback = Some(sibling),
                    Ok(TranscriptState::Missing) => {
                        if passed_over(ctx)? {
                            return Ok(silent(name, Vec::new()));
                        }
                        return Ok(refused(name, &reason));
                    }
                    Err(sibling_reason) => {
                        if passed_over(ctx)? {
                            return Ok(silent(name, Vec::new()));
                        }
                        return Ok(refused(name, &sibling_reason));
                    }
                }
            } else {
                if passed_over(ctx)? {
                    return Ok(silent(name, Vec::new()));
                }
                return Ok(refused(name, &reason));
            }
        }
    }
    let path: &Path = fallback.as_deref().unwrap_or(path);
    let bytes = ctx
        .transcripts
        .read(provider, path)
        .map_err(|source| HookError::Read {
            what: path.display().to_string(),
            source,
        })?;
    let log = match transcript::antigravity::read(&bytes) {
        Ok(log) => log,
        Err(reason) => return Ok(refused(name, &reason)),
    };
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
    // The prompt counts only as the log's last typed input. One the log
    // holds shortened never gets the same text, so waiting would not help.
    if !stop
        && inputs.last().is_none_or(|input| {
            input.text().trim() != claimed.trim()
                && !matches!(input, Input::Unproven(kept) if shortens(kept, claimed))
        })
    {
        if !needs_scribe(claimed) {
            return Ok(silent(name, outcomes));
        }
        let mut out = refused(
            name,
            "typed input not yet verified in the Antigravity transcript; nothing recorded yet; Stop will retry. Agent or skill-injected text cannot activate scribe",
        );
        outcomes.append(&mut out.outcomes);
        out.outcomes = outcomes;
        return Ok(out);
    }
    let cwd = payload.cwd().unwrap_or_default().to_owned();
    let mut replies = Vec::new();
    let mut contexts = Vec::new();
    let mut block = None;
    let mut notices = Vec::new();
    let mut told = Vec::new();
    if let Some(last) = inputs.len().checked_sub(1) {
        let _ingestion = ctx.store.lock_codex_ingestion(&id)?;
        let state = ctx.store.read().sessions().control()?;
        // Without a cursor only the current turn is processed: history from
        // before scribe was installed is never replayed.
        let start = match state.codex_cursors.get(&id) {
            Some(cursor) if cursor.is_empty() => 0,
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
            None => last,
        };
        for (index, input) in inputs.iter().enumerate().skip(start) {
            let turn = match input {
                Input::Typed(turn) => turn,
                // No line of it is run or echoed; the cursor moves past it.
                Input::Unproven(kept) => {
                    let notice = if kept.repeated {
                        log.closes_step(kept).then(|| repeated_step(kept.step))
                    } else {
                        (needs_scribe(&kept.text)
                            || (index == last && needs_scribe(claimed))
                            || recorded(ctx, provider, &id)?)
                        .then(|| shortened_step(kept.step))
                    };
                    if let Some(notice) = notice {
                        // A Stop that may not ask leaves it to the next hook.
                        if stop && payload.continuation_active {
                            break;
                        }
                        // The user can send a shortened message again.
                        if !kept.repeated {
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
            if !stop && index == last {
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
