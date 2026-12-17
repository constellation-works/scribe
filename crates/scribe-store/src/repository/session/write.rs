//! Session writes join the caller's transaction through its write context.

use std::num::NonZeroI64;
use time::OffsetDateTime;

use super::{Sessions, checkpoint, row};
use crate::codec::encode_checkpoint;
use crate::driver::sqlite::{Conn, db_error, scope, write_error};
use crate::error::forgotten_refusal;
use crate::message::{MessageCoverage, NewMessage};
use crate::repository::tombstone::is_forgotten;
use crate::repository::{MemoryCommit, MemoryFiles, MemoryRows, ReadWrite, message};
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
            let fail = |error| write_error("write sessions to", path, tx.started(), error);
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
            row::put_record(tx, path, record)?;
            checkpoint::drop_checkpoint(tx, &record.id)
                .map_err(|error| write_error("write sessions to", path, tx.started(), error))
        })
    }

    /// Change the switches and write a record in one session transaction:
    /// `operation` changes the state and returns the record to write, if
    /// any. The switches are written only when they changed.
    ///
    /// # Errors
    ///
    /// `operation`'s error, and the store's write errors.
    pub fn change<T>(
        &self,
        operation: impl FnOnce(&mut ControlState) -> Result<(T, Option<SessionRecord>)>,
    ) -> Result<T> {
        self.sessions_tx(|tx, path| {
            let mut state = row::control(tx, path)?;
            let before = state.clone();
            let (out, record) = operation(&mut state)?;
            if state != before {
                row::put_control(tx, path, &before, &state)?;
            }
            if let Some(record) = record {
                row::put_record(tx, path, &record)?;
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
        coverage: Option<&MessageCoverage>,
        memory: MemoryStep<F>,
        redactor: &Redactor,
        change: impl FnOnce(&mut ControlState),
    ) -> Result<MemoryWritten>
    where
        F: FnOnce(&MemoryRows<'_>, &MemoryFiles) -> Result<(MemoryCommit, MemoryWritten)>,
    {
        let conn = self.context.conn;
        let path = self.context.path;
        let memory_handle = self.context.memory();
        // Plan memory before starting the session step, then commit its
        // rows and journal together with the session and messages.
        let (memory_commit, memory_written) = memory_handle.plan_window(memory)?;
        let tx = scope::Tx::begin(conn, path, "write sessions to")?;
        let mut state = row::control(&tx, path)?;
        let before = state.clone();
        if let Some(record) = record {
            row::put_record(&tx, path, record)?;
            message::upsert_in(&tx, path, tx.started(), messages, redactor)?;
            if let Some(coverage) = coverage {
                if coverage.session != record.id {
                    return Err(crate::Error::MessageCoverage);
                }
                message::put_coverage_in(&tx, path, coverage)?;
            }
            if !memory_commit.is_empty()
                && memory_handle.stage_window(&tx, tx.started(), &memory_commit, record.updated)?
            {
                self.context.journals();
            }
        }
        change(&mut state);
        if state != before {
            row::put_control(&tx, path, &before, &state)?;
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
        self.sessions_tx(|tx, path| row::put_record(tx, path, record).map(|_| ()))
    }

    /// Change the on/off state in the write under way: `change` gets the
    /// current state, and it is written only when it changed.
    pub fn change_control<T>(&self, change: impl FnOnce(&mut ControlState) -> T) -> Result<T> {
        let mut state = self.control()?;
        let before = state.clone();
        let out = change(&mut state);
        if state != before {
            self.sessions_tx(|tx, path| row::put_control(tx, path, &before, &state))?;
        }
        Ok(out)
    }

    /// Record `code` at `at` as `id`'s latest failed pass, replacing an
    /// earlier one. Only the code and the time: never a reason's text.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn record_pass_failure(
        &self,
        id: &SessionId,
        code: &str,
        at: OffsetDateTime,
    ) -> Result<()> {
        self.sessions_tx(|tx, path| {
            tx.execute(
                "INSERT INTO pass_failures (session, code, at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (session) DO UPDATE SET code = excluded.code, at = excluded.at",
                (id.as_str(), code, crate::driver::sqlite::stamp(at)),
            )
            .map_err(|error| write_error("write sessions to", path, tx.started(), error))?;
            Ok(())
        })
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
            .map_err(|error| write_error("write sessions to", path, tx.started(), error))?;
            Ok(())
        })
    }

    /// Advance the uncrewed scan only if its position is still current.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn advance_pass_waiting_scan(
        &self,
        previous: Option<NonZeroI64>,
        through: NonZeroI64,
    ) -> Result<()> {
        self.sessions_tx(|tx, path| {
            tx.execute(
                "UPDATE meta SET pass_waiting_scan_after = ?1 WHERE id = 1 AND pass_waiting_scan_after IS ?2",
                (through, previous),
            )
            .map_err(|error| write_error("write sessions to", path, tx.started(), error))?;
            Ok(())
        })
    }

    fn sessions_tx<T>(
        &self,
        operation: impl FnOnce(&scope::Tx<'_>, &std::path::Path) -> Result<T>,
    ) -> Result<T> {
        self.context.step("write to", |conn, path| {
            let tx = scope::Tx::begin(conn, path, "write sessions to")?;
            let out = operation(&tx, path)?;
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
        .map_err(|error| db_error("update session in", path, error))
}
