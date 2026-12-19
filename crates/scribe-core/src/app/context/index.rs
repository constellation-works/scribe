//! Intersect derived rows with authorized sources before building any links.

use scribe_store::MessageRecord;
use scribe_store::catalog::{AnchorKey, DeclaredAnchorRecord, DeclaredFactRecord};
use scribe_tools::anchor;
use std::collections::{BTreeMap, BTreeSet};

use super::evidence::{Dossier, WORD_BUDGET, excerpt};
use crate::{Entry, Project, SessionRecord, Snapshot};

pub(super) struct Source<'a> {
    pub text: &'a str,
    pub date: String,
    pub project: Option<&'a Project>,
    pub citation: String,
    pub keys: BTreeMap<AnchorKey, usize>,
}

pub(super) struct Index<'a> {
    pub binding: String,
    pub chronology: Vec<usize>,
    pub generation: Option<(i64, i64)>,
    pub sessions: &'a [SessionRecord],
    pub records: &'a [MessageRecord],
    pub entries: &'a [Entry],
    pub sources: Vec<Source<'a>>,
    pub subjects: BTreeMap<AnchorKey, Vec<usize>>,
    pub names: Vec<DeclaredAnchorRecord>,
    pub facts: Vec<(DeclaredFactRecord, Option<AnchorKey>)>,
}

impl<'a> Index<'a> {
    pub fn load(
        read: Snapshot<'_>,
        generation: Option<(i64, i64)>,
        project: Option<Project>,
        sessions: &'a [SessionRecord],
        records: &'a [MessageRecord],
        entries: &'a [Entry],
    ) -> crate::Result<Self> {
        let projects: BTreeMap<_, _> = sessions
            .iter()
            .map(|record| (&record.id, &record.project))
            .collect();
        let mut positions = BTreeMap::new();
        let mut sources = Vec::new();
        for item in records {
            positions.insert(
                (
                    String::from("message"),
                    item.session.to_string(),
                    item.message.clone(),
                ),
                sources.len(),
            );
            sources.push(Source {
                text: &item.text,
                date: item.at.date().to_string(),
                project: projects.get(&item.session).copied(),
                citation: format!(
                    "session:{}#{}@{}",
                    item.session, item.message, item.revision
                ),
                keys: BTreeMap::new(),
            });
        }
        for entry in entries {
            positions.insert(
                (String::from("entry"), String::new(), entry.id.to_string()),
                sources.len(),
            );
            sources.push(Source {
                text: &entry.content,
                date: entry.updated.date().to_string(),
                project: Some(&entry.project),
                citation: format!("{}@{}", entry.id, entry.updated),
                keys: BTreeMap::new(),
            });
        }
        let mut subjects = BTreeMap::new();
        let mut names = Vec::new();
        let mut facts = Vec::new();
        if generation.is_some() {
            for hit in read.catalog().anchors()? {
                let Some(&pos) = positions.get(&(hit.source_kind, hit.session, hit.message)) else {
                    continue;
                };
                let source = &mut sources[pos];
                if source.text.get(hit.span.start..hit.span.end).is_none() {
                    return Err(crate::Error::MessageCursor);
                }
                source.keys.entry(hit.span.key).or_insert(hit.span.start);
            }
            for (pos, source) in sources.iter().enumerate() {
                for key in source.keys.keys() {
                    subjects
                        .entry(key.clone())
                        .or_insert_with(Vec::new)
                        .push(pos);
                }
            }
            names = read.catalog().declarations()?;

            // A hidden same-scope referent must never fall through to a namesake.
            for row in read.catalog().declared_facts()? {
                if !subjects.contains_key(&row.key) {
                    continue;
                }
                let mut matching = names.iter().filter(|name| name.name == row.fact.value);
                let target = if let Some(first) = matching.next() {
                    let local = names.iter().find(|name| {
                        name.name == row.fact.value && name.key.scope == row.key.scope
                    });
                    let target = match local {
                        Some(local) => local,
                        None if matching.next().is_none() => first,
                        None => continue,
                    };
                    if !subjects.contains_key(&target.key) {
                        continue;
                    }
                    Some(target.key.clone())
                } else {
                    None
                };
                facts.push((row, target));
            }
            names.retain(|name| subjects.contains_key(&name.key));
        }
        let mut chronology = Vec::new();
        if !facts.is_empty() {
            chronology.extend(0..sources.len());
            chronology.sort_by_key(|&pos| (&sources[pos].date, &sources[pos].citation));
        }
        let binding = if generation.is_some() {
            scribe_store::digest::prompt_sha256(&format!(
                "{generation:?}:{project:?}:{:?}",
                read.messages().catalog_stamp()?
            ))
        } else {
            String::new()
        };
        Ok(Self {
            binding,
            chronology,
            generation,
            sessions,
            records,
            entries,
            sources,
            subjects,
            names,
            facts,
        })
    }

    pub fn dossier(&self, pos: usize, start: usize) -> Dossier {
        let source = &self.sources[pos];
        let item = self.records.get(pos);
        let passage = item.map(|message| excerpt(message, start, WORD_BUDGET));
        let text = passage
            .as_ref()
            .map_or(source.text, |span| &source.text[span.start..span.end]);
        Dossier {
            subject_id: None,
            as_of: None,
            directory: None,
            tentative: None,
            kind: if item.is_some() { "message" } else { "entry" },
            cite: item.map_or_else(
                || self.entries[pos - self.records.len()].id.to_string(),
                |message| format!("session:{}", message.session),
            ),
            project: source.project.cloned(),
            text: text.to_owned(),
            passage,
            speaker: item.map(|message| message.role),
            fidelity: item.map(|message| message.fidelity),
            routes: BTreeMap::new(),
            score: 0.into(),
        }
    }

    pub fn name_hits(&self, terms: &str) -> Vec<(usize, usize, usize)> {
        if self.generation.is_none() {
            return Vec::new();
        }
        let names: BTreeSet<_> = terms
            .split(|letter: char| !letter.is_alphanumeric())
            .filter(|word| word.starts_with(char::is_uppercase))
            .chain(
                self.names
                    .iter()
                    .filter(|name| contains(terms, &name.name))
                    .map(|name| name.name.as_str()),
            )
            .collect();
        self.sources
            .iter()
            .enumerate()
            .filter_map(|(pos, source)| {
                let mut offsets = names.iter().filter_map(|name| offset(source.text, name));
                offsets
                    .next()
                    .map(|start| (pos, start, 1 + offsets.count()))
            })
            .collect()
    }

    pub fn matching_keys(&self, terms: &str) -> BTreeSet<AnchorKey> {
        let references: BTreeSet<_> = anchor::scan(terms, "")
            .into_iter()
            .map(|hit| (hit.key.kind, hit.key.value))
            .collect();
        let mut keys: BTreeSet<_> = self
            .names
            .iter()
            .filter(|name| contains(terms, &name.name))
            .map(|name| name.key.clone())
            .collect();
        for candidate in self.subjects.keys() {
            if references.contains(&(candidate.kind.clone(), candidate.value.clone()))
                || contains(terms, &format!("{}:{}", candidate.kind, candidate.value))
            {
                keys.insert(candidate.clone());
            }
        }
        keys
    }

    // A repeated proper name can prompt inspection but never joins two records.
    pub fn tentative(&self, pos: usize) -> Option<String> {
        let source = &self.sources[pos];
        let words: Vec<_> = source
            .text
            .split_whitespace()
            .map(|word| word.trim_matches(|letter: char| !letter.is_alphanumeric()))
            .collect();
        for (position, name) in words.iter().enumerate() {
            if name.len() < 3
                || !name.starts_with(char::is_uppercase)
                || matches!(
                    *name,
                    "The"
                        | "Our"
                        | "Workshops"
                        | "This"
                        | "That"
                        | "Design"
                        | "For"
                        | "They"
                        | "These"
                        | "With"
                )
            {
                continue;
            }
            let label = if let Some(next) = words.get(position + 1).filter(|word| {
                matches!(
                    **word,
                    "network" | "committee" | "team" | "group" | "project"
                )
            }) {
                format!("{name} {next}")
            } else if position == 0 {
                // Initial capitalization alone is no evidence of a proper name.
                continue;
            } else {
                name.to_string()
            };
            if self
                .sources
                .iter()
                .enumerate()
                .any(|(other, record)| other != pos && contains(record.text, &label))
            {
                return Some(format!("possibly the same {label}"));
            }
        }
        None
    }
}

pub(super) fn contains(text: &str, name: &str) -> bool {
    offset(text, name).is_some()
}

fn offset(text: &str, name: &str) -> Option<usize> {
    let word = |letter: char| letter.is_alphanumeric() || letter == '_';
    text.match_indices(name).find_map(|(start, _)| {
        (!text[..start].chars().next_back().is_some_and(word)
            && !text[start + name.len()..].chars().next().is_some_and(word))
        .then_some(start)
    })
}
