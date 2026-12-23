//! The messages a session pass keeps from its window (2_design.md §15.7):
//! each typed user turn, and each assistant turn a claim cites. Which turns
//! are kept at all is the entry app's (`app/entry/rule/message.rs`).

use scribe_tools::session_distill::PassMessage;

use crate::SessionId;
use crate::app::entry::{keeps, typed_turn};
use crate::claim::PassClaim;
use crate::entry::Speaker;
use crate::store::NewMessage;
use crate::transcript;

/// The messages to keep from one pass window: each user turn of `window`
/// with its own typed words left after fenced code is removed, and each
/// assistant turn a claim in `claims` cites. `transcript` gives each
/// message's time and an assistant turn's whole text; a message it does not
/// hold is skipped.
#[must_use]
pub fn window(
    session: &SessionId,
    window: &[PassMessage],
    transcript: &[transcript::Message],
    claims: &[PassClaim],
) -> Vec<NewMessage> {
    let line = |uuid: &str| {
        transcript
            .iter()
            .enumerate()
            .find(|(_, message)| message.uuid == uuid)
    };
    let mut kept: Vec<NewMessage> = window
        .iter()
        .filter(|message| message.role == Speaker::User)
        .filter_map(|message| {
            let (position, source) = line(&message.uuid)?;
            // His own words from the transcript: the window's text may be cut
            // to fit the model, and a hook has saved the whole message.
            let mut kept = typed_turn(session, source, &transcript::user_turn(source)?.own)?;
            kept.source_order = i64::try_from(position).ok();
            Some(kept)
        })
        .collect();
    for claim in claims {
        let candidate = &claim.candidate;
        if candidate.role != Speaker::Assistant {
            continue;
        }
        let Some(uuid) = candidate.cite.message.as_deref() else {
            continue;
        };
        if kept.iter().any(|message| message.message == uuid) {
            continue;
        }
        let Some((position, other_message)) =
            line(uuid).filter(|(_, source)| source.role == Speaker::Assistant)
        else {
            continue;
        };
        let text = other_message.text().trim().to_owned();
        if keeps(&text) {
            kept.push(NewMessage {
                session: session.clone(),
                message: uuid.to_owned(),
                role: Speaker::Assistant,
                at: other_message.at,
                source_order: i64::try_from(position).ok(),
                text,
            });
        }
    }
    kept
}
