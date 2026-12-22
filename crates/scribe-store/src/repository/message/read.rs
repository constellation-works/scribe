//! Scoped catalog reads and passage resolution.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::path::Path;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

#[cfg(test)]
use super::MatchScope;
#[cfg(test)]
use super::read_matches;
#[cfg(test)]
use crate::MessageCoverage;
#[cfg(test)]
use crate::MessageSearch;
#[cfg(test)]
use crate::driver::sqlite::OptionalExtension;
use crate::driver::sqlite::schema::CATALOG_VERSION;
use crate::driver::sqlite::{Conn, SqlRow, db_error};
use crate::repository::{Access, Messages, ReadContext};
use crate::{
    Error, MessageAround, MessageFidelity, MessageListFilter, MessagePage, MessagePageCursor,
    MessageReadScope, MessageRecord, OrderCertainty, PassageSpan, Result, SessionId, Speaker,
};

/// UTC timestamps use a variable-width fractional part, so compare the
/// second and fraction separately (a whole second precedes its fractions).
const MESSAGE_ORDER: &str = "session, CASE WHEN NOT uncertain THEN source_order END,
    substr(at, 1, 19), rtrim(substr(at, 20), 'Z'), message";

impl MessageRecord {
    /// Resolve a nonempty passage in this exact revision of the retained text.
    /// An invalid byte boundary, different message or stale revision returns `None`.
    #[must_use]
    pub fn passage(&self, span: &PassageSpan) -> Option<&str> {
        if self.session != span.session
            || self.message != span.message
            || self.revision != span.revision
            || span.start >= span.end
        {
            return None;
        }
        self.text.get(span.start..span.end)
    }
}

impl<A: Access> Messages<'_, A> {
    /// Page through visible turns, grouping them by session id. Inside each
    /// session, order by verified source positions when all visible turns have
    /// one, else by provider timestamp and message id.
    ///
    /// # Errors
    ///
    /// The store's read errors, or an inapplicable continuation.
    pub fn list_messages(
        &self,
        filter: &MessageListFilter,
        scope: &MessageReadScope,
        limit: NonZeroU32,
        cursor: Option<&MessagePageCursor>,
    ) -> Result<MessagePage> {
        let read = A::read_context(&self.context);
        let (page, _) = ReadContext::read_database(read.root, |conn, version, path| {
            // Take a single WAL read snapshot for the generation and rows.
            // Repository reads inside Store::write already share its snapshot.
            let snapshot = conn
                .is_autocommit()
                .then(|| conn.unchecked_transaction())
                .transpose()
                .map_err(|error| db_error("read", path, error))?;
            list_page(
                snapshot.as_deref().unwrap_or(conn),
                version,
                path,
                filter,
                scope,
                limit,
                cursor,
            )
            .map(Some)
        })?;
        match page {
            Some(page) => Ok(page),
            None if cursor.is_some() => Err(Error::MessageCursor),
            None => Ok(MessagePage::default()),
        }
    }

    /// Read the target and up to `around` retained turns on each side,
    /// in the same session and authorized scope.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn show_message_around(
        &self,
        session: &SessionId,
        message: &str,
        around: u32,
        scope: &MessageReadScope,
    ) -> Result<Option<MessageAround>> {
        if scoped_session(scope).is_some_and(|allowed| allowed != session) {
            return Ok(None);
        }
        let read = A::read_context(&self.context);
        let (around, _) = ReadContext::read_database(read.root, |conn, version, path| {
            if version == 0 {
                return Ok(None);
            }
            let source = catalog_rows(version);
            let sort = MESSAGE_ORDER;
            let mut select = conn
                .prepare(&format!(
                    "WITH visible AS ({source}),
                      ordered AS (
                          SELECT v.*, row_number() OVER (ORDER BY {sort}) AS position
                          FROM visible v WHERE v.session = ?1
                      ),
                      target AS (SELECT position FROM ordered WHERE message = ?2)
                 SELECT o.session, o.message, o.role, o.at, o.text, o.source_order,
                        o.revision, o.fidelity, o.uncertain
                 FROM ordered o CROSS JOIN target t
                 WHERE o.position BETWEEN t.position - ?3 AND t.position + ?3
                 ORDER BY o.position"
                ))
                .map_err(|error| db_error("read", path, error))?;
            let mut rows = select
                .query((session.as_str(), message, around))
                .map_err(|error| db_error("read", path, error))?;
            let mut before = Vec::new();
            let mut target = None;
            let mut after = Vec::new();
            while let Some(row) = rows.next().map_err(|error| db_error("read", path, error))? {
                let record = record(row, path)?;
                if record.message == message {
                    target = Some(record);
                } else if target.is_some() {
                    after.push(record);
                } else {
                    before.push(record);
                }
            }
            Ok(target.map(|message| MessageAround {
                before,
                message,
                after,
            }))
        })?;
        Ok(around)
    }

    /// The sessions in scope that hold a visible turn with this provider id,
    /// in id order. Provider ids are only unique within a session.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn message_sessions(
        &self,
        message: &str,
        scope: &MessageReadScope,
    ) -> Result<Vec<SessionId>> {
        let read = A::read_context(&self.context);
        let (found, _) = ReadContext::read_database(read.root, |conn, version, path| {
            if version == 0 {
                return Ok(None);
            }
            let source = catalog_rows(version);
            let mut select = conn
                .prepare(&format!(
                    "WITH visible AS ({source})
                     SELECT DISTINCT session FROM visible WHERE message = ?1 ORDER BY session"
                ))
                .map_err(|error| db_error("read", path, error))?;
            let rows = select
                .query_map([message], |row| row.get::<_, String>(0))
                .map_err(|error| db_error("read", path, error))?;
            let mut sessions = Vec::new();
            for row in rows {
                let id = row.map_err(|error| db_error("read", path, error))?;
                sessions.push(id.parse().map_err(|_| {
                    Error::corrupt(path, "a message row has a bad session id".to_owned())
                })?);
            }
            Ok(Some(sessions))
        })?;
        let mut sessions = found.unwrap_or_default();
        if let Some(allowed) = scoped_session(scope) {
            sessions.retain(|session| session == allowed);
        }
        Ok(sessions)
    }

    /// The provider ids that more than one session in the catalog holds.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn shared_ids(&self) -> Result<BTreeSet<String>> {
        let read = A::read_context(&self.context);
        let (found, _) = ReadContext::read_database(read.root, |conn, version, path| {
            if version == 0 {
                return Ok(None);
            }
            let source = catalog_rows(version);
            let mut select = conn
                .prepare(&format!(
                    "WITH visible AS ({source})
                     SELECT message FROM visible GROUP BY message
                     HAVING count(DISTINCT session) > 1"
                ))
                .map_err(|error| db_error("read", path, error))?;
            let rows = select
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| db_error("read", path, error))?;
            rows.collect::<std::result::Result<_, _>>()
                .map(Some)
                .map_err(|error| db_error("read", path, error))
        })?;
        Ok(found.unwrap_or_default())
    }

    /// Read known coverage for an authorized session. An older database or a
    /// session without a processed window has no coverage row.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    #[cfg(test)]
    pub fn message_coverage(
        &self,
        session: &SessionId,
        scope: &MessageReadScope,
    ) -> Result<Option<MessageCoverage>> {
        if scoped_session(scope).is_some_and(|allowed| allowed != session) {
            return Ok(None);
        }
        let read = A::read_context(&self.context);
        let (coverage, _) = ReadContext::read_database(read.root, |conn, version, path| {
            if version < CATALOG_VERSION {
                return Ok(None);
            }
            conn.query_row(
                "SELECT start, end, source_revision, order_unavailable, text_unavailable
                 FROM message_coverage WHERE session = ?1 AND NOT EXISTS (
                     SELECT 1 FROM sessions WHERE provider_session = ?1
                       AND (forgotten IS NOT NULL OR active = 0)
                 )",
                [session.as_str()],
                |row| {
                    Ok(MessageCoverage {
                        session: session.clone(),
                        start: row.get(0)?,
                        end: row.get(1)?,
                        source_revision: row.get(2)?,
                        order_unavailable: row.get(3)?,
                        text_unavailable: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(|error| db_error("read", path, error))
        })?;
        Ok(coverage)
    }

    /// Match word forms in catalog-eligible text. A session-scoped read has
    /// neutral scores so other sessions cannot influence its ranking.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    #[cfg(test)]
    pub fn search_stemmed(
        &self,
        tokens: &[String],
        scope: &MessageReadScope,
    ) -> Result<MessageSearch> {
        if tokens.is_empty() {
            return Ok(MessageSearch::default());
        }
        let read = A::read_context(&self.context);
        let query = tokens
            .iter()
            .map(|token| format!("\"{}\"", token.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" OR ");
        let (matches, read_only_copy) =
            ReadContext::read_database(read.root, |conn, version, path| {
                if version < CATALOG_VERSION {
                    return Err(Error::MessageIndexUnavailable);
                }
                read_matches(
                    conn,
                    version,
                    path,
                    &query,
                    MatchScope::Stemmed(scoped_session(scope).cloned()),
                )
                .map(Some)
            })?;
        Ok(MessageSearch {
            matches: matches.ok_or(Error::MessageIndexUnavailable)?,
            read_only_copy,
        })
    }
}

fn scoped_session(scope: &MessageReadScope) -> Option<&SessionId> {
    match scope {
        MessageReadScope::Catalog => None,
        MessageReadScope::Session(session) => Some(session),
    }
}

pub(super) fn catalog_rows(version: u32) -> String {
    if version >= CATALOG_VERSION {
        return "SELECT m.*, EXISTS (
                    SELECT 1 FROM catalog_messages other
                    WHERE other.session = m.session AND other.source_order IS NULL
                ) AS uncertain
                FROM catalog_messages m"
            .to_owned();
    }
    let group = if version >= 11 {
        "AND m.group_only = 0"
    } else {
        ""
    };
    let hidden = match version {
        0..=2 => "",
        3 => {
            "AND NOT EXISTS (
            SELECT 1 FROM sessions s WHERE s.provider_session = m.session AND s.active = 0
        )"
        }
        _ => {
            "AND NOT EXISTS (
            SELECT 1 FROM sessions s WHERE s.provider_session = m.session
            AND (s.active = 0 OR s.forgotten IS NOT NULL)
        )"
        }
    };
    format!(
        "SELECT m.*, NULL AS source_order, 1 AS revision, 'stored' AS fidelity,
                    1 AS uncertain FROM messages m WHERE TRUE {group} {hidden}"
    )
}

fn list_page(
    conn: &Conn,
    version: u32,
    path: &Path,
    filter: &MessageListFilter,
    scope: &MessageReadScope,
    limit: NonZeroU32,
    cursor: Option<&MessagePageCursor>,
) -> Result<MessagePage> {
    if version == 0 {
        return if cursor.is_some() {
            Err(Error::MessageCursor)
        } else {
            Ok(MessagePage::default())
        };
    }
    let fail = |error| db_error("read", path, error);
    let generation_column = if version >= CATALOG_VERSION {
        "message_generation"
    } else {
        "0"
    };
    let (store_id, generation): (String, i64) = conn
        .query_row(
            &format!("SELECT store_id, {generation_column} FROM meta WHERE id = 1"),
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(fail)?;
    let offset = cursor.map_or(0, |cursor| cursor.offset);
    let page_size = i64::from(limit.get());
    if let Some(cursor) = cursor
        && (cursor.filter != *filter
            || cursor.scope != *scope
            || cursor.store_id != store_id
            || cursor.schema != version
            || cursor.generation != generation
            || offset < 0
            || offset > i64::MAX - page_size)
    {
        return Err(Error::MessageCursor);
    }
    let scope_session = scoped_session(scope);
    let filter_session = filter.session.as_ref();
    if let (Some(allowed), Some(requested)) = (scope_session, filter_session)
        && allowed != requested
    {
        return Ok(MessagePage::default());
    }
    let session = scope_session.or(filter_session);
    let session_clause = if session.is_some() {
        "AND v.session = ?3"
    } else {
        ""
    };
    let source = catalog_rows(version);
    let sort = MESSAGE_ORDER;
    let mut select = conn
        .prepare(&format!(
            "WITH visible AS ({source})
             SELECT session, message, role, at, text, source_order, revision, fidelity, uncertain
             FROM visible v WHERE (?1 IS NULL OR v.role = ?1) {session_clause}
             ORDER BY {sort}
             LIMIT ?2 OFFSET ?4"
        ))
        .map_err(fail)?;
    let mut rows = select
        .query((
            filter.speaker.map(Speaker::as_str),
            page_size + 1,
            session.map(SessionId::as_str),
            offset,
        ))
        .map_err(fail)?;
    let mut messages = Vec::new();
    while let Some(row) = rows.next().map_err(fail)? {
        if u32::try_from(messages.len()) == Ok(limit.get()) {
            return Ok(MessagePage {
                messages,
                next: Some(MessagePageCursor {
                    filter: filter.clone(),
                    scope: scope.clone(),
                    store_id,
                    schema: version,
                    generation,
                    offset: offset + page_size,
                }),
            });
        }
        messages.push(record(row, path)?);
    }
    Ok(MessagePage {
        messages,
        next: None,
    })
}

fn record(row: &SqlRow<'_>, path: &Path) -> Result<MessageRecord> {
    let fail = |error| db_error("read", path, error);
    let corrupt = |what: &str| Error::corrupt(path, format!("a message row has {what}"));
    let session: String = row.get(0).map_err(fail)?;
    let role: String = row.get(2).map_err(fail)?;
    let at: String = row.get(3).map_err(fail)?;
    let fidelity: String = row.get(7).map_err(fail)?;
    Ok(MessageRecord {
        session: session.parse().map_err(|_| corrupt("a bad session id"))?,
        message: row.get(1).map_err(fail)?,
        role: match role.as_str() {
            "user" => Speaker::User,
            "assistant" => Speaker::Assistant,
            _ => return Err(corrupt("an unknown role")),
        },
        at: OffsetDateTime::parse(&at, &Rfc3339).map_err(|_| corrupt("a bad time"))?,
        text: row.get(4).map_err(fail)?,
        source_order: row.get(5).map_err(fail)?,
        revision: row.get(6).map_err(fail)?,
        fidelity: match fidelity.as_str() {
            "stored" => MessageFidelity::Stored,
            "masked" => MessageFidelity::Masked,
            "unknown" => MessageFidelity::Unknown,
            _ => return Err(corrupt("unknown text fidelity")),
        },
        order: if row.get::<_, bool>(8).map_err(fail)? {
            OrderCertainty::Uncertain
        } else {
            OrderCertainty::Verified
        },
    })
}
