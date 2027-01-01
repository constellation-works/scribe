//! Bounded request preparation and evidence verification for a ranker.
//! This module has no store access or inference side effects.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

use super::rule::{self, Corpus, Doc, Origin, RecordKind, SearchQuery};

const ENTRY_LIMIT: usize = 384;

const ENTRY_BYTES: usize = 96 * 1024;

const SESSION_LIMIT: usize = 50;

const SESSION_BYTES: usize = 24 * 1024;

const EXCERPT_BYTES: usize = 512;

const QUERY_BYTES: usize = 1024;

const REQUEST_BYTES: usize = 128 * 1024;

const RESPONSE_BYTES: usize = 4 * 1024;

/// Why paraphrase preparation or verification must fall back to lexical search.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The requested kind or visibility uses lexical search.
    #[error("paraphrase is unavailable for this search scope")]
    UnsupportedScope,
    /// The query or complete request does not fit.
    #[error("paraphrase input exceeds its byte limit")]
    InputLimit,
    /// The ranker response exceeds its limits or is inconsistent with its request.
    #[error("invalid paraphrase ranker response")]
    InvalidResponse,
    /// A source changed or is no longer eligible within the current scope.
    #[error("a paraphrase source changed or is out of scope")]
    SourceChanged,
    /// Encoding the fixed request failed.
    #[error("could not encode the paraphrase request")]
    Encoding,
}

/// Admission accounting for one of the request's two candidate arrays.
#[derive(Debug, Default, Serialize)]
pub struct Coverage {
    /// Eligible entries or ranked session units before caps.
    pub eligible: usize,
    /// Units in the model request.
    pub submitted: usize,
    /// Eligible units left out of the array.
    pub omitted: usize,
    /// Submitted units with excerpt boundaries shorter than their source.
    pub clipped: usize,
}

impl Coverage {
    /// Whether the ranker receives only part of this eligible population.
    #[must_use]
    pub fn partial(&self) -> bool {
        self.omitted != 0 || self.clipped != 0
    }
}

#[derive(Serialize)]
struct Excerpt {
    id: usize,
    text: String,
}

#[derive(Serialize)]
struct Payload<'a> {
    query: &'a str,
    entries: &'a [Excerpt],
    sessions: &'a [Excerpt],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    matches: Vec<Match>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Match {
    id: usize,
    quote: String,
}

#[derive(PartialEq, Eq)]
struct Revision {
    updated: OffsetDateTime,
    text: [u8; 32],
}

struct Source {
    cite: String,
    revision: Revision,
}

/// A quotation copied from currently eligible source text.
#[derive(Debug, PartialEq, Eq)]
pub struct VerifiedQuote {
    /// A citation recovered from the current local source.
    pub cite: String,
    /// Exact retained bytes from that source.
    pub quote: String,
}

/// Request bytes and the private mapping used to reconstruct verified evidence.
pub struct Prepared {
    query: SearchQuery,
    bytes: Vec<u8>,
    excerpts: Vec<Excerpt>,
    sources: Vec<Source>,
    /// Counts for all scoped active entries.
    pub entries: Coverage,
    /// Counts for the bounded BM25 session route. It does not exhaust sessions.
    pub sessions: Coverage,
}

impl Prepared {
    /// The only bytes a ranker receives.
    #[must_use]
    pub fn request(&self) -> &[u8] {
        &self.bytes
    }

    /// Decode the response and recover quotes from a fresh scoped corpus.
    ///
    /// The caller must reload the same group scope and current records after
    /// the ranker returns. An empty match array represents abstention.
    ///
    /// # Errors
    ///
    /// Rejects an invalid response or a citation whose source changed or left scope.
    pub fn verify(
        &self,
        response: &[u8],
        current: Corpus<'_>,
    ) -> Result<Vec<VerifiedQuote>, Error> {
        if response.len() > RESPONSE_BYTES {
            return Err(Error::InvalidResponse);
        }
        let response: Response =
            serde_json::from_slice(response).map_err(|_| Error::InvalidResponse)?;
        if response.matches.len() > self.query.limit.get().min(self.excerpts.len()) {
            return Err(Error::InvalidResponse);
        }
        if response.matches.is_empty() {
            return Ok(Vec::new());
        }
        let mut used = BTreeSet::new();
        let refreshed: BTreeMap<_, _> = scoped_docs(&self.query, current, &[])
            .into_iter()
            .map(|doc| (doc.item.cite.clone(), doc))
            .collect();
        response
            .matches
            .into_iter()
            .map(|hit| {
                let excerpt = self.excerpts.get(hit.id).ok_or(Error::InvalidResponse)?;
                let source = self.sources.get(hit.id).ok_or(Error::InvalidResponse)?;
                if !used.insert(hit.id) || unique_quote(&excerpt.text, &hit.quote).is_none() {
                    return Err(Error::InvalidResponse);
                }
                let source_now = refreshed.get(&source.cite).ok_or(Error::SourceChanged)?;
                if revision(source_now, current) != source.revision {
                    return Err(Error::SourceChanged);
                }
                let quote = unique_quote(&source_now.item.text, &hit.quote)
                    .ok_or(Error::InvalidResponse)?;
                Ok(VerifiedQuote {
                    cite: source_now.item.cite.clone(),
                    quote: quote.to_owned(),
                })
            })
            .collect()
    }
}

/// Prepare model input from the caller's already group-scoped search corpus.
///
/// Entries are admitted independently of lexical overlap. Visible session units
/// have a separate, bounded lexical shortlist.
///
/// # Errors
///
/// Rejects lexical-only scope, oversized input or failed request encoding.
pub fn prepare(query: &SearchQuery, corpus: Corpus<'_>) -> Result<Prepared, Error> {
    if query.include_hidden || matches!(query.kind, Some(RecordKind::Message | RecordKind::Memory))
    {
        return Err(Error::UnsupportedScope);
    }
    if query.terms.len() > QUERY_BYTES {
        return Err(Error::InputLimit);
    }
    let words = rule::words(&query.terms);
    let docs = scoped_docs(query, corpus, &words);
    let (mut entry_docs, session_docs): (Vec<_>, Vec<_>) = docs
        .into_iter()
        .partition(|doc| matches!(doc.origin, Origin::Entry(_)));
    entry_docs.sort_by(|left, right| {
        entry_created(right, corpus)
            .cmp(&entry_created(left, corpus))
            .then_with(|| left.item.cite.cmp(&right.item.cite))
    });
    let wanted = scribe_tools::text::tokens(&query.terms)
        .into_iter()
        .collect();
    let ranked = rule::rank(&words, corpus, session_docs, &wanted)
        .into_iter()
        .map(|(_, doc)| doc)
        .collect();
    let mut sources = Vec::new();
    let (entries, entry_coverage) =
        admit(entry_docs, corpus, ENTRY_LIMIT, ENTRY_BYTES, &mut sources)?;
    let (sessions, session_coverage) =
        admit(ranked, corpus, SESSION_LIMIT, SESSION_BYTES, &mut sources)?;
    let bytes = encode(&Payload {
        query: &query.terms,
        entries: &entries,
        sessions: &sessions,
    })?;
    if bytes.len() > REQUEST_BYTES {
        return Err(Error::InputLimit);
    }
    Ok(Prepared {
        query: query.clone(),
        bytes,
        excerpts: entries.into_iter().chain(sessions).collect(),
        sources,
        entries: entry_coverage,
        sessions: session_coverage,
    })
}

fn scoped_docs(query: &SearchQuery, corpus: Corpus<'_>, words: &[String]) -> Vec<Doc> {
    rule::store_docs(
        words,
        corpus,
        |entry| {
            entry.status == crate::entry::EntryStatus::Active && rule::keeps_entry(query, entry)
        },
        |record, segment| record.active && rule::keeps_unit(query, record, segment),
    )
}

fn entry_created(doc: &Doc, corpus: Corpus<'_>) -> OffsetDateTime {
    match doc.origin {
        Origin::Entry(index) => corpus.entries[index].created,
        Origin::Header(_) | Origin::Segment(..) => doc.at,
    }
}

fn revision(doc: &Doc, corpus: Corpus<'_>) -> Revision {
    let updated = match doc.origin {
        Origin::Entry(index) => corpus.entries[index].updated,
        Origin::Header(index) | Origin::Segment(index, _) => corpus.sessions[index].updated,
    };
    Revision {
        updated,
        text: Sha256::digest(doc.item.text.as_bytes()).into(),
    }
}

fn admit(
    docs: Vec<Doc>,
    corpus: Corpus<'_>,
    limit: usize,
    budget: usize,
    sources: &mut Vec<Source>,
) -> Result<(Vec<Excerpt>, Coverage), Error> {
    let mut coverage = Coverage {
        eligible: docs.len(),
        ..Coverage::default()
    };
    let mut excerpts = Vec::with_capacity(docs.len().min(limit));
    let mut bytes = 2;
    for doc in docs.into_iter().take(limit) {
        let text = &doc.item.text;
        let mut end = text.len().min(EXCERPT_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let excerpt = Excerpt {
            id: sources.len(),
            text: text[..end].to_owned(),
        };
        bytes += usize::from(!excerpts.is_empty()) + encode(&excerpt)?.len();
        if bytes > budget {
            break;
        }
        coverage.clipped += usize::from(end < text.len());
        sources.push(Source {
            cite: doc.item.cite.clone(),
            revision: revision(&doc, corpus),
        });
        excerpts.push(excerpt);
    }
    coverage.submitted = excerpts.len();
    coverage.omitted = coverage.eligible - coverage.submitted;
    Ok((excerpts, coverage))
}

fn unique_quote<'a>(text: &'a str, quote: &str) -> Option<&'a str> {
    if quote.trim().is_empty() {
        return None;
    }
    let start = text.find(quote)?;
    (text.rfind(quote) == Some(start)).then(|| &text[start..start + quote.len()])
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(value).map_err(|_| Error::Encoding)
}
