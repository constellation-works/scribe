//! Derived anchor records. These never replace the original stored passages.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// A normalized reference and its identity scope.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorKey {
    /// Fixed rule name: entry, task, pull_request, repository, path, url, declared.
    pub kind: String,
    /// Canonical reference; exact spelling for case-sensitive references.
    pub value: String,
    /// Identity namespace supplied by the caller.
    pub scope: String,
}

/// A reference's half-open UTF-8 byte range in retained text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorSpan {
    /// Stable identity.
    pub key: AnchorKey,
    /// Inclusive byte offset.
    pub start: usize,
    /// Exclusive byte offset.
    pub end: usize,
}

/// An explicitly declared entity, including its exact matching names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredEntity {
    /// Operator's stable entity ID.
    pub id: String,
    /// Exact names, without case folding or alias inference.
    pub names: Vec<String>,
    /// Identity namespace.
    pub scope: String,
    /// Durable slots declared by the operator.
    pub facts: Vec<DeclaredFact>,
}

/// A declared durable slot, always accompanied by its effective date.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredFact {
    /// Slot name.
    pub slot: String,
    /// Declared value.
    pub value: String,
    /// Effective ISO calendar date (YYYY-MM-DD).
    pub as_of: String,
}

/// Provenance of the only manifest file the operator named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredManifest {
    /// Explicit path, not a discovered repository file.
    pub path: String,
    /// SHA-256 of the exact file bytes.
    pub revision: String,
    /// Declared entities.
    pub entities: Vec<DeclaredEntity>,
}

impl DeclaredManifest {
    /// Validate provenance and exact declared identities without reading a file.
    ///
    /// # Errors
    /// An empty field, duplicate identity/name/slot, invalid date or invalid hash.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.path.is_empty()
            || self.revision.len() != 64
            || !self.revision.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("invalid declared manifest provenance");
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for entity in &self.entities {
            if entity.id.trim().is_empty()
                || entity.scope.trim().is_empty()
                || entity.names.is_empty()
                || !ids.insert((&entity.scope, &entity.id))
            {
                return Err("empty or duplicate entity");
            }
            for name in &entity.names {
                if name.trim().is_empty() || !names.insert((&entity.scope, name)) {
                    return Err("empty or ambiguous exact name");
                }
            }
            let mut slots = BTreeSet::new();
            for fact in &entity.facts {
                let date = time::macros::format_description!("[year]-[month]-[day]");
                if fact.slot.trim().is_empty()
                    || fact.value.trim().is_empty()
                    || !slots.insert(&fact.slot)
                    || time::Date::parse(&fact.as_of, date).is_err()
                {
                    return Err("invalid or duplicate fact slot");
                }
            }
        }
        Ok(())
    }
}

/// An eligible source as observed by a rebuild's read snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogSource {
    /// Message or entry.
    pub kind: String,
    /// Provider session ID; empty for a standalone entry.
    pub session: String,
    /// Provider message ID or entry ID.
    pub id: String,
    /// Revision of the source, including retained text.
    pub revision: String,
    /// Identity namespace.
    pub scope: String,
    /// Original retained passage bytes.
    pub text: String,
}

/// An independently readable inventory; derived progress never advances capture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogInventory {
    /// Mutation epoch used to reject stale workers, including ABA edits.
    pub epoch: i64,
    /// Eligible stored sources in stable order.
    pub sources: Vec<CatalogSource>,
}

/// Anchors extracted from one inventory source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogPassage {
    /// Exact snapshot used for extraction.
    pub source: CatalogSource,
    /// Window identity supplied by the indexing caller.
    pub window_id: String,
    /// Fixed-rule references in this source.
    pub anchors: Vec<AnchorSpan>,
}

/// A visible anchor with source and generation provenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogAnchor {
    /// Stable reference and original byte range.
    pub span: AnchorSpan,
    /// Source family.
    pub source_kind: String,
    /// Provider session, or empty for a standalone entry.
    pub session: String,
    /// Provider message ID or entry ID.
    pub message: String,
    /// Revision observed during extraction.
    pub revision: String,
    /// Extraction window.
    pub window_id: String,
}

/// A declared exact name with file provenance, suitable for a citation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredAnchorRecord {
    /// Explicitly named file.
    pub path: String,
    /// SHA-256 of the named file's bytes.
    pub revision: String,
    /// Declared entity identity (kind is `declared`).
    pub key: AnchorKey,
    /// Exact matching name.
    pub name: String,
}

/// A durable declared fact with file provenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredFactRecord {
    /// Explicitly named file.
    pub path: String,
    /// SHA-256 of the named file's bytes.
    pub revision: String,
    /// Declared entity identity (kind is `declared`).
    pub key: AnchorKey,
    /// The slot, value and effective date.
    pub fact: DeclaredFact,
}
