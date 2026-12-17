//! Read-only catalog generation, citation visibility and scoped FTS routes.

use std::collections::{BTreeMap, BTreeSet};

use super::read::catalog_rows;
use crate::driver::sqlite::db_error;
use crate::driver::sqlite::schema::CATALOG_VERSION;
use crate::repository::{Access, Messages, ReadContext};
use crate::{Error, Result, SessionId};

impl<A: Access> Messages<'_, A> {
    /// Fingerprint the database identity, schema and catalog generation.
    ///
    /// # Errors
    /// Returns the store's read errors.
    pub fn catalog_stamp(&self) -> Result<Option<String>> {
        let read = A::read_context(&self.context);
        let (stamp, _) = ReadContext::read_database(read.root, |conn, version, path| {
            if version == 0 {
                return Ok(None);
            }
            let generation = if version >= CATALOG_VERSION {
                "message_generation"
            } else {
                "0"
            };
            conn.query_row(
                &format!("SELECT store_id, {generation} FROM meta WHERE id = 1"),
                [],
                |row| {
                    let id: String = row.get(0)?;
                    let generation: i64 = row.get(1)?;
                    Ok(Some(crate::digest::prompt_sha256(&format!(
                        "{version}:{generation}:{id}"
                    ))))
                },
            )
            .map_err(|error| db_error("read", path, error))
        })?;
        Ok(stamp)
    }

    /// Whether a missing citation may be reported as a gap. Suppress tombstones,
    /// group-only messages and inaccessible sessions even when the entry survives.
    ///
    /// # Errors
    /// Returns the store's read errors.
    pub fn reportable_gap(&self, session: &SessionId, message: Option<&str>) -> Result<bool> {
        let read = A::read_context(&self.context);
        let (allowed, _) = ReadContext::read_database(read.root, |conn, version, path| {
            // Older schemas lack per-message tombstones. Entry deletion there
            // detaches provenance. Still check every available visibility rule.
            let hidden = match version {
                0..=2 => "0",
                3 => "EXISTS (SELECT 1 FROM sessions WHERE provider_session=?1 AND active=0)",
                _ => {
                    "EXISTS (SELECT 1 FROM sessions WHERE provider_session=?1
                       AND (active=0 OR forgotten IS NOT NULL))"
                }
            };
            let group = if version >= 11 {
                "EXISTS (SELECT 1 FROM messages WHERE session=?1 AND message=?2 AND group_only=1)"
            } else {
                "0"
            };
            let erased = if version >= CATALOG_VERSION {
                "EXISTS (SELECT 1 FROM forgotten_messages WHERE session=?1 AND message=?2)"
            } else {
                "0"
            };
            conn.query_row(
                &format!(
                    "SELECT ?1 IS NOT NULL AND (?2 IS NULL OR length(?2)>0)
                          AND NOT ({hidden} OR {group} OR {erased})"
                ),
                (session.as_str(), message),
                |row| row.get(0),
            )
            .map_err(|error| db_error("read", path, error))
        })?;
        Ok(allowed)
    }

    /// Sessions with a complete last window, restricted to the requested scope.
    /// Read all windows in one query even for a whole-catalog listing.
    ///
    /// # Errors
    /// Returns the store's read errors.
    pub fn covered_sessions(&self, sessions: &BTreeSet<&SessionId>) -> Result<BTreeSet<String>> {
        let read = A::read_context(&self.context);
        let (covered, _) = ReadContext::read_database(read.root, |conn, version, path| {
            if version < CATALOG_VERSION {
                return Ok(BTreeSet::new());
            }
            let ids =
                serde_json::to_string(sessions).map_err(|error| Error::corrupt(path, error))?;
            let fail = |error| db_error("read", path, error);
            let mut statement = conn
                .prepare(
                    "SELECT session FROM message_coverage
                 WHERE session IN (SELECT value FROM json_each(?1))
                   AND NOT order_unavailable AND NOT text_unavailable
                   AND NOT EXISTS (SELECT 1 FROM sessions WHERE provider_session=session
                       AND (active=0 OR forgotten IS NOT NULL))",
                )
                .map_err(fail)?;
            statement
                .query_map([ids], |row| row.get(0))
                .map_err(fail)?
                .collect::<std::result::Result<_, _>>()
                .map_err(fail)
        })?;
        Ok(covered)
    }

    /// Match eligible sessions only. Return the first matched byte and hit count
    /// per source. Local counts avoid corpus statistics from outside the scope.
    ///
    /// # Errors
    /// Returns index availability and store read errors.
    pub fn passage_hits(
        &self,
        tokens: &[String],
        sessions: &[&SessionId],
        stemmed: bool,
    ) -> Result<BTreeMap<(String, String), (usize, usize)>> {
        let read = A::read_context(&self.context);
        let query = if stemmed {
            tokens
                .iter()
                .map(|token| format!("\"{}\"", token.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(" OR ")
        } else {
            super::fts_query(tokens)
        };
        let (hits, _) = ReadContext::read_database(read.root, |conn, version, path| {
            if version == 0 || (stemmed && version < CATALOG_VERSION) {
                return Err(Error::MessageIndexUnavailable);
            }
            let index = if stemmed {
                "messages_fts_stemmed"
            } else {
                "messages_fts"
            };
            let source = catalog_rows(version);
            let ids =
                serde_json::to_string(sessions).map_err(|error| Error::corrupt(path, error))?;
            let fail = |error| db_error("read", path, error);
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT m.session, m.message, m.text, highlight({index}, 0, char(1), '')
                 FROM {index} JOIN ({source}) m ON m.id = {index}.rowid
                 WHERE m.session IN (SELECT value FROM json_each(?1)) AND {index} MATCH ?2"
                ))
                .map_err(fail)?;
            let mut rows = stmt.query((ids, query)).map_err(fail)?;
            let mut hits = BTreeMap::new();
            while let Some(row) = rows.next().map_err(fail)? {
                let text: String = row.get(2).map_err(fail)?;
                let marked: String = row.get(3).map_err(fail)?;
                // Compare original bytes so control characters in stored text
                // cannot manufacture hits. FTS tokens cannot start with U+0001.
                let start = text
                    .bytes()
                    .zip(marked.bytes())
                    .position(|(original, highlighted)| original != highlighted)
                    .unwrap_or(0);
                hits.insert(
                    (row.get(0).map_err(fail)?, row.get(1).map_err(fail)?),
                    (start, marked.len().saturating_sub(text.len())),
                );
            }
            Ok(hits)
        })?;
        Ok(hits)
    }
}
