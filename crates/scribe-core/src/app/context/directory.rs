//! One-hop projection. No recursion or persisted traversal state.

use scribe_store::catalog::AnchorKey;
use scribe_tools::anchor::subject_id;
use std::cmp::Reverse;
use std::collections::BTreeMap;

use super::Expansion;
use super::evidence::{Directory, Discovery, Line, Mentions, WORD_BUDGET, word_end};
use super::index::{Index, contains};
use crate::CommandError;

impl Index<'_> {
    pub fn page(
        &self,
        id: &str,
        slot: Option<&str>,
        cursor: Option<&str>,
        budget: usize,
    ) -> Result<Directory, CommandError> {
        let key = self.subject(id)?;
        let mut all = self.lines(key);
        all.retain(|line| slot.is_none_or(|record| record == line.slot));
        let total = all.len();
        let token = |offset: &str| {
            scribe_store::digest::prompt_sha256(&format!("{}:{id}:{slot:?}:{offset}", self.binding))
        };
        let invalid = || CommandError::Usage("stale or invalid directory cursor".into());
        // A cursor names a line and, inside an oversized value, a word offset.
        let (start, skip) = if let Some(raw) = cursor {
            let (position, check) = raw.split_once('.').ok_or_else(invalid)?;
            let (index, words) = position.split_once(':').unwrap_or((position, "0"));
            let offset = index.parse::<usize>().map_err(|_| invalid())?;
            let skip = words.parse::<usize>().map_err(|_| invalid())?;
            if offset >= total
                || token(position) != check
                || skip >= all[offset].value.split_whitespace().count().max(1)
            {
                return Err(invalid());
            }
            (offset, skip)
        } else {
            (0, 0)
        };
        let mut lines = Vec::new();
        let mut words = 0;
        let mut resume = None;
        for (turn, mut line) in all.into_iter().enumerate().skip(start).take(12) {
            if line.state == "declared" {
                line.later_mentions = Some(self.later(key, &line));
            }
            let from = if turn == start { skip } else { 0 };
            let fixed = line.slot.split_whitespace().count()
                + line.cite.split_whitespace().count()
                + 3
                + line.later_mentions.as_ref().map_or(0, |message| {
                    6 + message
                        .citations
                        .iter()
                        .map(|letter| letter.split_whitespace().count())
                        .sum::<usize>()
                });
            let begin = word_end(&line.value, from);
            let size = line.value[begin..].split_whitespace().count();
            if words + fixed + size > budget {
                if words > 0 || budget < WORD_BUDGET {
                    break;
                }
                // The first line alone exceeds a full page: show a bounded
                // run of its value and resume after it. At least one word
                // keeps every cursor moving forward.
                let keep = budget.saturating_sub(fixed).clamp(1, size);
                let stop = begin + word_end(&line.value[begin..], keep);
                line.value = line.value[begin..stop].trim_end().to_owned();
                line.value_from = from;
                line.value_truncated = keep < size;
                words += fixed + keep;
                if line.value_truncated {
                    resume = Some(format!("{turn}:{}", from + keep));
                }
                lines.push(line);
                break;
            }
            if from > 0 {
                line.value = line.value[begin..].to_owned();
                line.value_from = from;
            }
            words += fixed + size;
            lines.push(line);
        }
        let end = start + lines.len() - usize::from(resume.is_some());
        let next = resume.or_else(|| (end < total).then(|| end.to_string()));
        let mut citations = Vec::new();
        for &pos in self.subjects[key].iter().take(3) {
            let source = &self.sources[pos];
            let cost = 1 + source.citation.split_whitespace().count();
            if words + cost > budget {
                break;
            }
            words += cost;
            citations.push(format!("{} {}", source.date, source.citation));
        }
        Ok(Directory {
            subject: key.clone(),
            source_count: self.subjects[key].len(),
            citations,
            manifest: self
                .names
                .iter()
                .find(|name| name.key == *key)
                .map(|name| format!("{}@{}", name.path, name.revision)),
            shown: lines.len(),
            total,
            lines,
            next_cursor: next.map(|position| format!("{position}.{}", token(&position))),
            words,
        })
    }

    pub fn expand(&self, args: &Expansion) -> Result<Discovery, CommandError> {
        let key = self.subject(&args.id)?;
        let pos = self.subjects[key][0];
        let source = &self.sources[pos];
        let mut item = self.dossier(pos, source.keys[key]);
        let page = self.page(
            &args.id,
            args.slot.as_deref(),
            args.cursor.as_deref(),
            WORD_BUDGET,
        )?;
        let end = word_end(&item.text, WORD_BUDGET.saturating_sub(page.words));
        let truncated = page.next_cursor.is_some() || end < source.text.len();
        item.text.truncate(end);
        if let Some(span) = &mut item.passage {
            span.end = span.start + end;
        }
        let words = page.words + item.text.split_whitespace().count();
        item.subject_id = Some(args.id.clone());
        item.as_of = Some(source.date.clone());
        item.directory = Some(page);
        Ok(Discovery {
            status: "complete",
            layers: vec!["record", "anchors"],
            dossiers: vec![item],
            truncated,
            warnings: Vec::new(),
            words,
        })
    }

    fn subject(&self, id: &str) -> Result<&AnchorKey, CommandError> {
        self.subjects
            .keys()
            .find(|candidate| subject_id(candidate) == id)
            .ok_or_else(|| CommandError::Usage("no visible subject with that ID".into()))
    }

    fn later(&self, key: &AnchorKey, line: &Line) -> Mentions {
        let start = self
            .chronology
            .partition_point(|&pos| self.sources[pos].date <= line.as_of);
        let later = &self.chronology[start..];
        let truncated = later.len() > 512;
        let names: Vec<_> = self.names.iter().filter(|name| name.key == *key).collect();
        let mut count = 0;
        let mut citations = Vec::new();
        for &pos in later.iter().take(512) {
            let source = &self.sources[pos];
            if source.keys.contains_key(key)
                || contains(source.text, &line.value)
                || names.iter().any(|name| contains(source.text, &name.name))
            {
                count += 1;
                if count <= 3 {
                    citations.push(format!("{} {}", source.date, source.citation));
                }
            }
        }
        Mentions {
            label: "later mentions, not reconciled",
            count,
            citations,
            truncated,
        }
    }

    fn lines(&self, key: &AnchorKey) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut neighbors = BTreeMap::new();
        for &pos in &self.subjects[key] {
            let source = &self.sources[pos];
            for neighbor in source.keys.keys().filter(|candidate| *candidate != key) {
                neighbors
                    .entry(neighbor)
                    .or_insert_with(Vec::new)
                    .push(source);
            }
        }
        for (record, target) in self.facts.iter().filter(|(row, _)| row.key == *key) {
            let fact = &record.fact;
            let subject = target.as_ref().map(|other| {
                neighbors.remove(other);
                subject_id(other)
            });
            lines.push(Line {
                slot: fact.slot.clone(),
                value: fact.value.clone(),
                value_from: 0,
                value_truncated: false,
                state: "declared",
                as_of: fact.as_of.clone(),
                cite: format!("{}@{}", record.path, record.revision),
                evidence_count: 1,
                subject_id: subject,
                later_mentions: None,
            });
        }
        for (other, sources) in neighbors {
            if let Some(latest) = sources.iter().max_by_key(|record| &record.date) {
                lines.push(Line {
                    slot: other.kind.clone(),
                    value: other.value.clone(),
                    value_from: 0,
                    value_truncated: false,
                    state: "co-mentioned",
                    as_of: latest.date.clone(),
                    cite: latest.citation.clone(),
                    evidence_count: sources.len(),
                    subject_id: Some(subject_id(other)),
                    later_mentions: None,
                });
            }
        }
        lines.sort_by(|left, right| {
            (
                Reverse(&left.as_of),
                Reverse(left.evidence_count),
                &left.slot,
                &left.value,
            )
                .cmp(&(
                    Reverse(&right.as_of),
                    Reverse(right.evidence_count),
                    &right.slot,
                    &right.value,
                ))
        });
        lines
    }
}
