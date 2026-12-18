//! The `scribe-portrait` job's deterministic steps
//! (docs/design/portrait/2_design.md §1, §3, §4, §6): `prepare` draws the
//! sample, reading each turn's reply from its transcript; `apply` checks the
//! reader's answer and replaces `memory/portrait.md`. Neither calls a model.

use scribe_tools::activity_output;
use scribe_tools::portrait::{
    self, Candidate, Header, MAX_CHARS, MIN_CHARS, PortraitAnswer, PortraitRefusal, PortraitWindow,
    Tally,
};
use std::collections::BTreeMap;

use super::Error;
use crate::app::tag::ConfigReads;
use crate::runtime::{Ctx, PortError};
use crate::transcript::{self, Message};
use crate::{Provider, SessionId, WriteRefusal};

pub use scribe_tools::portrait::{PortraitApplyRequest, PreparedPortrait};

/// What `apply` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortraitApplied {
    /// `memory/portrait.md` was replaced; the messages it read.
    Written {
        /// Messages read.
        count: usize,
        /// Lines kept.
        lines: usize,
    },
    /// A first refusal: nothing was written, and the job reads once more
    /// with `correction`.
    Retry {
        /// The `portrait_*` code.
        code: &'static str,
        /// What the reader is told to fix.
        correction: String,
    },
}

/// Draw the sample (§1): the user's stored typed turns of the last
/// [`portrait::WINDOW_DAYS`] days, each with the reply its transcript puts
/// just before it, redacted and cut to its tail; those of [`MIN_CHARS`] to
/// [`MAX_CHARS`] characters are drawn at random when there are at least
/// [`portrait::FLOOR`]. Reads only: no lock and no write.
///
/// # Errors
///
/// [`Error`]: the config, the redactor, or the store.
pub fn prepare<E: PortError>(ctx: &Ctx<'_, E>) -> Result<PreparedPortrait, Error<E>> {
    let today = ctx.clock.now().date();
    let from = portrait::window_start(today);
    let window = PortraitWindow {
        from: from.to_string(),
        to: today.to_string(),
    };
    let since = from.midnight().assume_utc();
    let turns = ctx.store.read().messages().user_turns_since(since)?;
    let config = ctx.store.read().tags().config()?;
    let redactor = ctx.redaction.redactor(&config).map_err(Error::Port)?;
    let controls = ctx.store.read().sessions().control()?;
    let mut by_session: BTreeMap<SessionId, Vec<_>> = BTreeMap::new();
    for turn in turns {
        if portrait::typed_chars(&turn.text) <= MAX_CHARS {
            by_session
                .entry(turn.session.clone())
                .or_default()
                .push(turn);
        }
    }
    let mut tally = Tally::default();
    let mut candidates = Vec::new();
    for (session, turns) in by_session {
        let provider = controls.get(&session).map(|control| control.provider);
        let messages = transcript_messages(ctx, provider, &session);
        for turn in turns {
            let reply = messages
                .as_deref()
                .and_then(|messages| transcript::reply_before(messages, &turn.message))
                .map(|reply| portrait::reply_tail(&redactor.message(&reply.text())))
                .filter(|tail| usable(tail));
            let chars = portrait::typed_chars(&turn.text);
            match reply {
                Some(_) if chars < MIN_CHARS => tally.too_short += 1,
                Some(reply) => {
                    tally.eligible += 1;
                    candidates.push(Candidate {
                        session: turn.session.to_string(),
                        message: turn.message,
                        at: turn.at,
                        text: turn.text,
                        reply,
                    });
                }
                None if chars < MIN_CHARS => {}
                None => tally.no_reply += 1,
            }
        }
    }
    let sample = if tally.eligible < portrait::FLOOR {
        Vec::new()
    } else {
        portrait::draw(candidates, ctx.clock.seed())
    };
    Ok(portrait::prepare(window, tally, &sample))
}

/// Whether a reply's tail may leave `prepare`: it has text, and no listed
/// finance or sensitive-event word, the check a stored message passes.
fn usable(tail: &str) -> bool {
    !tail.trim().is_empty()
        && !scribe_tools::text::finance_word(tail)
        && scribe_tools::text::sensitive_word(tail).is_none()
}

/// `session`'s transcript, parsed as the session pass parses it, when it is
/// on this host and passes its provenance check; `None` otherwise, which
/// leaves every turn of the session with no reply. Its switch names the
/// provider; a session with no switch is looked for under each.
fn transcript_messages<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Option<Provider>,
    session: &SessionId,
) -> Option<Vec<Message>> {
    let providers = provider.map_or_else(|| Provider::ALL.to_vec(), |provider| vec![provider]);
    providers.into_iter().find_map(|provider| {
        let path = match ctx.transcripts.locate_own(provider, session) {
            Ok(path) => path?,
            Err(err) => {
                tracing::warn!(
                    %session,
                    error_code = err.code(),
                    "portrait: cannot locate the transcript"
                );
                return None;
            }
        };
        match ctx.transcripts.read_checked(provider, &path, session) {
            Ok(bytes) => bytes.map(|bytes| transcript::parse(&bytes)),
            Err(err) => {
                tracing::warn!(%session, ?err, "portrait: the transcript is not readable");
                None
            }
        }
    })
}

/// Check the reader's answer (§3) and replace `memory/portrait.md` with it
/// (§4), in one store write. A refusal returns a correction when
/// `allow_retry` is set, and fails with its `portrait_*` code otherwise;
/// either way nothing is written.
///
/// # Errors
///
/// [`Error`]: a `portrait_*` refusal (when `allow_retry` is false), the
/// config, the redactor, or the store.
pub fn apply<E: PortError>(
    ctx: &Ctx<'_, E>,
    request: &PortraitApplyRequest,
) -> Result<PortraitApplied, Error<E>> {
    let config = ctx.store.read().tags().config()?;
    let redactor = ctx.redaction.redactor(&config).map_err(Error::Port)?;
    let masks = |text: &str| redactor.mask(text) != text;
    let checked = activity_output::from_output::<PortraitAnswer>(request.answer.clone())
        .map_err(|_| PortraitRefusal::Shape)
        .and_then(|answer| portrait::check(&answer, request.refs.len(), &masks).map(|()| answer));
    let answer = match checked {
        Ok(answer) => answer,
        Err(refusal) if request.allow_retry => {
            return Ok(PortraitApplied::Retry {
                code: refusal.code(),
                correction: refusal.correction(),
            });
        }
        Err(refusal) => {
            return Err(Error::Core(crate::store::refusal(
                kind(refusal),
                format!(
                    "the portrait was refused again ({}); memory/portrait.md is unchanged",
                    refusal.code()
                ),
            )));
        }
    };
    let header = Header {
        date: ctx.clock.now().date(),
        window: request.window.clone(),
        count: request.count,
        no_reply: request.no_reply,
        model: request.model(),
    };
    let text = portrait::render(&header, &answer, &request.refs);
    ctx.store
        .write(|tx| tx.memory().replace_portrait(&text))
        .map_err(Error::Core)?;
    Ok(PortraitApplied::Written {
        count: request.count,
        lines: answer.lines.len(),
    })
}

fn kind(refusal: PortraitRefusal) -> WriteRefusal {
    match refusal {
        PortraitRefusal::UnknownCite => WriteRefusal::PortraitUnknownCite,
        PortraitRefusal::ThinLine => WriteRefusal::PortraitThinLine,
        PortraitRefusal::Shape => WriteRefusal::PortraitShape,
        PortraitRefusal::Sensitive => WriteRefusal::PortraitSensitive,
    }
}
