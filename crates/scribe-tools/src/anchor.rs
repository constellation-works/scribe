//! Fixed-rule anchors and explicitly named, read-only structural manifests.

use scribe_store::catalog::{AnchorKey, AnchorSpan, DeclaredEntity, DeclaredManifest};
use scribe_store::digest::bytes_sha256;
use serde::Deserialize;
use std::path::Path;

use crate::fs;

/// A malformed or unreadable operator-named manifest.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// The named file could not be read safely.
    #[error("cannot read declared anchor manifest: {0}")]
    Read(#[from] std::io::Error),
    /// The JSON schema was not satisfied.
    #[error("invalid declared anchor manifest: {0}")]
    Json(#[from] serde_json::Error),
    /// A field was empty, ambiguous or invalid.
    #[error("invalid declared anchor manifest: {0}")]
    Invalid(&'static str),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    entities: Vec<DeclaredEntity>,
}

/// Read exactly the explicitly supplied manifest, capped at 1 MiB.
/// No directory enumeration, includes, repository discovery or writes occur.
///
/// # Errors
/// Refuses links, non-files, oversized files, invalid JSON, duplicate identities
/// or names in a scope, and invalid dates or empty fields.
pub fn read_manifest(path: &Path) -> Result<DeclaredManifest, ManifestError> {
    let bytes = fs::read_no_follow(path, 1024 * 1024)?;
    let manifest: Manifest = serde_json::from_slice(&bytes)?;
    if manifest.version != 1 {
        return Err(ManifestError::Invalid("expected version 1"));
    }
    let manifest = DeclaredManifest {
        path: path
            .to_str()
            .ok_or(ManifestError::Invalid("path is not UTF-8"))?
            .to_owned(),
        revision: bytes_sha256(&bytes),
        entities: manifest.entities,
    };
    manifest.validate().map_err(ManifestError::Invalid)?;
    Ok(manifest)
}

/// Stable anchored subject ID; length prefixes make identity encoding unambiguous.
#[must_use]
pub fn subject_id(key: &AnchorKey) -> String {
    let mut bytes = Vec::new();
    for field in [&key.kind, &key.value, &key.scope] {
        bytes.extend_from_slice(field.len().to_string().as_bytes());
        bytes.push(b':');
        bytes.extend_from_slice(field.as_bytes());
    }
    format!("anchor-{}", bytes_sha256(&bytes))
}

/// Extract references without reading files or consulting a clock.
/// Repository/PR slugs fold ASCII case; paths and URL paths retain case.
/// Bare PR numbers and paths use the explicit scope. Ambiguous bare words
/// are not repository identities. Spans always index the original UTF-8 text.
#[must_use]
pub fn scan(text: &str, scope: &str) -> Vec<AnchorSpan> {
    let mut anchors = Vec::new();
    let mut start = None;
    for (offset, character) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if character.is_whitespace()
            || matches!(
                character,
                '`' | '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';'
            )
        {
            if let Some(begin) = start.take() {
                let token = text[begin..offset].trim_end_matches(['.', ':', '!', '?']);
                if let Some((kind, value)) = reference(token) {
                    anchors.push(AnchorSpan {
                        key: AnchorKey {
                            kind: kind.to_owned(),
                            value,
                            scope: scope.to_owned(),
                        },
                        start: begin,
                        end: begin + token.len(),
                    });
                }
            }
        } else if start.is_none() {
            start = Some(offset);
        }
    }
    anchors
}

/// Match exact declared names in the same scope, preserving manifest identity.
#[must_use]
pub fn scan_declared(text: &str, scope: &str, manifest: &DeclaredManifest) -> Vec<AnchorSpan> {
    let mut anchors = Vec::new();
    for entity in &manifest.entities {
        if entity.scope != scope {
            continue;
        }
        for name in &entity.names {
            for (start, matched) in text.match_indices(name) {
                let end = start + matched.len();
                if text[..start].chars().next_back().is_some_and(word)
                    || text[end..].chars().next().is_some_and(word)
                {
                    continue;
                }
                anchors.push(AnchorSpan {
                    key: AnchorKey {
                        kind: "declared".to_owned(),
                        value: entity.id.clone(),
                        scope: scope.to_owned(),
                    },
                    start,
                    end,
                });
            }
        }
    }
    anchors.sort_by(|left, right| {
        (left.start, left.end, &left.key).cmp(&(right.start, right.end, &right.key))
    });
    anchors.dedup();
    anchors
}

fn word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn slug(text: &str) -> bool {
    let Some((owner, repository)) = text.split_once('/') else {
        return false;
    };
    !owner.starts_with('.')
        && [owner, repository].into_iter().all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        })
}

fn reference(token: &str) -> Option<(&'static str, String)> {
    for prefix in ["https://", "http://"] {
        if token
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        {
            let rest = &token[prefix.len()..];
            let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            if host_end == 0 {
                return None;
            }
            return Some((
                "url",
                format!(
                    "{prefix}{}{}",
                    rest[..host_end].to_ascii_lowercase(),
                    &rest[host_end..]
                ),
            ));
        }
    }
    for (prefix, kind) in [("e-", "entry"), ("ORB-", "task")] {
        if let Some(digits) = token.strip_prefix(prefix).filter(|digits| number(digits)) {
            let digits = digits.trim_start_matches('0');
            return Some((
                kind,
                format!("{prefix}{}", if digits.is_empty() { "0" } else { digits }),
            ));
        }
    }
    if let Some((repository, digits)) = token.rsplit_once('#')
        && number(digits)
        && (repository.is_empty() || slug(repository))
    {
        let digits = digits.trim_start_matches('0');
        return Some((
            "pull_request",
            format!(
                "{}#{}",
                repository.to_ascii_lowercase(),
                if digits.is_empty() { "0" } else { digits }
            ),
        ));
    }
    if token.contains('/') || token.contains('\\') {
        if slug(token)
            && !token
                .rsplit('/')
                .next()
                .is_some_and(|name| name.contains('.'))
        {
            return Some(("repository", token.to_ascii_lowercase()));
        }
        if !token.contains("://") && token.len() > 1 {
            return Some((
                "path",
                token.strip_prefix("./").unwrap_or(token).replace('\\', "/"),
            ));
        }
    }
    if token.rsplit_once('.').is_some_and(|(name, extension)| {
        !name.is_empty()
            && matches!(
                extension,
                "rs" | "md" | "toml" | "json" | "py" | "sh" | "ts" | "js" | "yaml" | "yml"
            )
    }) {
        return Some(("path", token.to_owned()));
    }
    None
}
