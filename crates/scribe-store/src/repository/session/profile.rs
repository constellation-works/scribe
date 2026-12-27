//! Who writes the profile: the user's choice, and what a worker's profile
//! runs came to (docs/design/worker/2_design.md §6). A store without the
//! table reads as one where the question was never answered and no run was
//! kept.

use time::OffsetDateTime;

use super::Sessions;
use crate::driver::sqlite::schema::PROFILE_VERSION;
use crate::driver::sqlite::{Conn, OptionalExtension, db_error};
use crate::repository::{Access, ReadWrite};
use crate::session::{ProfileTurn, ProfileWriter};
use crate::{Provider, Result};

impl<A: Access> Sessions<'_, A> {
    /// The choice of a profile writer and the worker's last profile runs.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn profile_turn(&self) -> Result<ProfileTurn> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(ProfileTurn::default());
        }
        let (turn, _) = context.read_with(|conn, version, path| {
            if version < PROFILE_VERSION {
                return Ok(ProfileTurn::default());
            }
            turn(conn, path)
        })?;
        Ok(turn)
    }
}

impl Sessions<'_, ReadWrite> {
    /// The choice and the runs, read inside the write under way: what a
    /// write that depends on them checks.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn profile_turn_now(&self) -> Result<ProfileTurn> {
        self.context.step("write to", turn)
    }

    /// Set the user's answer and return the turn, and whether the answer
    /// changed. The same answer again changes nothing; any other adds one
    /// to the counter.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn choose_profile_writer(
        &self,
        choice: ProfileWriter,
        now: OffsetDateTime,
    ) -> Result<(ProfileTurn, bool)> {
        self.context.step("write to", |conn, path| {
            let before = turn(conn, path)?;
            if before.choice == Some(choice) {
                return Ok((before, false));
            }
            let changes = before.changes.saturating_add(1);
            conn.execute(
                "INSERT INTO summary_profile (id, choice, changes, chosen) VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT (id) DO UPDATE
                 SET choice = excluded.choice, changes = excluded.changes,
                     chosen = excluded.chosen",
                (choice.as_str(), changes, stamp(now)),
            )
            .map_err(|error| db_error("write the profile's writer to", path, error))?;
            let after = ProfileTurn {
                choice: Some(choice),
                changes,
                ..before
            };
            Ok((after, true))
        })
    }

    /// Keep that a worker's profile run finished at `at`: the next is due a
    /// week later. The failure kept before it is cleared.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn keep_profile_run(&self, at: OffsetDateTime) -> Result<()> {
        self.context.step("write to", |conn, path| {
            conn.execute(
                "INSERT INTO summary_profile (id, changes, ran) VALUES (1, 0, ?1)
                 ON CONFLICT (id) DO UPDATE SET ran = excluded.ran, failed = NULL, code = NULL",
                [stamp(at)],
            )
            .map_err(|error| db_error("write a profile run to", path, error))?;
            Ok(())
        })
    }

    /// Keep that a worker's profile run failed at `at` with `code`: the
    /// next is tried a day later, and `scribe status` names this one.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn keep_profile_failure(&self, at: OffsetDateTime, code: &str) -> Result<()> {
        self.context.step("write to", |conn, path| {
            conn.execute(
                "INSERT INTO summary_profile (id, changes, failed, code) VALUES (1, 0, ?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET failed = excluded.failed, code = excluded.code",
                (stamp(at), code),
            )
            .map_err(|error| db_error("write a failed profile run to", path, error))?;
            Ok(())
        })
    }
}

/// The row as read: the choice, its counter, the last run, and the last
/// failure's time and code.
type Row = (
    Option<String>,
    u32,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn stamp(at: OffsetDateTime) -> String {
    at.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn parsed(path: &std::path::Path, text: &str) -> Result<OffsetDateTime> {
    OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
        .map_err(|error| crate::Error::corrupt(path, format!("summary_profile: {error}")))
}

fn writer(path: &std::path::Path, text: &str) -> Result<ProfileWriter> {
    if text == ProfileWriter::Nobody.as_str() {
        return Ok(ProfileWriter::Nobody);
    }
    Provider::ALL
        .into_iter()
        .find(|provider| provider.as_str() == text)
        .map(ProfileWriter::Provider)
        .ok_or_else(|| crate::Error::corrupt(path, format!("summary_profile: choice {text:?}")))
}

fn turn(conn: &Conn, path: &std::path::Path) -> Result<ProfileTurn> {
    let row: Option<Row> = conn
        .query_row(
            "SELECT choice, changes, ran, failed, code FROM summary_profile WHERE id = 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()
        .map_err(|error| db_error("read the profile's writer from", path, error))?;
    let Some((choice, changes, ran, failed, code)) = row else {
        return Ok(ProfileTurn::default());
    };
    Ok(ProfileTurn {
        choice: choice.map(|choice| writer(path, &choice)).transpose()?,
        changes,
        ran: ran.map(|ran| parsed(path, &ran)).transpose()?,
        failed: match (failed, code) {
            (Some(failed), Some(code)) => Some((parsed(path, &failed)?, code)),
            _ => None,
        },
    })
}
