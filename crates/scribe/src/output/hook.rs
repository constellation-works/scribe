//! Payloads and rendering for `scribe hook`: Claude Code's and Codex's hook
//! JSON, and Antigravity's (`injectSteps`, `terminationBehavior`,
//! `decision`).

use serde::Serialize;
use std::io::Write;

use super::common::console::Sink;
use super::common::table::Result;

pub(crate) use scribe_core::app::hook::HookReply;

/// `hookSpecificOutput`.
#[derive(Serialize)]
struct HookSpecificJson<'a> {
    #[serde(rename = "hookEventName")]
    hook_event_name: &'a str,
    #[serde(rename = "additionalContext")]
    additional_context: &'a str,
}

/// The JSON a hook prints (Claude Code's hook output).
#[derive(Serialize)]
struct HookJson<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    decision: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
    #[serde(rename = "systemMessage", skip_serializing_if = "Option::is_none")]
    system_message: Option<&'a str>,
    #[serde(rename = "hookSpecificOutput", skip_serializing_if = "Option::is_none")]
    hook_specific_output: Option<HookSpecificJson<'a>>,
}

/// An Antigravity system message step: `systemMessage` reaches the model.
/// It never carries `metadata`: Antigravity `hub-2.39.0`'s
/// `utils.ScrubInternalFields` panics on its string entries
/// (`type mismatch: cannot convert string to message`), which drops the whole
/// reply.
#[derive(Serialize)]
struct AntigravitySystemMessage<'a> {
    #[serde(rename = "systemMessage")]
    system_message: &'a str,
}

/// An Antigravity error step: `userMessage` is shown to the user.
#[derive(Serialize)]
struct AntigravityError<'a> {
    #[serde(rename = "userMessage")]
    user_message: &'a str,
}

/// One `injectSteps` entry, a system message or an error message.
#[derive(Serialize)]
enum AntigravityStep<'a> {
    #[serde(rename = "systemMessage")]
    System(AntigravitySystemMessage<'a>),
    #[serde(rename = "errorMessage")]
    Error(AntigravityError<'a>),
}

/// The JSON an Antigravity hook prints; `{}` when it has nothing to say.
#[derive(Default, Serialize)]
struct AntigravityJson<'a> {
    #[serde(rename = "injectSteps", skip_serializing_if = "Vec::is_empty")]
    inject_steps: Vec<AntigravityStep<'a>>,
    #[serde(
        rename = "terminationBehavior",
        skip_serializing_if = "Option::is_none"
    )]
    termination_behavior: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    decision: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

/// A hook's reply: one line of Claude Code hook JSON, or nothing when the
/// hook has nothing to say. The mode is ignored: Claude Code reads this, so
/// the sink it goes through is one that writes compact JSON.
pub(crate) fn emit<O: Write, E: Write>(sink: &mut Sink<O, E>, reply: &HookReply) -> Result {
    if let Some(reason) = &reply.block {
        let json = HookJson {
            decision: Some("block"),
            reason: Some(reason),
            system_message: None,
            hook_specific_output: None,
        };
        return sink.emit_text(&json, |_| String::new());
    }
    if reply.message.is_none() && reply.context.is_none() {
        return Ok(());
    }
    let json = HookJson {
        decision: None,
        reason: None,
        system_message: reply.message.as_deref(),
        hook_specific_output: reply.context.as_deref().map(|context| HookSpecificJson {
            hook_event_name: reply.event,
            additional_context: context,
        }),
    };
    sink.emit_text(&json, |_| String::new())
}

/// An Antigravity hook's reply: one line of its hook JSON, always printed.
///
/// - `SessionStart` injects the brief (the reply's context) as the system
///   message, preserving the brief's provenance framing around derived
///   observational blocks. The start lines (the proposal count and the other
///   notices) are user-only text with no channel that Antigravity accepts, so
///   they are not printed: `{}` when there is no brief.
/// - `PreInvocation` (the `UserPromptSubmit` reply) answers a blocked reply
///   (`block` is set: `/scribe` controls other than a successful `continue`,
///   and refused `/scribe continue` attempts) to the user as an
///   `errorMessage` step and terminates the invocation, spending no model
///   turn. A shortening or written-twice notice raised in the same pass is
///   appended to `block`, so the user reads it there and the agent never
///   does. When `block` is absent—a successful `/scribe continue`, a `#scribe`
///   marker or settling note, a prompt-provenance refusal, or a shortening or
///   written-twice notice placed in `context`—it injects `context` as the
///   system message without terminating and drops the user-only `message`
///   echoes.
/// - `Stop` asks the agent to continue only to record handed-over
///   `#scribe` markers or to tell it of a step written twice, or of a
///   shortened input, standalone or combined with a step written twice, with
///   the hand-over or the notice as the reason. Its message (a
///   refusal, a failed check, a marker echo or a replayed control answer)
///   has no channel there (`Stop` accepts only `decision` and `reason`), so
///   it is not printed and never asks for a continuation.
pub(crate) fn emit_antigravity<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    reply: &HookReply,
) -> Result {
    let mut json = AntigravityJson::default();
    if reply.event == "Stop" {
        if let Some(context) = reply.context.as_deref() {
            json.decision = Some("continue");
            json.reason = Some(context);
        }
    } else if let Some(block) = reply
        .block
        .as_deref()
        .filter(|_| reply.event != "SessionStart")
    {
        json.inject_steps
            .push(AntigravityStep::Error(AntigravityError {
                user_message: block,
            }));
        json.termination_behavior = Some("terminate");
    } else if let Some(context) = reply.context.as_deref() {
        json.inject_steps
            .push(AntigravityStep::System(AntigravitySystemMessage {
                system_message: context,
            }));
    }
    sink.emit_text(&json, |_| String::new())
}
