//! The message repository: stored session messages and their search.

mod discovery;
mod read;

use std::path::Path;
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::{Access, Messages, ReadContext, ReadWrite};
use crate::Redactor;
use crate::driver::sqlite::scope::{self, Tx};
use crate::driver::sqlite::{
    Conn as Connection, DB_FILE, SqlResult, SqliteError, database, db_error, from_sqlite_error,
    open_writer, params, stamp, truncate_wal, truncate_wal_of, write_error,
};
use crate::entry::Speaker;
use crate::error::{Error, Result};
use crate::message::{MessageCoverage, MessageMatch, MessageSearch, NewMessage, StoredTurn};
use crate::repository::tombstone::is_forgotten;
use crate::session::SessionId;

impl<A: Access> Messages<'_, A> {
    /// Stored messages matching `tokens`.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn search(&self, tokens: &[String]) -> Result<MessageSearch> {
        let read = A::read_context(&self.context);
        if !read.root_exists()? {
            return Ok(MessageSearch::default());
        }
        search_messages(read.root, tokens, None)
    }

    /// The user's typed turns written at or after `since`, oldest first:
    /// the turns a session pass kept, never one held only on group consent
    /// or one of a forgotten session. Read-only: no lock, no write; a
    /// missing database holds none.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn user_turns_since(&self, since: OffsetDateTime) -> Result<Vec<StoredTurn>> {
        let read = A::read_context(&self.context);
        if !read.root_exists()? {
            return Ok(Vec::new());
        }
        let (mut turns, _) = ReadContext::read_database(read.root, read_user_turns)?;
        let forgotten = crate::repository::tombstone::read_forgotten(read.root)?;
        turns.retain(|turn: &StoredTurn| {
            turn.at >= since
                && forgotten
                    .as_ref()
                    .is_none_or(|gone| !gone.contains_key(&turn.session))
        });
        Ok(turns)
    }
}

impl Messages<'_, ReadWrite> {
    /// Save `messages`, masked by `redactor`; returns how many rows changed.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put(&self, messages: &[NewMessage], redactor: &Redactor) -> Result<usize> {
        if messages.is_empty() {
            return Ok(0);
        }
        upsert_messages(
            self.context.read.root,
            self.context.read.lock_wait,
            messages,
            redactor,
        )
    }

    pub(crate) fn forget_messages(&self, keys: &[(SessionId, String)]) -> Result<usize> {
        delete_messages(self.context.read.root, self.context.read.lock_wait, keys)
    }

    pub(crate) fn forget_cited_messages(
        &self,
        entry: &crate::Entry,
        proposals: &[crate::Proposal],
    ) -> Result<usize> {
        let keys: Vec<_> = entry
            .cite
            .iter()
            .chain(
                proposals
                    .iter()
                    .filter(|proposal| proposal.older == entry.id)
                    .filter_map(|proposal| {
                        proposal.candidate.as_ref().map(|candidate| &candidate.cite)
                    }),
            )
            .filter_map(|cite| {
                cite.message
                    .clone()
                    .map(|message| (cite.session.clone(), message))
            })
            .collect();
        self.forget_messages(&keys)
    }
}

/// What a message write does when the `(session, message)` row exists. It
/// also fixes the row's provenance: [`Replace`](Self::Replace) writes a
/// pass's turn, [`KeepExisting`](Self::KeepExisting) a group-only one.
#[derive(Clone, Copy)]
enum MessageConflict {
    /// A pass's turn takes the row: content is replaced and group-only
    /// provenance is cleared, so a turn kept on group consent becomes
    /// session-consented content once a pass records it.
    Replace,
    /// A group-only turn never touches an existing row.
    KeepExisting,
}

enum MatchScope {
    Legacy(Option<i64>),
    #[cfg(test)]
    Stemmed(Option<SessionId>),
}

/// Merge both FTS5 indexes after a forget removes messages.
pub(crate) fn optimize_fts(conn: &Connection) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO messages_fts (messages_fts) VALUES ('optimize')",
        [],
    )?;
    optimize_stemmed(conn)
}

fn optimize_stemmed(conn: &Connection) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO messages_fts_stemmed (messages_fts_stemmed) VALUES ('optimize')",
        [],
    )
    .map(drop)
}

/// Record the processed range alongside the messages, leaving the pass cursor alone.
pub(crate) fn put_coverage_in(
    conn: &Connection,
    path: &Path,
    coverage: &MessageCoverage,
) -> Result<()> {
    if coverage.end <= coverage.start
        || coverage.start < 0
        || coverage.source_revision.len() != 64
        || !coverage
            .source_revision
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(Error::MessageCoverage);
    }
    let fail = |error| db_error("write message coverage to", path, error);
    if is_forgotten(conn, &coverage.session).map_err(fail)? {
        return Err(crate::forgotten_refusal(
            &coverage.session,
            "nothing is written to it",
        ));
    }
    let changed = conn
        .execute(
            "INSERT INTO message_coverage
                 (session, start, end, source_revision, order_unavailable, text_unavailable)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6
             WHERE NOT EXISTS (
                 SELECT 1 FROM sessions WHERE provider_session = ?1 AND active = 0
             )
             ON CONFLICT (session) DO UPDATE SET
                 start = excluded.start, end = excluded.end,
                 source_revision = excluded.source_revision,
                 order_unavailable = excluded.order_unavailable,
                 text_unavailable = excluded.text_unavailable
             WHERE (start, end, source_revision, order_unavailable, text_unavailable)
                IS NOT (excluded.start, excluded.end, excluded.source_revision,
                    excluded.order_unavailable, excluded.text_unavailable)",
            (
                coverage.session.as_str(),
                coverage.start,
                coverage.end,
                &coverage.source_revision,
                coverage.order_unavailable,
                coverage.text_unavailable,
            ),
        )
        .map_err(fail)?;
    if changed > 0 {
        conn.execute(
            "UPDATE meta SET message_generation = message_generation + 1",
            [],
        )
        .map_err(fail)?;
    }
    Ok(())
}

/// Upsert `messages` on (session, message) in one immediate transaction,
/// each text redacted first. Returns how many rows were inserted or
/// changed: a window written again with the same text changes none.
pub(crate) fn upsert_messages(
    root: &Path,
    wait: Duration,
    messages: &[NewMessage],
    redactor: &Redactor,
) -> Result<usize> {
    let path = root.join(DB_FILE);
    let conn = open_writer(root, wait)?;
    let tx = Tx::begin(&conn, &path, "write messages to")?;
    let changed = upsert_in(&tx, &path, tx.started(), messages, redactor)?;
    tx.commit()?;
    Ok(changed)
}

/// Upsert messages inside a transaction the caller opened.
pub(crate) fn upsert_in(
    conn: &Connection,
    path: &Path,
    started: Instant,
    messages: &[NewMessage],
    redactor: &Redactor,
) -> Result<usize> {
    write_messages(
        conn,
        path,
        started,
        messages.iter(),
        redactor,
        MessageConflict::Replace,
    )
}

/// Write turns captured on group consent alone, inside a transaction the
/// caller opened. A turn already stored under the same `(session, message)`
/// is left as it is: it keeps its content and its provenance, so a pass's
/// turn is never marked group-only and a group-only turn is never rewritten
/// by a second group capture.
pub(crate) fn insert_group_only_in<'a>(
    conn: &Connection,
    path: &Path,
    started: Instant,
    messages: impl Iterator<Item = &'a NewMessage>,
    redactor: &Redactor,
) -> Result<usize> {
    write_messages(
        conn,
        path,
        started,
        messages,
        redactor,
        MessageConflict::KeepExisting,
    )
}

fn write_messages<'a>(
    conn: &Connection,
    path: &Path,
    started: Instant,
    messages: impl Iterator<Item = &'a NewMessage>,
    redactor: &Redactor,
    on_conflict: MessageConflict,
) -> Result<usize> {
    let group_only = matches!(on_conflict, MessageConflict::KeepExisting);
    let fail = |error| write_error("write messages to", path, started, error);
    let insert = "INSERT INTO messages (session, message, role, at, text, sha256, group_only,
                               source_order, fidelity)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
    let conflict = match on_conflict {
        MessageConflict::KeepExisting => "ON CONFLICT (session, message) DO NOTHING",
        MessageConflict::Replace => {
            "ON CONFLICT (session, message) DO UPDATE SET
                 group_only = 0,
                 revision = messages.revision + (messages.text <> excluded.text),
                 text = excluded.text, sha256 = excluded.sha256,
                 source_order = coalesce(excluded.source_order, messages.source_order),
                 fidelity = excluded.fidelity
             WHERE messages.text <> excluded.text
                OR (messages.source_order IS NULL AND excluded.source_order IS NOT NULL)
                OR messages.fidelity <> excluded.fidelity
                OR messages.group_only = 1"
        }
    };
    let mut insert = conn
        .prepare(&format!("{insert} {conflict}"))
        .map_err(fail)?;
    let mut check_message = conn
        .prepare(
            "SELECT EXISTS (SELECT 1 FROM forgotten_messages WHERE session = ?1 AND message = ?2),
                    EXISTS (
                        SELECT 1 FROM messages WHERE session = ?1 AND message = ?2
                          AND (role <> ?3 OR at <> ?4 OR source_order <> ?5)
                    ) OR EXISTS (
                        SELECT 1 FROM messages WHERE session = ?1 AND source_order = ?5
                          AND message <> ?2
                    ),
                    EXISTS (
                        SELECT 1 FROM catalog_messages
                        WHERE session = ?1 AND message = ?2 AND text <> ?6
                    )",
        )
        .map_err(fail)?;
    let mut changed = 0;
    let mut replaced = false;
    let mut checked = std::collections::BTreeSet::new();
    for message in messages {
        if checked.insert(&message.session) && is_forgotten(conn, &message.session).map_err(fail)? {
            return Err(crate::forgotten_refusal(
                &message.session,
                "nothing is written to it",
            ));
        }
        if message.source_order.is_some_and(|order| order < 0) {
            return Err(Error::MessageIdentity);
        }
        let text = redactor.message(&message.text);
        let sha256 = crate::digest::prompt_sha256(&text);
        let fidelity = if text == message.text {
            "stored"
        } else {
            "masked"
        };
        let at = stamp(message.at);
        let (forgotten, conflicting, previous_text): (bool, bool, bool) = check_message
            .query_row(
                (
                    message.session.as_str(),
                    &message.message,
                    message.role.as_str(),
                    &at,
                    message.source_order,
                    &text,
                ),
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(fail)?;
        if forgotten {
            continue;
        }
        if conflicting {
            return Err(Error::MessageIdentity);
        }
        changed += insert
            .execute((
                message.session.as_str(),
                &message.message,
                message.role.as_str(),
                at,
                &text,
                &sha256,
                group_only,
                message.source_order,
                fidelity,
            ))
            .map_err(fail)?;
        replaced |= !group_only && previous_text;
    }
    if replaced {
        optimize_stemmed(conn).map_err(fail)?;
        if let Some(root) = path.parent() {
            truncate_wal_of(root, Duration::ZERO)?;
        }
    }
    Ok(changed)
}

/// Delete the messages keyed by `keys` (session, message id) for a forget.
/// Commit makes the deletion visible to new readers: `secure_delete`
/// scrubs the committed page image, and an FTS5 `optimize` rewrites the
/// index without their terms. After commit a `TRUNCATE` checkpoint is
/// requested to empty the WAL that held the old pages; if a pinned reader
/// makes the checkpoint return `Locked`, the forget stays committed and
/// physical cleanup waits for a later checkpoint. A missing
/// database deletes nothing. Returns how many rows were deleted.
pub(crate) fn delete_messages(
    root: &Path,
    wait: Duration,
    keys: &[(SessionId, String)],
) -> Result<usize> {
    let path = root.join(DB_FILE);
    if keys.is_empty() {
        return Ok(0);
    }
    if scope::active(root).is_none() {
        let started = Instant::now();
        match database(root, wait).read() {
            Ok(_) => {}
            Err(SqliteError::Missing { .. }) => return Ok(0),
            Err(error) => return Err(from_sqlite_error(error, started)),
        }
    }
    let conn = open_writer(root, wait)?;
    let tx = Tx::begin(&conn, &path, "forget messages in")?;
    let started = tx.started();
    let mut deleted = 0;
    {
        let mut tombstone = tx
            .prepare(
                "INSERT INTO forgotten_messages (session, message)
                 SELECT ?1, ?2 WHERE NOT EXISTS (
                     SELECT 1 FROM sessions WHERE provider_session = ?1 AND forgotten IS NOT NULL
                 )
                 ON CONFLICT DO NOTHING",
            )
            .map_err(|error| db_error("forget messages in", &path, error))?;
        let mut clear_coverage = tx
            .prepare("DELETE FROM message_coverage WHERE session = ?1")
            .map_err(|error| db_error("forget messages in", &path, error))?;
        let mut delete = tx
            .prepare("DELETE FROM messages WHERE session = ?1 AND message = ?2")
            .map_err(|error| db_error("forget messages in", &path, error))?;
        for (session, message) in keys {
            let fail = |error| write_error("forget messages in", &path, started, error);
            tombstone
                .execute((session.as_str(), message))
                .map_err(fail)?;
            if clear_coverage.execute([session.as_str()]).map_err(fail)? > 0 {
                tx.execute(
                    "UPDATE meta SET message_generation = message_generation + 1",
                    [],
                )
                .map_err(fail)?;
            }
            deleted += delete
                .execute((session.as_str(), message))
                .map_err(|error| write_error("forget messages in", &path, started, error))?;
        }
    }
    if deleted > 0 {
        optimize_fts(&tx)
            .map_err(|error| write_error("forget messages in", &path, started, error))?;
    }
    tx.commit()?;
    if deleted > 0 {
        truncate_wal(&conn, &path)?;
    }
    Ok(deleted)
}

/// Every message whose text matches one of `tokens` as a word prefix, best
/// BM25 score first. Read-only: no lock, no write; a missing database
/// matches nothing.
pub(crate) fn search_messages(
    root: &Path,
    tokens: &[String],
    group: Option<i64>,
) -> Result<MessageSearch> {
    if tokens.is_empty() {
        return Ok(MessageSearch::default());
    }
    let query = fts_query(tokens);
    let (matches, read_only_copy) = ReadContext::read_database(root, |conn, version, path| {
        read_matches(conn, version, path, &query, MatchScope::Legacy(group))
    })?;
    Ok(MessageSearch {
        matches,
        read_only_copy,
    })
}

fn read_matches(
    conn: &Connection,
    version: u32,
    path: &Path,
    query: &str,
    scope: MatchScope,
) -> Result<Vec<MessageMatch>> {
    let (index, source, group_project, membership, argument, rank) = match scope {
        MatchScope::Legacy(group) => {
            if version == 0 || (version < 9 && group.is_some()) {
                return Ok(Vec::new());
            }
            let project = if version >= 11 {
                "(SELECT g.project FROM groups g JOIN group_members gm ON gm.group_id = g.id
                  WHERE gm.session = m.session AND m.group_only = 1)"
            } else {
                "NULL"
            };
            let membership = if group.is_some() {
                "AND EXISTS (SELECT 1 FROM group_members gm
                    WHERE gm.session = m.session AND gm.group_id = ?2)"
            } else {
                ""
            };
            (
                "messages_fts",
                "messages",
                project,
                membership,
                group.map(crate::driver::sqlite::SqlValue::Integer),
                "bm25(messages_fts)",
            )
        }
        #[cfg(test)]
        MatchScope::Stemmed(session) => {
            let (membership, rank) = if session.is_some() {
                // Ranking within this scope cannot depend on text in other sessions.
                ("AND m.session = ?2", "0.0")
            } else {
                ("", "bm25(messages_fts_stemmed)")
            };
            (
                "messages_fts_stemmed",
                "catalog_messages",
                "NULL",
                membership,
                session.map(|id| crate::driver::sqlite::SqlValue::Text(id.as_str().to_owned())),
                rank,
            )
        }
    };
    let mut select = conn
        .prepare(&format!(
            "SELECT m.session, m.message, m.role, m.at, m.text, {rank} AS score, {group_project}
             FROM {index} JOIN {source} m ON m.id = {index}.rowid
             WHERE {index} MATCH ?1 {membership}
             ORDER BY score, m.at, m.id"
        ))
        .map_err(|error| db_error("read", path, error))?;
    let parameters = params![query, argument];
    let rows = select
        .query_map(
            &parameters[..if argument.is_some() { 2 } else { 1 }],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, f64>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            },
        )
        .map_err(|error| db_error("read", path, error))?;
    let mut matches = Vec::new();
    for row in rows {
        let (session, message, role, at, text, bm25, project) =
            row.map_err(|error| db_error("read", path, error))?;
        let corrupt = |what: &str| Error::corrupt(path, format!("a message row has {what}"));
        matches.push(MessageMatch {
            session: session.parse().map_err(|_| corrupt("a bad session id"))?,
            message,
            role: match role.as_str() {
                "user" => Speaker::User,
                "assistant" => Speaker::Assistant,
                _ => return Err(corrupt("an unknown role")),
            },
            at: OffsetDateTime::parse(&at, &Rfc3339).map_err(|_| corrupt("a bad time"))?,
            text,
            score: -bm25,
            group_project: project
                .map(|project| project.parse())
                .transpose()
                .map_err(|_| corrupt("a bad group project"))?,
        });
    }
    Ok(matches)
}

fn read_user_turns(conn: &Connection, version: u32, path: &Path) -> Result<Vec<StoredTurn>> {
    if version == 0 {
        return Ok(Vec::new());
    }
    // `group_only` arrived with schema 11; before it every row was a pass's.
    let group_only = if version >= 11 {
        "AND group_only = 0"
    } else {
        ""
    };
    let mut select = conn
        .prepare(&format!(
            "SELECT session, message, at, text FROM messages
             WHERE role = 'user' {group_only}
             ORDER BY at, id"
        ))
        .map_err(|error| db_error("read", path, error))?;
    let rows = select
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|error| db_error("read", path, error))?;
    let mut turns = Vec::new();
    for row in rows {
        let (session, message, at, text) = row.map_err(|error| db_error("read", path, error))?;
        let corrupt = |what: &str| Error::corrupt(path, format!("a message row has {what}"));
        turns.push(StoredTurn {
            session: session.parse().map_err(|_| corrupt("a bad session id"))?,
            message,
            at: OffsetDateTime::parse(&at, &Rfc3339).map_err(|_| corrupt("a bad time"))?,
            text,
        });
    }
    Ok(turns)
}

/// An FTS5 query: each token as a quoted prefix, any of them.
fn fts_query(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|token| format!("\"{}\"*", token.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" OR ")
}
