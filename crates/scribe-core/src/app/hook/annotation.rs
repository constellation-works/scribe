//! Hand the `#scribe` markers the user typed inside their sentences to the
//! agent, at the Stop of the turn (docs/design/0-scribe/2_design.md §14;
//! ORB-27911 step 2a removed the model call that cataloged them).
//!
//! The prompt hook only echoed the marker. Here, after the reply, each
//! typed turn of the transcript with a marker that `marks.json` has not
//! settled is read. A typed turn is one the shared typed-turn rule keeps
//! (`instruction::claude_conversation_raw_typed`, §4.1): a plain prompt, a
//! queued line the user typed while the agent was busy, or a slash command,
//! whose markers are read from its args (`marker::turn_marks`). Each
//! unsettled marker is recorded in one store call (`mark::record_marks`):
//!
//! - refused before any handoff (a marker problem, or a decision or open
//!   item named): never handed over;
//! - otherwise refused `agent_handoff`: its line goes to the agent
//!   (`Cataloged::context`) with the `entry add` command that records it as
//!   the user's, and the user is told the agent has it. Settled: it is not
//!   handed over again.
//!
//! A turn with no marker, or whose markers are all settled, reads only the
//! transcript and `marks.json`: no lock, no write.
//!
//! A marker opening a line is a folded form 1–3 (§14.6): before store
//! format 22 such a line was recorded verbatim by the prompt hook, or by
//! Stop recovery, and its entry cites that prompt and line. A marker on a
//! line that already has an entry is left alone, so an older transcript
//! is not handed over twice.
//!
//! Under Codex the Stop reads Codex's own rollout (`scribe_tools::transcript::codex`):
//! its user messages are the host-attributed typed inputs, its cwd the
//! session's, and a `$scribe` skill control is skipped as a `/scribe` one is.

use scribe_tools::marker::control::is_control;
use scribe_tools::marker::{self, Mark};
use scribe_tools::text::replay_word;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::reply::{chain, quote};
use super::rule::Turn;
use crate::app::entry;
use crate::app::group::HookError;
use crate::app::group::refusal;
use crate::app::mark;
use crate::app::mark::{MarkChange, MarkKey, MarkResult};
use crate::app::tag::ConfigReads;
use crate::runtime::audit::HookOutcome;
use crate::runtime::{Ctx, PortError, TranscriptState};
use crate::store::{AGENT_HANDOFF, MODEL_FAILED};
use crate::transcript::{self, Message};
use crate::{Label, TagTable};
use crate::{Provider, SessionId, Speaker};

/// What `run` hands over: one session's Stop.
pub struct AnnotationInput<'i> {
    /// The session.
    pub session: &'i SessionId,
    /// Its transcript.
    pub transcript_path: &'i Path,
    /// The cwd the Stop payload named, for a line that carries none.
    pub cwd: Option<String>,
    /// The provider whose transcript it is.
    pub provider: Provider,
    /// This host, as records name it.
    pub host: Label,
}

/// What the hook tells the user and the agent, and audits.
#[derive(Debug, Default)]
pub struct Cataloged {
    /// For the user, one per marker outcome.
    pub echoes: Vec<String>,
    /// For the agent: one per handed-over marker, with the line and the
    /// command that records it.
    pub context: Vec<String>,
    /// For the audit log: one per handoff or refusal.
    pub outcomes: Vec<HookOutcome>,
}

/// One marked turn still to hand over.
struct Work<'a> {
    message: &'a Message,
    turn: Turn,
    /// Markers refused before any handoff and not yet recorded.
    refused: Vec<Mark>,
    /// Markers to hand to the agent.
    open: Vec<Mark>,
}

/// How one update's result is echoed.
enum Say {
    /// Recorded silently: the prompt hook already echoed it.
    Silent,
    /// Its reason, for a refusal the checks made.
    Reason(String),
    /// Handed to the agent: the line as typed, the `entry add` hints, whether
    /// the hinted tag takes `--spoken`, requires `--evidence`, or requires a
    /// quote.
    Handoff {
        said: String,
        hints: String,
        spoken: bool,
        evidence: bool,
        quote_required: bool,
    },
}

/// Hand the session's unsettled markers to the agent, oldest first.
///
/// # Errors
///
/// [`HookError`]: a store read failed or the transcript could not be read.
/// A config or write failure is echoed and audited instead.
pub fn run<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: AnnotationInput<'_>,
) -> Result<Cataloged, HookError<E>> {
    let AnnotationInput {
        session,
        transcript_path,
        cwd: payload_cwd,
        provider,
        host,
    } = input;
    let mut out = Cataloged::default();
    // Stop checked the transcript first and reported a failure.
    if !matches!(
        ctx.transcripts.check(provider, transcript_path, session),
        Ok(TranscriptState::Present)
    ) {
        return Ok(out);
    }
    let bytes = ctx
        .transcripts
        .read(provider, transcript_path)
        .map_err(|source| HookError::Read {
            what: transcript_path.display().to_string(),
            source,
        })?;
    // Codex: the rollout's verified typed inputs and assistant text, and
    // the session's cwd; the dispatcher already checked its identity.
    // Antigravity: the log's host-attributed requests, and the payload's
    // cwd; the checked path already bound the log to the session.
    let (messages, codex_cwd, line_indices) = match provider {
        Provider::Codex => match crate::codex::parse(&bytes) {
            Ok(rollout) if rollout.session == *session => {
                (rollout.messages, Some(rollout.cwd), None)
            }
            _ => return Ok(out),
        },
        Provider::Antigravity => match transcript::antigravity::parse(&bytes) {
            Ok(messages) => (
                messages,
                Some(payload_cwd.clone().unwrap_or_default()),
                None,
            ),
            Err(_) => return Ok(out),
        },
        Provider::ClaudeCode => {
            let (messages, line_indices) = transcript::parse_with_line_indices(&bytes);
            (messages, None, line_indices)
        }
    };
    let marked: Vec<(usize, Vec<Mark>)> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| {
            message.role == Speaker::User && message.text().contains(marker::MARKER)
        })
        .map(|(index, message)| (index, marker::turn_marks(&message.text())))
        .filter(|(_, marks)| !marks.is_empty())
        .collect();
    if marked.is_empty() {
        return Ok(out);
    }
    let store = ctx.store;
    let records = store.read().marks().of_session(session)?;
    let unsettled = |message: &Message, mark: &Mark| {
        !records
            .iter()
            .any(|record| record.is(&message.uuid, mark.number) && record.outcome.is_final())
    };
    let candidates: BTreeSet<&str> = marked
        .iter()
        .filter(|(index, marks)| marks.iter().any(|mark| unsettled(&messages[*index], mark)))
        .map(|(index, _)| messages[*index].uuid.as_str())
        .collect();
    if candidates.is_empty() {
        return Ok(out);
    }
    let raw = match (codex_cwd.as_ref(), line_indices.as_deref()) {
        (None, Some(indices)) => raw_lines(&bytes, &candidates, &messages, indices),
        _ => BTreeMap::new(),
    };
    // The turns the user typed in Claude Code, by the rule every typed-turn reader
    // shares (§4.1): the line's origin claims, then their words (a slash
    // command's args, not its harness tags) free of agent wrappers.
    let typed: BTreeSet<String> = if codex_cwd.is_none() {
        entry::claude_conversation_raw_typed(&bytes)
            .into_iter()
            .filter(|spoken| spoken.typed.is_some())
            .map(|spoken| spoken.message.uuid)
            .collect()
    } else {
        BTreeSet::new()
    };
    let mut work = Vec::new();
    for (index, marks) in marked {
        let message = &messages[index];
        if !candidates.contains(message.uuid.as_str()) {
            continue;
        }
        // Only a turn he plainly typed is his: not an agent or harness
        // wrapper, not a session control. Codex's rollout keeps only
        // host-attributed typed inputs.
        let cwd = match &codex_cwd {
            Some(cwd) => {
                // Antigravity wraps USER_REQUEST content in outer newlines; trim
                // before matching controls while preserving inner line breaks.
                if is_control(message.text().trim()) {
                    continue;
                }
                cwd.clone()
            }
            None => {
                if !typed.contains(&message.uuid)
                    || scribe_tools::marker::control::parse(&message.text()).is_some()
                {
                    continue;
                }
                // The line's own cwd, else the Stop payload's.
                raw.get(&message.uuid)
                    .and_then(|value| value.get("cwd"))
                    .and_then(serde_json::Value::as_str)
                    .filter(|cwd| !cwd.is_empty())
                    .map(str::to_owned)
                    .or_else(|| payload_cwd.clone())
                    .unwrap_or_default()
            }
        };
        if transcript::user_turn(message).is_none() || cwd.is_empty() {
            continue;
        }
        // `project` borrows `cwd`, which the literal then moves: bind both
        // values in their original order first.
        let prompt_sha256 = scribe_store::digest::prompt_sha256(&message.text());
        let project = ctx.transcripts.project_of(Path::new(&cwd));
        let turn = Turn {
            session: session.clone(),
            at: message.at,
            prompt_sha256,
            cwd,
            project,
            provider: Label::sanitized(provider.as_str(), provider.as_str()),
            host: host.clone(),
        };
        let written = written_lines(ctx, session, message)?;
        let (refused, open): (Vec<Mark>, Vec<Mark>) = marks
            .into_iter()
            .filter(|mark| unsettled(message, mark) && !written.contains(&mark.line))
            .partition(|mark| mark.problem.is_some());
        let refused = refused
            .into_iter()
            .filter(|mark| {
                !records
                    .iter()
                    .any(|record| record.is(&message.uuid, mark.number))
            })
            .collect::<Vec<_>>();
        if !refused.is_empty() || !open.is_empty() {
            work.push(Work {
                message,
                turn,
                refused,
                open,
            });
        }
    }
    if work.is_empty() {
        return Ok(out);
    }

    let config = match store.read().tags().config() {
        Ok(config) => config,
        Err(err) => {
            out.echoes.push(format!(
                "scribe: could not hand over #scribe in your message — {err}; will retry at the next reply"
            ));
            out.outcomes.push(refusal(session, err.code()));
            return Ok(out);
        }
    };

    let mut updates: Vec<(MarkKey, MarkChange)> = Vec::new();
    let mut says: Vec<Say> = Vec::new();
    for item in &work {
        let key = |mark: &Mark| MarkKey {
            session: session.clone(),
            message: item.message.uuid.clone(),
            prompt_sha256: item.turn.prompt_sha256.clone(),
            marker: mark.number,
        };
        for mark in &item.refused {
            let code = mark
                .problem
                .as_ref()
                .map_or(MODEL_FAILED, |problem| problem.code());
            updates.push((key(mark), MarkChange::Refused(code)));
            says.push(Say::Silent);
        }
        for mark in &item.open {
            if let Some(refused) = mark::record_tag_refusal(mark, &config.tags) {
                updates.push((key(mark), MarkChange::Refused(refused.code())));
                says.push(Say::Reason(refused.message().to_owned()));
            } else {
                updates.push((key(mark), MarkChange::Refused(AGENT_HANDOFF)));
                says.push(Say::Handoff {
                    said: mark.said.clone(),
                    hints: hints(mark, &item.turn, &config.tags),
                    spoken: spoken(mark, &config.tags),
                    evidence: evidence(mark, &config.tags),
                    quote_required: requires_quote(mark, &config.tags),
                });
            }
        }
    }
    if updates.is_empty() {
        return Ok(out);
    }
    let results = match mark::record_marks(store, updates, ctx.clock.now()) {
        Ok(results) => results,
        Err(err) => {
            out.echoes.push(format!(
                "scribe: could not hand over #scribe in your message — {}; will retry at the next reply",
                chain(&err)
            ));
            out.outcomes.push(refusal(session, err.code()));
            return Ok(out);
        }
    };
    for (result, say) in results.into_iter().zip(says) {
        echo(&mut out, session, provider, result, say);
    }
    Ok(out)
}

/// The `entry add` flags the marker settles: its tag when it names one, its
/// project (`global` for `#scribe/global`) and its hashtags as topics.
fn hints(mark: &Mark, turn: &Turn, tags: &TagTable) -> String {
    let mut out = format!(
        "--tag {}",
        mark.hint(tags)
            .map_or_else(|| String::from("<tag>"), ToString::to_string)
    );
    // The project comes from the remote or directory name, which someone else
    // may choose: it goes into the command as one quoted shell word.
    let name = if mark.global {
        "global"
    } else {
        turn.project.as_str()
    };
    let separator = if name.starts_with('-') { '=' } else { ' ' };
    // A label holds no newline, so it always has a word.
    let project = replay_word(name).unwrap_or_else(|| String::from("<project>"));
    out.push_str(&format!(" --project{separator}{project}"));
    for topic in mark.topics.as_slice() {
        out.push_str(&format!(" --topic {topic}"));
    }
    out
}

/// Whether `entry add --spoken` takes the marker's hinted tag: an ordinary
/// memory tag, or no hint. It refuses an action, evidence or handoff tag
/// (`not_memory_tag`), so their command has no `--spoken`.
fn spoken(mark: &Mark, tags: &TagTable) -> bool {
    mark.hint(tags)
        .and_then(|name| tags.get(name))
        .is_none_or(|def| {
            def.action.is_none() && !def.require_evidence && def.name.as_str() != crate::HANDOFF_TAG
        })
}

/// Whether the hinted tag requires an evidence pointer: a `require_evidence`
/// tag, which `entry add` refuses without `--evidence` (`evidence_required`).
fn evidence(mark: &Mark, tags: &TagTable) -> bool {
    mark.hint(tags)
        .and_then(|name| tags.get(name))
        .is_some_and(|def| def.require_evidence)
}

/// Whether the hinted tag requires the agent's entry to quote the user's
/// words. Evidence tags may require both fields.
fn requires_quote(mark: &Mark, tags: &TagTable) -> bool {
    mark.hint(tags)
        .and_then(|name| tags.get(name))
        .is_some_and(|def| def.requires_quote())
}

/// The echo and audit outcome of one recorded marker.
fn echo(
    out: &mut Cataloged,
    session: &SessionId,
    provider: Provider,
    result: MarkResult,
    say: Say,
) {
    match (result, say) {
        (MarkResult::Already(_), _) => {
            // A marker a concurrent Stop settled: audited by that Stop.
        }
        (MarkResult::Refused(code), Say::Silent) => {
            // The prompt hook echoed this refusal; it is audited here, once.
            out.outcomes.push(refusal(session, code));
        }
        (
            MarkResult::Refused(_),
            Say::Handoff {
                said,
                hints,
                spoken,
                evidence,
                quote_required,
            },
        ) => {
            out.echoes.push(format!(
                "scribe: #scribe in your message is the agent's to record — \"{}\"",
                quote(&said)
            ));
            // The agent gets the line whole, as typed: its quote must match the
            // user's words character for character. Only the user's echo above
            // is flattened and cut.
            let provider = match provider {
                Provider::Antigravity => " --provider antigravity",
                Provider::Codex => " --provider codex",
                Provider::ClaudeCode => "",
            };
            let context = if evidence {
                if quote_required {
                    // Some memory tags ask the agent to retain a result with
                    // both the user's exact words and the result's evidence.
                    format!(
                        "scribe: the user marked a line with #scribe for you to record — \"{said}\". If it marks a result to keep, and you can point to its evidence, record it with the user's exact words and a nonempty evidence pointer (a path, task, run, experiment or commit): scribe entry add {hints} --author <name> --related session:{session}{provider} --quote '<their words>' --evidence '<pointer>' '<statement>'. If it marks nothing, record nothing."
                    )
                } else {
                    // An evidence-only tag records the agent's own result;
                    // it takes the pointer that shows the result.
                    format!(
                        "scribe: the user marked a line with #scribe for you to record — \"{said}\". If it marks a result to keep, and you can point to its evidence, record it as your finding with a nonempty evidence pointer (a path, task, run, experiment or commit): scribe entry add {hints} --author <name> --related session:{session}{provider} --evidence '<pointer>' '<statement>'. If it marks nothing, record nothing."
                    )
                }
            } else {
                let statement = if spoken {
                    "--spoken '<statement>'"
                } else {
                    "'<statement>'"
                };
                format!(
                    "scribe: the user marked a line with #scribe for you to record — \"{said}\". If it marks something to keep, record it as theirs with their exact words: scribe entry add {hints} --author <name> --related session:{session}{provider} --quote '<their words>' {statement}. If it marks nothing, record nothing."
                )
            };
            out.context.push(context);
            out.outcomes.push(refusal(session, AGENT_HANDOFF));
        }
        (MarkResult::Refused(code), Say::Reason(reason)) => {
            out.echoes.push(format!(
                "scribe: nothing recorded for #scribe in your message — {}",
                quote(&reason)
            ));
            out.outcomes.push(refusal(session, code));
        }
    }
}

/// The lines of `message` that already hold an entry: lines recorded
/// verbatim before markers took them over (§14.6). A prompt hook may have
/// received one text block rather than the joined message, so each block's
/// cites are translated into the joined text's line numbers too.
fn written_lines<E>(
    ctx: &Ctx<'_, E>,
    session: &SessionId,
    message: &Message,
) -> Result<BTreeSet<u32>, HookError<E>> {
    let store = ctx.store;
    let mut written: BTreeSet<u32> = store
        .read()
        .entries()
        .from_prompt(
            session,
            &scribe_store::digest::prompt_sha256(&message.text()),
        )?
        .iter()
        .filter_map(|entry| entry.cite.as_ref().map(|cite| cite.line))
        .collect();
    if message.blocks.len() > 1 {
        let mut offset = 0u32;
        for block in &message.blocks {
            for entry in store
                .read()
                .entries()
                .from_prompt(session, &scribe_store::digest::prompt_sha256(block))?
            {
                if let Some(cite) = entry.cite {
                    written.insert(offset.saturating_add(cite.line));
                }
            }
            offset = offset
                .saturating_add(u32::try_from(block.split('\n').count()).unwrap_or(u32::MAX))
                .saturating_add(1);
        }
    }
    Ok(written)
}

/// The raw source row selected by `transcript::parse` for each candidate user
/// message, kept for its origin fields and cwd, which parsing deliberately
/// strips.
fn raw_lines(
    bytes: &[u8],
    candidates: &BTreeSet<&str>,
    messages: &[Message],
    line_indices: &[usize],
) -> BTreeMap<String, serde_json::Value> {
    let selected = messages
        .iter()
        .zip(line_indices)
        .filter(|(message, _)| {
            message.role == Speaker::User && candidates.contains(message.uuid.as_str())
        })
        .map(|(message, line_index)| (*line_index, message.uuid.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut raw = BTreeMap::new();
    for (line_index, line) in bytes.split(|&byte| byte == b'\n').enumerate() {
        // Keep a DOM only for candidate user rows the parser retained, so
        // progress rows and replayed or skipped conversation rows cannot lend
        // origin metadata to another message with the same uuid.
        if let Some(uuid) = selected.get(&line_index)
            && let Ok(value) = serde_json::from_slice::<serde_json::Value>(line)
        {
            raw.insert(uuid.clone(), value);
        }
    }
    raw
}
