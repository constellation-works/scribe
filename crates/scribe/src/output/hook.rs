//! Payloads and rendering for `scribe hook`: Claude Code's and Codex's hook
//! JSON, and Antigravity's (`injectSteps`, `terminationBehavior`,
//! `decision`).

use serde::Serialize;
use std::io::Write;

use super::common::console::Sink;
use super::common::table::Result;

pub(crate) use scribe_core::apps::hook::HookReply;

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

/// An Antigravity system message step: `systemMessage` reaches the model,
/// `metadata.user_markdown` the user.
#[derive(Serialize)]
struct AntigravitySystemMessage<'a> {
    #[serde(rename = "systemMessage")]
    system_message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<AntigravityMetadata<'a>>,
}

#[derive(Serialize)]
struct AntigravityMetadata<'a> {
    user_markdown: &'a str,
}

#[derive(Serialize)]
struct AntigravityStep<'a> {
    #[serde(rename = "systemMessage")]
    system_message: AntigravitySystemMessage<'a>,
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
///   message and shows the start lines (the proposal count and the other
///   notices) to the user as `user_markdown`, so a count never reaches the
///   model.
/// - `PreInvocation` (the `UserPromptSubmit` reply) answers a `/scribe`
///   command to the user and terminates the invocation, so it spends no
///   model turn; otherwise it injects the echoes, the agent's notes as the
///   system message and the user's lines as `user_markdown`.
/// - `Stop` asks the agent to continue only to record handed-over
///   `#scribe` markers, with the hand-over as the reason. Its message (a
///   refusal, a failed check, a marker echo or a replayed control answer)
///   reaches the user as `user_markdown` and never asks for a continuation.
pub(crate) fn emit_antigravity<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    reply: &HookReply,
) -> Result {
    let mut json = AntigravityJson::default();
    match reply.event {
        "Stop" => {
            if let Some(message) = reply.message.as_deref() {
                json.inject_steps.push(AntigravityStep {
                    system_message: AntigravitySystemMessage {
                        system_message: "",
                        metadata: Some(AntigravityMetadata {
                            user_markdown: message,
                        }),
                    },
                });
            }
            if let Some(context) = reply.context.as_deref() {
                json.decision = Some("continue");
                json.reason = Some(context);
            }
        }
        "SessionStart" => {
            if reply.message.is_some() || reply.context.is_some() {
                json.inject_steps.push(AntigravityStep {
                    system_message: AntigravitySystemMessage {
                        system_message: reply.context.as_deref().unwrap_or_default(),
                        metadata: reply.message.as_deref().map(|message| AntigravityMetadata {
                            user_markdown: message,
                        }),
                    },
                });
            }
        }
        _ => {
            if let Some(block) = reply.block.as_deref() {
                json.inject_steps.push(AntigravityStep {
                    system_message: AntigravitySystemMessage {
                        system_message: "",
                        metadata: Some(AntigravityMetadata {
                            user_markdown: block,
                        }),
                    },
                });
                json.termination_behavior = Some("terminate");
            } else if reply.message.is_some() || reply.context.is_some() {
                json.inject_steps.push(AntigravityStep {
                    system_message: AntigravitySystemMessage {
                        system_message: reply.context.as_deref().unwrap_or_default(),
                        metadata: reply.message.as_deref().map(|message| AntigravityMetadata {
                            user_markdown: message,
                        }),
                    },
                });
            }
        }
    }
    sink.emit_text(&json, |_| String::new())
}
