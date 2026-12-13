//! Resolve only explicit, unambiguous references against visible retained bytes.

use scribe_store::{MessageRecord, PassageSpan};
use std::collections::BTreeMap;

use super::{Evidence, Filter, Outcome, Turn, span};
use crate::{ContentFrom, Entry, ProposalKind, ProposalState, SessionId, Snapshot, Speaker};

fn unique(record: &MessageRecord, text: &str) -> Option<PassageSpan> {
    let start = record.text.find(text)?;
    if text.is_empty() || record.text.rfind(text) != Some(start) {
        return None;
    }
    let passage = span(record, start, start + text.len());
    (record.passage(&passage) == Some(text)).then_some(passage)
}

fn recorded(entry: &Entry, record: &MessageRecord) -> Option<PassageSpan> {
    let quote = entry.quote.as_deref().unwrap_or(&entry.content);
    match &entry.content_from {
        ContentFrom::Instruction => {
            let line = unique(record, &entry.said)?;
            let start = entry.said.find(quote)?;
            if quote.is_empty() || entry.said.rfind(quote) != Some(start) {
                return None;
            }
            Some(span(
                record,
                line.start + start,
                line.start + start + quote.len(),
            ))
        }
        ContentFrom::Message { at, .. } if *at == record.at => unique(record, quote),
        ContentFrom::Message { .. } | ContentFrom::Agent => None,
    }
}

pub(super) fn collect(
    read: Snapshot<'_>,
    filter: &Filter,
    records: Vec<MessageRecord>,
    entries: Vec<Entry>,
    result: &mut Outcome,
) -> crate::Result<()> {
    let index: BTreeMap<_, _> = records
        .iter()
        .enumerate()
        .map(|(position, item)| ((&item.session, item.message.as_str()), position))
        .collect();
    let user_turn = |session: &SessionId, id: &str| {
        index
            .get(&(session, id))
            .map(|position| &records[*position])
            .filter(|item| item.role == Speaker::User)
    };
    let proposals = read.proposals().all()?;
    let mut matches: BTreeMap<usize, Vec<Evidence>> = BTreeMap::new();
    for entry in entries {
        let Some(cite) = &entry.cite else { continue };
        if cite.is_deleted()
            || filter
                .session
                .as_ref()
                .is_some_and(|session| session != &cite.session)
        {
            continue;
        }
        let (role, id) = match &entry.content_from {
            ContentFrom::Message { role, message, .. } => (*role, Some(message.as_str())),
            ContentFrom::Instruction => (Speaker::User, cite.message.as_deref()),
            ContentFrom::Agent => continue,
        };
        if filter.speaker.is_some_and(|speaker| speaker != role) {
            continue;
        }
        let resolved = id
            .and_then(|key| index.get(&(&cite.session, key)))
            .and_then(|position| {
                let item = &records[*position];
                if item.role != role || cite.message.is_none() {
                    return None;
                }
                recorded(&entry, item).map(|passage| (*position, passage))
            });
        let Some((position, passage)) = resolved else {
            if read.messages().reportable_gap(&cite.session, id)? {
                result.gaps.push(entry.id.to_string());
            }
            continue;
        };
        let instruction = cite
            .message
            .as_deref()
            .filter(|key| Some(*key) != id)
            .and_then(|key| user_turn(&cite.session, key))
            .and_then(|item| unique(item, &entry.said));
        let approval = if let Some(approval) = &entry.instruction {
            user_turn(&approval.session, &approval.message)
                .filter(|item| item.at == approval.at)
                .and_then(|item| unique(item, approval.quote.as_deref()?))
        } else {
            proposals
                .iter()
                .find(|proposal| {
                    proposal.older == entry.id
                        && proposal.kind == ProposalKind::Candidate
                        && proposal.state == ProposalState::Approved
                })
                .and_then(|proposal| proposal.settled_by.as_ref())
                .and_then(|approved| user_turn(&approved.session, approved.message.as_deref()?))
                .and_then(|item| unique(item, &entry.said))
        };
        matches.entry(position).or_default().push(Evidence {
            passage,
            entry: Some(entry.id.to_string()),
            instruction,
            approval,
        });
    }
    let reason = match (filter.tag.is_some(), filter.topic.is_some()) {
        (true, true) => "tag_and_topic",
        (true, false) => "tag",
        (false, _) => "topic",
    };
    for (position, record) in records.into_iter().enumerate() {
        if let Some(passages) = matches.remove(&position) {
            result.messages.push(Turn {
                record,
                reason,
                context: false,
                passages,
            });
        }
    }
    Ok(())
}
