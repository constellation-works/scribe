//! Session writes join the caller's transaction through its write context.

use std::num::NonZeroI64;
use time::OffsetDateTime;

use super::{Sessions, checkpoint, rows};
use crate::codec::encode_checkpoint;
use crate::driver::sqlite::{Conn, db_error, scope, write_error};
use crate::error::forgotten_refusal;
use crate::message::NewMessage;
use crate::repository::tombstone::is_forgotten;
use crate::repository::{MemoryCommit, MemoryFiles, MemoryRows, ReadWrite, messages};
use crate::session::SessionField;
use crate::{ControlState, MemoryStep, MemoryWritten, Redactor, Result, SessionId, SessionRecord};

impl Sessions<'_, ReadWrite> {
    /// Keep `record` as its session's rebuild checkpoint; `false` when the
    /// session has no row.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn keep_checkpoint(&self, record: &SessionRecord) -> Result<bool> {
        let text = encode_checkpoint(self.context.read.root, record)?;
        let id = &record.id;
        self.sessions_tx(|tx, path| {
            let fail = |e| write_error("write sessions to", path, tx.started(), e);
            if is_forgotten(tx, id).map_err(fail)? {
                return Err(forgotten_refusal(id, "nothing is written to it"));
            }
            Ok(
                checkpoint::put_checkpoint(tx, id, &text, OffsetDateTime::now_utc())
                    .map_err(fail)?
                    > 0,
            )
        })
    }

    /// Write a rebuilt `record` and drop its checkpoint, together.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put_from_checkpoint(&self, record: &SessionRecord) -> Result<()> {
        self.sessions_tx(|tx, path| {
            rows::put_record(tx, path, record)?;
            checkpoint::drop_checkpoint(tx, &record.id)
                .map_err(|e| write_error("write sessions to", path, tx.started(), e))
        })
    }

    /// Change the switches and write a record in one session transaction:
    /// `f` changes the state and returns the record to write, if any. The
    /// switches are written only when they changed.
    ///
    /// # Errors
    ///
    /// `f`'s error, and the store's write errors.
    pub fn change<T>(
        &self,
        f: impl FnOnce(&mut ControlState) -> Result<(T, Option<SessionRecord>)>,
    ) -> Result<T> {
        self.sessions_tx(|tx, path| {
            let mut state = rows::control(tx, path)?;
            let before = state.clone();
            let (out, record) = f(&mut state)?;
            if state != before {
                rows::put_control(tx, path, &before, &state)?;
            }
            if let Some(record) = record {
                rows::put_record(tx, path, &record)?;
            }
            Ok(out)
        })
    }

    /// Commit one pass window in one transaction: the record, its messages,
    /// the memory plan and journal, and the switches.
    ///
    /// # Errors
    ///
    /// The planner's error, and the store's write errors.
    pub fn commit_window<F>(
        &self,
        record: Option<&SessionRecord>,
        messages: &[NewMessage],
        memory: MemoryStep<F>,
        redactor: &Redactor,
        change: impl FnOnce(&mut ControlState),
    ) -> Result<MemoryWritten>
    where
        F: FnOnce(&MemoryRows<'_>, &MemoryFiles) -> Result<(MemoryCommit, MemoryWritten)>,
    {
        let conn = self.context.conn;
        let path = self.context.path;
        // Plan memory before starting the session step, then commit its
        // rows and journal together with the session and messages.
        let (memory_commit, memory_written) = self.context.memory.plan_window(conn, memory)?;
        let tx = scope::Tx::begin(conn, path, "write sessions to")?;
        let mut state = rows::control(&tx, path)?;
        let before = state.clone();
        if let Some(record) = record {
            rows::put_record(&tx, path, record)?;
            messages::upsert_in(&tx, path, tx.started(), messages, redactor)?;
            if !memory_commit.is_empty()
                && self.context.memory.stage_window(
                    &tx,
                    path,
                    tx.started(),
                    &memory_commit,
                    record.updated,
                )?
            {
                self.context.journals();
            }
        }
        change(&mut state);
        if state != before {
            rows::put_control(&tx, path, &before, &state)?;
        }
        tx.commit()?;
        Ok(memory_written)
    }

    /// Set the session's `field` to `value`; returns how many rows changed,
    /// 0 when the session has no record or was forgotten.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put_field(
        &self,
        id: &SessionId,
        field: crate::session::SessionField,
        value: &str,
    ) -> Result<usize> {
        self.context.step("write to", |conn, path| {
            set_field(conn, path, id, field, value)
        })
    }

    /// Write `record` whole in the transaction under way.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn put(&self, record: &SessionRecord) -> Result<()> {
        self.sessions_tx(|tx, path| rows::put_record(tx, path, record).map(|_| ()))
    }

    /// Change the on/off state in the write under way: `change` gets the
    /// current state, and it is written only when it changed.
    pub fn change_control<T>(&self, change: impl FnOnce(&mut ControlState) -> T) -> Result<T> {
        let mut state = self.control()?;
        let before = state.clone();
        let out = change(&mut state);
        if state != before {
            self.sessions_tx(|tx, path| rows::put_control(tx, path, &before, &state))?;
        }
        Ok(out)
    }

    /// Remember the end of this batch when the scan position is still current.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn advance_pass_scan(
        &self,
        previous: Option<NonZeroI64>,
        through: NonZeroI64,
    ) -> Result<()> {
        self.sessions_tx(|tx, path| {
            tx.execute(
                "UPDATE meta SET pass_scan_after = ?1 WHERE id = 1 AND pass_scan_after IS ?2",
                (through, previous),
            )
            .map_err(|e| write_error("write sessions to", path, tx.started(), e))?;
            Ok(())
        })
    }

    fn sessions_tx<T>(
        &self,
        f: impl FnOnce(&scope::Tx<'_>, &std::path::Path) -> Result<T>,
    ) -> Result<T> {
        self.context.step("write to", |conn, path| {
            let tx = scope::Tx::begin(conn, path, "write sessions to")?;
            let out = f(&tx, path)?;
            tx.commit()?;
            Ok(out)
        })
    }
}

fn set_field(
    conn: &Conn,
    path: &std::path::Path,
    id: &SessionId,
    field: SessionField,
    value: &str,
) -> Result<usize> {
    let sql = match field {
        SessionField::Project => {
            "UPDATE sessions SET project=?2 \
                     WHERE provider_session=?1 AND has_record=1 AND forgotten IS NULL"
        }
        SessionField::Title => {
            "UPDATE sessions SET title=?2 \
                     WHERE provider_session=?1 AND has_record=1 AND forgotten IS NULL"
        }
    };
    conn.execute(sql, (id.as_str(), value))
        .map_err(|e| db_error("update session in", path, e))
}
