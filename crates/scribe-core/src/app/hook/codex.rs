//! Codex lifecycle adapter (ORB-27707 step 3c). Only host-attributed
//! user.text messages can drive writes. A before-persistence prompt is
//! deferred to Stop, never upgraded from an unverified hook payload. Cursors
//! contain ids only, not private prompts.
//!
//! A `#scribe` marker inside a sentence (2_design.md §14) is echoed at submit
//! once the typed turn is verified in the rollout, and cataloged by Stop from
//! the rollout (`annotation.rs`), as under Claude Code.
//!
//! The CLI decodes the payload, refuses a mismatched `hook_event_name` and
//! runs `SessionStart` itself; [`run`] is the rest of the ingest. The
//! `SessionEnd` and `Stop` payloads are decoded up front, and a decode error
//! is raised where the old adapter decoded them.

use scribe_tools::marker::control::{command_text, is_control, strip_trailing_line_ending};
use scribe_tools::marker::{self, control};
use scribe_tools::origin::{PromptClaims, prompt_agent_originated};
use serde_json::Value;
use std::path::{Path, PathBuf};

use super::reply::{HookPortError, HookReply, PROVENANCE_FAILED};
use super::session_end::{self, SessionEndInput};
use super::stop::{self, StopInput};
use super::user_prompt_submit::{self, EVENT, PromptInput, mark_echoes};
use crate::app::group;
use crate::app::group::HookError;
use crate::app::session::typed;
use crate::codex::TypedTurn;
use crate::runtime::audit::HookOutcome;
use crate::runtime::{Ctx, Unreadable};
use crate::store::NewMessage;
use crate::transcript::rollout_session;
use crate::{Label, Provider, SessionId};

/// The fields of a `Stop` payload the Stop hook runs on.
pub struct CodexStop {
    /// The session.
    pub session: SessionId,
    /// Its transcript.
    pub transcript_path: PathBuf,
    /// The cwd the payload named.
    pub cwd: Option<String>,
}

/// What the Codex adapter runs on.
pub struct CodexInput<'i, E, R> {
    /// The hook event (`UserPromptSubmit`, `Stop` or `SessionEnd`).
    pub event: &'static str,
    /// The decoded payload.
    pub payload: &'i Value,
    /// The provider whose hook this is.
    pub provider: Provider,
    /// This host, as records name it.
    pub host: Label,
    /// The `SessionEnd` payload's session, decoded up front for that event.
    pub session_end: Option<Result<SessionId, E>>,
    /// The `Stop` payload, decoded up front for that event.
    pub stop: Option<Result<CodexStop, E>>,
    /// Reads a named session's past transcript for `/scribe group add`.
    pub read_past: R,
}

/// Whether `prompt` holds a `#scribe` annotation marker, cataloged at Stop.
#[must_use]
pub fn has_marks(prompt: &str) -> bool {
    !is_control(prompt) && !marker::marks(prompt).is_empty()
}

/// Whether `text` holds a `/scribe` control or a settling line, which the
/// prompt hook applies.
pub(super) fn applies(text: &str) -> bool {
    control::parse(&command_text(text)).is_some() || !marker::lines(text).is_empty()
}

/// Whether a prompt asks anything of scribe, so that the user is told when it
/// cannot be verified.
pub(super) fn needs_scribe(text: &str) -> bool {
    applies(text) || has_marks(text)
}

fn relevant(turn: &TypedTurn) -> bool {
    let text = command_text(&turn.message.text());
    control::parse(&text).is_some() || !marker::lines(&text).is_empty()
}

/// Whether a rollout `input_text` matches the `UserPromptSubmit` `prompt`,
/// tolerating at most one trailing LF or CRLF difference while preserving
/// exact leading and internal content verification.
fn prompt_matches(recorded: &str, prompt: &str) -> bool {
    strip_trailing_line_ending(recorded) == strip_trailing_line_ending(prompt)
}

/// A refusal: nothing recorded, `reason` told to the user and the agent.
#[must_use]
pub fn refused(event: &'static str, reason: &str) -> HookReply {
    let text = format!("scribe: not recorded — {reason}");
    HookReply {
        event,
        message: Some(text.clone()),
        context: Some(text),
        block: None,
        outcomes: vec![HookOutcome {
            target: None,
            error_code: Some(PROVENANCE_FAILED),
        }],
    }
}

fn silent(event: &'static str) -> HookReply {
    HookReply {
        event,
        message: None,
        context: None,
        block: None,
        outcomes: Vec::new(),
    }
}

fn prepend_outcomes(out: &mut HookReply, mut prefix: Vec<HookOutcome>) {
    if prefix.is_empty() {
        return;
    }
    prefix.append(&mut out.outcomes);
    out.outcomes = prefix;
}

/// The pre-decoded payload of `event`, raised here as the old adapter raised
/// its decode error.
fn decoded<T, E>(pre: &mut Option<Result<T, E>>, event: &str) -> Result<T, HookError<E>> {
    match pre.take() {
        Some(result) => result.map_err(HookError::Port),
        None => Err(HookError::Usage(format!("no {event} payload was decoded"))),
    }
}

/// Run Stop on its pre-decoded payload.
fn run_stop<E: HookPortError>(
    ctx: &Ctx<'_, E>,
    pre: &mut Option<Result<CodexStop, E>>,
    provider: Provider,
    host: &Label,
) -> Result<HookReply, HookError<E>> {
    let payload = decoded(pre, "Stop")?;
    stop::run(
        ctx,
        StopInput {
            session: &payload.session,
            transcript_path: &payload.transcript_path,
            cwd: payload.cwd,
            provider,
            host: host.clone(),
            hand_off: true,
        },
    )
}

/// Whether a run Codex keeps no transcript of misses something the user is to
/// be told: a prompt that asks something of scribe (or cannot be read), or the
/// end of a turn or session that is switched on.
fn missed_without_transcript<E>(
    ctx: &Ctx<'_, E>,
    event: &str,
    payload: &Value,
    session: &SessionId,
) -> Result<bool, HookError<E>> {
    if event == EVENT {
        return Ok(payload["prompt"].as_str().is_none_or(needs_scribe));
    }
    Ok(ctx
        .store
        .read()
        .sessions()
        .control()?
        .get(session)
        .is_some_and(|control| control.on))
}

/// Whether `path`, refused as `session`'s transcript, is the rollout of a
/// subagent that names `session` as its parent. The file is read under the id
/// it is named for, with every check of a session's own transcript.
fn subagent_for_parent<E: HookPortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    path: &Path,
    session: &SessionId,
) -> bool {
    let Some(own) = rollout_session(path).filter(|own| own != session) else {
        return false;
    };
    matches!(
        ctx.transcripts.read_checked_unparsed(provider, path, &own),
        Ok(Some(bytes)) if crate::codex::is_subagent_of(&bytes, &own, session)
    )
}

/// Ingest a Codex lifecycle hook other than `SessionStart`.
///
/// # Errors
///
/// [`HookError`]: a store error, an unreadable transcript, a payload decode
/// error raised by the port, or a port.
pub fn run<E, R>(ctx: &Ctx<'_, E>, input: CodexInput<'_, E, R>) -> Result<HookReply, HookError<E>>
where
    E: HookPortError,
    R: FnMut(Provider, &SessionId, &Path) -> Result<Option<Vec<NewMessage>>, E>,
{
    let echo_prompt = (input.event == EVENT).then(|| {
        input.payload["prompt"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    });
    let mut excluded = false;
    let reply = ingest(ctx, input, &mut excluded)?;
    // An excluded rollout is ignored whole: no echo, whatever the prompt holds.
    Ok(match echo_prompt {
        Some(prompt) if !excluded => with_mark_echoes(reply, &prompt),
        _ => reply,
    })
}

/// [`run`] without the mark echoes; `excluded` is set when the rollout is an
/// excluded thread, whose reply is silent and never echoed.
fn ingest<E, R>(
    ctx: &Ctx<'_, E>,
    input: CodexInput<'_, E, R>,
    excluded: &mut bool,
) -> Result<HookReply, HookError<E>>
where
    E: HookPortError,
    R: FnMut(Provider, &SessionId, &Path) -> Result<Option<Vec<NewMessage>>, E>,
{
    let CodexInput {
        event,
        payload: value,
        provider,
        host,
        session_end: mut end_payload,
        stop: mut stop_payload,
        mut read_past,
    } = input;
    let Some(raw_id) = value["session_id"].as_str() else {
        return Ok(refused(
            event,
            "Codex hook requires session_id; nothing changed",
        ));
    };
    let Ok(id) = raw_id.parse::<SessionId>() else {
        return Ok(refused(event, "invalid Codex session_id; nothing changed"));
    };
    let Some(path) = value["transcript_path"].as_str().map(Path::new) else {
        if value["transcript_path"].is_null() && !missed_without_transcript(ctx, event, value, &id)?
        {
            return Ok(silent(event));
        }
        return Ok(refused(
            event,
            "Codex supplied no transcript; recording is unavailable. Use a supported desktop user thread and review scribe hooks",
        ));
    };
    let bytes = match ctx.transcripts.read_checked_unparsed(provider, path, &id) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return Ok(refused(
                event,
                "waiting for Codex transcript persistence; nothing recorded yet; Stop will retry verified inputs",
            ));
        }
        Err(Unreadable::Refused(_)) if subagent_for_parent(ctx, provider, path, &id) => {
            *excluded = true;
            return Ok(silent(event));
        }
        Err(Unreadable::Refused(reason)) => return Ok(refused(event, &reason)),
        Err(Unreadable::Io(error)) => return Ok(refused(event, &error.to_string())),
    };
    let rollout = match crate::codex::parse(&bytes) {
        Ok(rollout) => rollout,
        Err(_) if crate::codex::excluded_thread(&bytes, &id) => {
            *excluded = true;
            return Ok(silent(event));
        }
        Err(reason) => return Ok(refused(event, &reason)),
    };
    if rollout.session != id {
        return Ok(refused(
            event,
            "opened transcript session identity does not match the hook session_id",
        ));
    }
    if ctx
        .store
        .read()
        .sessions()
        .control()?
        .get(&id)
        .is_some_and(|control| control.provider != Provider::Codex)
    {
        return Ok(refused(
            event,
            "session id already belongs to another provider; nothing changed",
        ));
    }
    if event == "SessionEnd" {
        let session = decoded(&mut end_payload, event)?;
        let mut out = session_end::run(
            ctx,
            &SessionEndInput {
                session: &session,
                transcript_path: None,
            },
        )?;
        out.outcomes.extend(typed::whole(
            ctx,
            Provider::Codex,
            &session,
            group::codex_messages(&session, &rollout.typed),
        ));
        return Ok(out);
    }
    let Some(turn_id) = value["turn_id"].as_str().filter(|text| !text.is_empty()) else {
        return Ok(refused(
            event,
            "Codex supplied no turn_id; typed input cannot be verified",
        ));
    };
    if event == "UserPromptSubmit" {
        let Some(prompt) = value["prompt"].as_str() else {
            return Ok(refused(event, "Codex supplied no prompt"));
        };
        if !rollout
            .typed
            .iter()
            .any(|turn| turn.turn_id == turn_id && prompt_matches(&turn.message.text(), prompt))
        {
            if !needs_scribe(prompt) {
                return Ok(silent(event));
            }
            return Ok(refused(
                event,
                "typed input not yet verified in the host transcript; nothing recorded yet; Stop will retry. Agent or skill-injected text cannot activate scribe",
            ));
        }
    }
    let group_outcomes: Vec<HookOutcome> = group::codex_turns(ctx, &id, &rollout.typed)?
        .into_iter()
        .chain(typed::whole(
            ctx,
            Provider::Codex,
            &id,
            group::codex_messages(&id, &rollout.typed),
        ))
        .collect();
    // Ends without a replay: Stop runs (or the reply is silent), after the
    // group turns' outcomes.
    let finish = |group_outcomes: Vec<HookOutcome>,
                  stop_payload: &mut Option<Result<CodexStop, E>>|
     -> Result<HookReply, HookError<E>> {
        let mut out = if event == "Stop" {
            run_stop(ctx, stop_payload, provider, &host)?
        } else {
            silent(event)
        };
        prepend_outcomes(&mut out, group_outcomes);
        Ok(out)
    };
    let candidates: Vec<_> = rollout.typed.iter().filter(|turn| relevant(turn)).collect();
    if candidates.is_empty() {
        return finish(group_outcomes, &mut stop_payload);
    }
    let before = ctx.store.read().sessions().control()?;
    if before.codex_cursors.get(&id).is_some_and(|cursor| {
        candidates
            .last()
            .is_some_and(|turn| &turn.message.uuid == cursor)
    }) {
        return finish(group_outcomes, &mut stop_payload);
    }
    let _ingestion = ctx.store.lock_codex_ingestion(&id)?;
    let state = ctx.store.read().sessions().control()?;
    let cursor = state.codex_cursors.get(&id);
    let start = match cursor {
        Some(cursor) => match candidates
            .iter()
            .position(|turn| &turn.message.uuid == cursor)
        {
            Some(count) => count + 1,
            None => {
                let mut out = refused(
                    event,
                    "Codex ingestion cursor disappeared; transcript was rewritten. Nothing replayed; inspect the session before resuming",
                );
                prepend_outcomes(&mut out, group_outcomes);
                return Ok(out);
            }
        },
        None => candidates
            .iter()
            .position(|turn| turn.turn_id == turn_id)
            .unwrap_or(candidates.len()),
    };
    let mut replies = Vec::new();
    let mut outcomes = group_outcomes;
    for turn in &candidates[start..] {
        if event == "UserPromptSubmit"
            && (turn.turn_id != turn_id
                || !prompt_matches(
                    &turn.message.text(),
                    value["prompt"].as_str().unwrap_or_default(),
                ))
        {
            break;
        }
        // The replayed turn is the prompt hook's payload with `source:
        // "typed"`, its only origin claim, judged by the prompt hook's rule.
        let text = command_text(&turn.message.text());
        let typed = Value::from("typed");
        let claims = PromptClaims {
            source: Some(&typed),
            ..PromptClaims::default()
        };
        let reply = user_prompt_submit::run(
            ctx,
            &PromptInput {
                session: &id,
                transcript_path: path,
                cwd: &rollout.cwd,
                prompt: &text,
                agent_originated: prompt_agent_originated(&claims, &text),
                provider,
                host: host.clone(),
            },
            &mut read_past,
        )?;
        let failed = reply
            .outcomes
            .iter()
            .any(|outcome| outcome.error_code.is_some());
        replies.extend(reply.message.or(reply.block));
        outcomes.extend(reply.outcomes);
        if failed
            && outcomes.iter().any(|outcome| {
                matches!(
                    outcome.error_code,
                    Some("io_error" | "store_locked" | "redact_env_unset" | "config_invalid")
                )
            })
        {
            break;
        }
        ctx.store.write(|tx| {
            tx.sessions().change_control(|state| {
                if let Some(switch) = state.sessions.get_mut(&id) {
                    switch.provider = Provider::Codex;
                }
                state
                    .codex_cursors
                    .insert(id.clone(), turn.message.uuid.clone());
            })
        })?;
        outcomes.push(HookOutcome {
            target: Some(format!("session:{id}")),
            error_code: None,
        });
    }
    // The replayed turns may have switched the chat on.
    outcomes.extend(typed::whole(
        ctx,
        Provider::Codex,
        &id,
        group::codex_messages(&id, &rollout.typed),
    ));
    // Stop's own echoes (the markers it cataloged) follow the replayed
    // turns' replies, so a catch-up Stop still reports what it recorded.
    let mut agent_only = None;
    if event == "Stop" {
        let reply = run_stop(ctx, &mut stop_payload, provider, &host)?;
        replies.extend(reply.message);
        agent_only = reply.context;
        outcomes.extend(reply.outcomes);
    }
    let message = (!replies.is_empty()).then(|| replies.join("\n"));
    // Codex Stop permits additionalContext JSON; no plain stdout, and no
    // blocking decision that would accidentally ask the model to continue.
    // The agent gets the echoes, then a given-up marker's line and note.
    let context = [message.clone(), agent_only]
        .into_iter()
        .flatten()
        .reduce(|left, right| format!("{left}\n{right}"));
    Ok(HookReply {
        event,
        message,
        context,
        block: None,
        outcomes,
    })
}

/// A verified typed turn's `#scribe` markers echoed in `reply`, once: Stop
/// replays turns through the prompt hook, which therefore does not echo
/// them under Codex. A refusal (unverified or wrong session) says Stop
/// retries, so it echoes nothing.
fn with_mark_echoes(mut reply: HookReply, prompt: &str) -> HookReply {
    if reply
        .outcomes
        .iter()
        .any(|outcome| outcome.error_code == Some("provenance_failed"))
        || !has_marks(prompt)
    {
        return reply;
    }
    let (texts, contexts): (Vec<String>, Vec<String>) = mark_echoes(prompt).into_iter().unzip();
    if texts.is_empty() {
        return reply;
    }
    let join = |first: Option<String>, more: Vec<String>| {
        Some(first.into_iter().chain(more).collect::<Vec<_>>().join("\n"))
    };
    reply.message = join(reply.message.take(), texts);
    reply.context = join(reply.context.take(), contexts);
    reply
}
