//! The summary switch of each provider, the worker's calls of each day, a
//! provider's refusal of Scribe's sign-in, what was recorded for its runs
//! and how its worker last ended
//! (docs/design/worker/2_design.md §2, §3, §4, §7, §9). A provider without
//! a switch row was never set, and a switch that was set never returns to
//! that.

use time::{Date, OffsetDateTime};

use super::Sessions;
use crate::driver::sqlite::schema::{REFUSALS_VERSION, SUMMARIES_VERSION, WORKER_VERSION};
use crate::driver::sqlite::{Conn, OptionalExtension, db_error};
use crate::repository::{Access, ReadWrite};
use crate::session::{SignInRefusal, Summaries, SummarySwitch, WorkerEnd, WorkerSetup};
use crate::{Provider, Result};

impl<A: Access> Sessions<'_, A> {
    /// Where `provider`'s summary switch stands.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn summaries(&self, provider: Provider) -> Result<SummarySwitch> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(SummarySwitch::default());
        }
        let (switch, _) = context.read_with(|conn, version, path| {
            if version < SUMMARIES_VERSION {
                return Ok(SummarySwitch::default());
            }
            switch(conn, path, provider)
        })?;
        Ok(switch)
    }

    /// Whether any provider's summary switch has been set, on or off.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn summaries_set(&self) -> Result<bool> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(false);
        }
        let (set, _) = context.read_with(|conn, version, path| {
            if version < SUMMARIES_VERSION {
                return Ok(false);
            }
            any_set(conn, path)
        })?;
        Ok(set)
    }

    /// How many calls the worker counted on `day`, a UTC date.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn summary_calls(&self, day: Date) -> Result<u32> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(0);
        }
        let (calls, _) = context.read_with(|conn, version, path| {
            if version < SUMMARIES_VERSION {
                return Ok(0);
            }
            calls(conn, path, day)
        })?;
        Ok(calls)
    }

    /// The refusal of `provider`'s sign-in on record, or `None`. Whether it
    /// still pauses the provider is the caller's to decide, from the file
    /// in place.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn sign_in_refusal(&self, provider: Provider) -> Result<Option<SignInRefusal>> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(None);
        }
        let (refusal, _) = context.read_with(|conn, version, path| {
            if version < REFUSALS_VERSION {
                return Ok(None);
            }
            refusal(conn, path, provider)
        })?;
        Ok(refusal)
    }

    /// When `provider`'s switch was last set to another position, or `None`
    /// while it was never set.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn summaries_since(&self, provider: Provider) -> Result<Option<OffsetDateTime>> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(None);
        }
        let (since, _) = context.read_with(|conn, version, path| {
            if version < SUMMARIES_VERSION {
                return Ok(None);
            }
            changed(conn, path, provider)
        })?;
        Ok(since)
    }

    /// The paths recorded for the worker's runs, sorted by name: what the
    /// timer's job is written from. None when nothing was recorded.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn worker_paths(&self) -> Result<Vec<(String, String)>> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(Vec::new());
        }
        let (paths, _) = context.read_with(|conn, version, path| {
            if version < WORKER_VERSION {
                return Ok(Vec::new());
            }
            paths(conn, path)
        })?;
        Ok(paths)
    }

    /// What was recorded for `provider`'s runs, or `None` when nothing was:
    /// its summaries were never turned on in a store at this version.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn worker_setup(&self, provider: Provider) -> Result<Option<WorkerSetup>> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(None);
        }
        let (setup, _) = context.read_with(|conn, version, path| {
            if version < WORKER_VERSION {
                return Ok(None);
            }
            setup(conn, path, provider)
        })?;
        Ok(setup)
    }

    /// How `provider`'s worker last ended, or `None` when no end is kept.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn worker_end(&self, provider: Provider) -> Result<Option<WorkerEnd>> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(None);
        }
        let (end, _) = context.read_with(|conn, version, path| {
            if version < WORKER_VERSION {
                return Ok(None);
            }
            end(conn, path, provider)
        })?;
        Ok(end)
    }

    /// When `provider`'s worker last finished the typed messages that no
    /// hook saved, or `None` when it never did in a store at this version.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn worker_look(&self, provider: Provider) -> Result<Option<OffsetDateTime>> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(None);
        }
        let (looked, _) = context.read_with(|conn, version, path| {
            if version < WORKER_VERSION {
                return Ok(None);
            }
            let looked: Option<String> = conn
                .query_row(
                    "SELECT looked FROM summary_looks WHERE provider = ?1",
                    [provider.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|error| db_error("read a worker's look from", path, error))?;
            looked
                .map(|looked| parsed(path, "summary_looks", &looked))
                .transpose()
        })?;
        Ok(looked)
    }
}

impl Sessions<'_, ReadWrite> {
    /// Record `setup` for `provider`'s runs: its launcher in place of the
    /// one recorded for it, and its paths in place of all recorded paths.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn record_worker_setup(&self, provider: Provider, setup: &WorkerSetup) -> Result<()> {
        self.context.step("write to", |conn, path| {
            let failed = |error| db_error("write a worker's setup to", path, error);
            conn.execute(
                "INSERT INTO summary_setups (provider, launcher, recorded) VALUES (?1, ?2, ?3)
                 ON CONFLICT (provider) DO UPDATE
                 SET launcher = excluded.launcher, recorded = excluded.recorded",
                (provider.as_str(), &setup.launcher, stamp(setup.recorded)),
            )
            .map_err(failed)?;
            conn.execute("DELETE FROM summary_setup_paths", [])
                .map_err(failed)?;
            for (name, value) in &setup.paths {
                conn.execute(
                    "INSERT INTO summary_setup_paths (name, path) VALUES (?1, ?2)",
                    (name, value),
                )
                .map_err(failed)?;
            }
            Ok(())
        })
    }

    /// What was recorded for `provider`'s runs, read inside the write under
    /// way.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn worker_setup_now(&self, provider: Provider) -> Result<Option<WorkerSetup>> {
        self.context
            .step("write to", |conn, path| setup(conn, path, provider))
    }

    /// Keep how `provider`'s worker ended at `at`, with the switch's counter
    /// at `changes`, and say whether anything was written. An end with the
    /// code and the counter already kept writes nothing, so a worker that
    /// finds nothing to do every five minutes writes once.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn keep_worker_end(
        &self,
        provider: Provider,
        code: Option<&str>,
        at: OffsetDateTime,
        changes: u32,
    ) -> Result<bool> {
        self.context.step("write to", |conn, path| {
            let kept = end(conn, path, provider)?;
            if kept.is_some_and(|kept| kept.code.as_deref() == code && kept.changes == changes) {
                return Ok(false);
            }
            conn.execute(
                "INSERT INTO summary_ends (provider, code, since, changes) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (provider) DO UPDATE
                 SET code = excluded.code, since = excluded.since, changes = excluded.changes",
                (provider.as_str(), code, stamp(at), changes),
            )
            .map_err(|error| db_error("write a worker's end to", path, error))?;
            Ok(true)
        })
    }

    /// Keep that `provider`'s worker finished the typed messages that no
    /// hook saved at `at`: the next worker within the hour leaves them.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn keep_worker_look(&self, provider: Provider, at: OffsetDateTime) -> Result<()> {
        self.context.step("write to", |conn, path| {
            conn.execute(
                "INSERT INTO summary_looks (provider, looked) VALUES (?1, ?2)
                 ON CONFLICT (provider) DO UPDATE SET looked = excluded.looked",
                (provider.as_str(), stamp(at)),
            )
            .map_err(|error| db_error("write a worker's look to", path, error))?;
            Ok(())
        })
    }

    /// Set `provider`'s switch on or off and return it. Setting it to where
    /// it stands changes nothing; any other set adds one to its counter.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn set_summaries(
        &self,
        provider: Provider,
        on: bool,
        now: OffsetDateTime,
    ) -> Result<SummarySwitch> {
        let position = if on { Summaries::On } else { Summaries::Off };
        self.context.step("write to", |conn, path| {
            let before = switch(conn, path, provider)?;
            if before.position == position {
                return Ok(before);
            }
            let after = SummarySwitch {
                position,
                changes: before.changes.saturating_add(1),
            };
            conn.execute(
                "INSERT INTO summary_switches (provider, state, changes, changed)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (provider) DO UPDATE
                 SET state = excluded.state, changes = excluded.changes,
                     changed = excluded.changed",
                (
                    provider.as_str(),
                    state(position),
                    after.changes,
                    stamp(now),
                ),
            )
            .map_err(|error| db_error("write a summary switch to", path, error))?;
            Ok(after)
        })
    }

    /// The switch of `provider`, read inside the write under way: what a
    /// write that depends on it checks.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn summaries_now(&self, provider: Provider) -> Result<SummarySwitch> {
        self.context
            .step("write to", |conn, path| switch(conn, path, provider))
    }

    /// Whether any provider's switch has been set, read inside the write
    /// under way.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn summaries_set_now(&self) -> Result<bool> {
        self.context.step("write to", any_set)
    }

    /// Count one call on `day`, before it is sent, and return the day's new
    /// count; `None`, counting nothing, when the day already holds `limit`.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn count_summary_call(&self, day: Date, limit: u32) -> Result<Option<u32>> {
        self.context.step("write to", |conn, path| {
            let before = calls(conn, path, day)?;
            if before >= limit {
                return Ok(None);
            }
            let after = before.saturating_add(1);
            conn.execute(
                "INSERT INTO summary_calls (day, calls) VALUES (?1, ?2)
                 ON CONFLICT (day) DO UPDATE SET calls = excluded.calls",
                (day.to_string(), after),
            )
            .map_err(|error| db_error("count a summary call in", path, error))?;
            Ok(Some(after))
        })
    }

    /// Record that `provider` refused the sign-in in `file` at `at`, in
    /// place of any earlier refusal.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn refuse_sign_in(&self, provider: Provider, at: OffsetDateTime, file: &str) -> Result<()> {
        self.context.step("write to", |conn, path| {
            conn.execute(
                "INSERT INTO summary_refusals (provider, refused, file) VALUES (?1, ?2, ?3)
                 ON CONFLICT (provider) DO UPDATE
                 SET refused = excluded.refused, file = excluded.file",
                (provider.as_str(), stamp(at), file),
            )
            .map_err(|error| db_error("write a refused sign-in to", path, error))?;
            Ok(())
        })
    }

    /// Remove `provider`'s refusal and return the sign-in file it refused,
    /// or `None` when there was no refusal. Whether that file is still in
    /// place is the caller's to decide: a row for a file since replaced is
    /// removed all the same.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn forget_sign_in_refusal(&self, provider: Provider) -> Result<Option<String>> {
        self.context.step("write to", |conn, path| {
            conn.query_row(
                "DELETE FROM summary_refusals WHERE provider = ?1 RETURNING file",
                [provider.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| db_error("remove a refused sign-in from", path, error))
        })
    }
}

fn state(position: Summaries) -> &'static str {
    match position {
        Summaries::On => "on",
        Summaries::Off | Summaries::NeverSet => "off",
    }
}

fn stamp(at: OffsetDateTime) -> String {
    at.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn switch(conn: &Conn, path: &std::path::Path, provider: Provider) -> Result<SummarySwitch> {
    conn.query_row(
        "SELECT state, changes FROM summary_switches WHERE provider = ?1",
        [provider.as_str()],
        |row| {
            let state: String = row.get(0)?;
            Ok(SummarySwitch {
                position: if state == "on" {
                    Summaries::On
                } else {
                    Summaries::Off
                },
                changes: row.get(1)?,
            })
        },
    )
    .optional()
    .map(Option::unwrap_or_default)
    .map_err(|error| db_error("read a summary switch from", path, error))
}

fn any_set(conn: &Conn, path: &std::path::Path) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM summary_switches)",
        [],
        |row| row.get(0),
    )
    .map_err(|error| db_error("read the summary switches from", path, error))
}

fn calls(conn: &Conn, path: &std::path::Path, day: Date) -> Result<u32> {
    conn.query_row(
        "SELECT calls FROM summary_calls WHERE day = ?1",
        [day.to_string()],
        |row| row.get(0),
    )
    .optional()
    .map(|found| found.unwrap_or(0))
    .map_err(|error| db_error("read a day's summary calls from", path, error))
}

fn refusal(
    conn: &Conn,
    path: &std::path::Path,
    provider: Provider,
) -> Result<Option<SignInRefusal>> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT refused, file FROM summary_refusals WHERE provider = ?1",
            [provider.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|error| db_error("read a refused sign-in from", path, error))?;
    row.map(|(refused, file)| {
        let at = OffsetDateTime::parse(&refused, &time::format_description::well_known::Rfc3339)
            .map_err(|error| crate::Error::corrupt(path, format!("summary_refusals: {error}")))?;
        Ok(SignInRefusal { at, file })
    })
    .transpose()
}

fn parsed(path: &std::path::Path, table: &str, text: &str) -> Result<OffsetDateTime> {
    OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
        .map_err(|error| crate::Error::corrupt(path, format!("{table}: {error}")))
}

fn changed(
    conn: &Conn,
    path: &std::path::Path,
    provider: Provider,
) -> Result<Option<OffsetDateTime>> {
    let at: Option<String> = conn
        .query_row(
            "SELECT changed FROM summary_switches WHERE provider = ?1",
            [provider.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| db_error("read a summary switch from", path, error))?;
    at.map(|at| parsed(path, "summary_switches", &at))
        .transpose()
}

fn setup(conn: &Conn, path: &std::path::Path, provider: Provider) -> Result<Option<WorkerSetup>> {
    let failed = |error| db_error("read a worker's setup from", path, error);
    let row: Option<(Option<String>, String)> = conn
        .query_row(
            "SELECT launcher, recorded FROM summary_setups WHERE provider = ?1",
            [provider.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(failed)?;
    let Some((launcher, recorded)) = row else {
        return Ok(None);
    };
    Ok(Some(WorkerSetup {
        launcher,
        paths: paths(conn, path)?,
        recorded: parsed(path, "summary_setups", &recorded)?,
    }))
}

fn paths(conn: &Conn, path: &std::path::Path) -> Result<Vec<(String, String)>> {
    let failed = |error| db_error("read a worker's setup from", path, error);
    let mut statement = conn
        .prepare("SELECT name, path FROM summary_setup_paths ORDER BY name")
        .map_err(failed)?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .and_then(Iterator::collect)
        .map_err(failed)
}

fn end(conn: &Conn, path: &std::path::Path, provider: Provider) -> Result<Option<WorkerEnd>> {
    let row: Option<(Option<String>, String, u32)> = conn
        .query_row(
            "SELECT code, since, changes FROM summary_ends WHERE provider = ?1",
            [provider.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|error| db_error("read a worker's end from", path, error))?;
    row.map(|(code, since, changes)| {
        Ok(WorkerEnd {
            code,
            since: parsed(path, "summary_ends", &since)?,
            changes,
        })
    })
    .transpose()
}
