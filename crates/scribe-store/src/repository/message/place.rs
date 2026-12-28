//! How far a recorded Claude chat's transcript has been read by the hooks
//! that save its typed messages (docs/design/worker/2_design.md §1).

use std::collections::BTreeSet;

use crate::driver::sqlite::schema::PLACES_VERSION;
use crate::driver::sqlite::{OptionalExtension, db_error};
use crate::error::Result;
use crate::repository::{Access, Messages, ReadWrite};
use crate::session::SessionId;
use crate::{ClaudeCapturePosition, ClaudeSeen};

impl<A: Access> Messages<'_, A> {
    /// Run `resolve` with a lookup of what the read of `session` has seen of
    /// a hashed message id.
    ///
    /// # Errors
    ///
    /// `resolve`'s error, and the store's read errors.
    pub fn with_seen<T>(
        &self,
        session: &SessionId,
        resolve: impl FnOnce(&mut dyn FnMut(&str) -> Result<ClaudeSeen>) -> Result<T>,
    ) -> Result<T> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return resolve(&mut |_| Ok(ClaudeSeen::default()));
        }
        let mut resolve = Some(resolve);
        let mut out = None;
        context.read_with(|conn, version, path| {
            if version < PLACES_VERSION {
                return Ok(());
            }
            let fail = |error| db_error("read seen message ids from", path, error);
            let mut find = conn
                .prepare(
                    "SELECT permitted, message FROM message_seen
                     WHERE session = ?1 AND id_hash = ?2",
                )
                .map_err(fail)?;
            if let Some(run) = resolve.take() {
                out = Some(run(&mut |id| {
                    find.query_row((session.as_str(), id), |row| {
                        Ok(ClaudeSeen {
                            permitted: row.get(0)?,
                            message: row.get(1)?,
                        })
                    })
                    .optional()
                    .map(Option::unwrap_or_default)
                    .map_err(fail)
                })?);
            }
            Ok(())
        })?;
        if let Some(value) = out {
            Ok(value)
        } else if let Some(run) = resolve {
            run(&mut |_| Ok(ClaudeSeen::default()))
        } else {
            unreachable!("read_with returned without populating out after consuming resolve")
        }
    }

    /// Where the hooks' read of `session` stands, when `reader` left it: a
    /// place another version of the reader left is none, so the read starts
    /// again.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn place(&self, session: &SessionId, reader: u32) -> Result<Option<ClaudeCapturePosition>> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(None);
        }
        let (place, _) = context.read_with(|conn, version, path| {
            if version < PLACES_VERSION {
                return Ok(None);
            }
            conn.query_row(
                "SELECT file_id, offset, modified, boundary FROM message_places
                 WHERE session = ?1 AND reader = ?2",
                (session.as_str(), reader),
                |row| {
                    Ok(ClaudeCapturePosition {
                        file_id: row.get(0)?,
                        offset: row.get(1)?,
                        modified: row.get(2)?,
                        boundary: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(|error| db_error("read a chat's saved place from", path, error))
        })?;
        Ok(place)
    }

    /// The provider ids of `session`'s messages that a hook has no work for:
    /// the ones stored on the chat's own consent, and the forgotten ones.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn settled_ids(&self, session: &SessionId) -> Result<BTreeSet<String>> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(BTreeSet::new());
        }
        let (ids, _) = context.read_with(|conn, version, path| {
            if version < PLACES_VERSION {
                return Ok(BTreeSet::new());
            }
            let fail = |error| db_error("read stored message ids from", path, error);
            conn.prepare(
                "SELECT message FROM messages WHERE session = ?1 AND group_only = 0
                 UNION SELECT message FROM forgotten_messages WHERE session = ?1",
            )
            .map_err(fail)?
            .query_map([session.as_str()], |row| row.get(0))
            .map_err(fail)?
            .collect::<std::result::Result<_, _>>()
            .map_err(fail)
        })?;
        Ok(ids)
    }
}

impl Messages<'_, ReadWrite> {
    /// Save where `reader` stands in `session` and the ids it met, replacing
    /// what an earlier read left unless `resumed` continues it.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn keep_place(
        &self,
        session: &SessionId,
        reader: u32,
        resumed: bool,
        at: &ClaudeCapturePosition,
        seen: &[(String, ClaudeSeen)],
    ) -> Result<()> {
        self.context.step("write to", |conn, path| {
            let fail = |error| db_error("save a chat's place in", path, error);
            if !resumed {
                conn.execute(
                    "DELETE FROM message_seen WHERE session = ?1",
                    [session.as_str()],
                )
                .map_err(fail)?;
            }
            conn.execute(
                "INSERT INTO message_places (session, reader, file_id, offset, modified, boundary)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (session) DO UPDATE SET
                 reader = excluded.reader, file_id = excluded.file_id, offset = excluded.offset,
                 modified = excluded.modified, boundary = excluded.boundary",
                (
                    session.as_str(),
                    reader,
                    &at.file_id,
                    at.offset,
                    &at.modified,
                    &at.boundary,
                ),
            )
            .map_err(fail)?;
            let mut save = conn
                .prepare(
                    "INSERT INTO message_seen (session, id_hash, permitted, message)
                     VALUES (?1, ?2, ?3, ?4) ON CONFLICT (session, id_hash) DO UPDATE SET
                     permitted = excluded.permitted, message = excluded.message",
                )
                .map_err(fail)?;
            for (id, seen) in seen {
                save.execute((session.as_str(), id, seen.permitted, seen.message))
                    .map_err(fail)?;
            }
            Ok(())
        })
    }
}
