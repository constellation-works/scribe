//! The worker's profile run (docs/design/worker/2_design.md §6): once a
//! week, after its windows, a worker rebuilds the profile with one
//! confined call, and one more for an answer that was refused.
//!
//! It is the plugin's `scribe-memory-refresh` job without Orbit. The steps
//! are the memory app's own `prepare` and `apply`, audited as `memory
//! refresh`. Whether the profile is this provider's to write is decided in
//! the write that reads the request, and again in the write that stores
//! the answer; the user's choice and the summary switch are read again
//! before every call, where a window's call reads the switch, and in the
//! write that keeps a run without an answer: one that found nothing new,
//! or failed.

use scribe_tools::memory_refresh::{ApplyRefreshRequest, PROFILE_SCHEMA, ProfileAnswer};
use serde_json::json;

use super::{Asked, PROVIDER, Worker, prompt, step_error};
use crate::app::memory::{self, ApplyRefreshOutcome, Caller, WriterTurn};
use crate::runtime::error::CommandError;
use crate::session::ProfileWriter;

/// A stop that ends the worker: its code and what to say.
type Stop = (&'static str, Option<String>);

/// How a profile run ended that stored no answer.
#[derive(Clone, Copy)]
enum Ended {
    /// There was nothing to send. The week counts from here all the same.
    NothingNew,
    /// It failed with this code: the next is tried a day later, and
    /// `scribe status` names this one.
    Failed(&'static str),
}

impl Worker<'_> {
    /// Write the profile when it is this provider's to write and a run is
    /// due. `Some` is a stop that ends the worker; what the run came to is
    /// in the report.
    pub(super) fn profile(&mut self) -> Result<Option<Stop>, CommandError> {
        let store = self.ctx.store();
        let turn = store.read().sessions().profile_turn()?;
        // What needs no more than the one row: another writer was chosen,
        // or a run finished or failed too lately.
        let mine = matches!(turn.choice, None | Some(ProfileWriter::Provider(PROVIDER)));
        if !mine || !memory::due(self.host.now(), &turn, None) {
            return Ok(None);
        }
        self.choice = Some(turn.changes);
        let began = WriterTurn {
            provider: PROVIDER,
            switch: self.switch.changes,
            choice: turn.changes,
        };
        let by = Caller::Worker(began);
        let prepared = match memory::exec(self.ctx, memory::Command::Prepare { by })? {
            memory::Outcome::Prepared(prepared) => prepared,
            memory::Outcome::NotNow(_) => return Ok(None),
            memory::Outcome::Show(_)
            | memory::Outcome::Acked(..)
            | memory::Outcome::Forgotten(_)
            | memory::Outcome::Restored(..)
            | memory::Outcome::RefreshedNothingNew
            | memory::Outcome::Applied(_) => return Err(step_error("memory prepare")),
        };
        let Some(basis) = prepared.basis.clone().filter(|_| !prepared.nothing_new) else {
            return self.keep(&began, Ended::NothingNew);
        };
        // A provider that refused the sign-in is not called for the
        // profile either.
        if let Some(stop) = self.paused()? {
            return Ok(Some(stop));
        }
        let mut request = json!({"inputs": prepared.inputs, "correction": null});
        for retry in [true, false] {
            // `ask` reads the switch and the choice again before the call.
            let answer =
                match self.ask::<ProfileAnswer>(prompt::PROFILE, &request, PROFILE_SCHEMA)? {
                    Asked::Answer(answer) => answer,
                    Asked::Failed(code, _) => return self.keep(&began, Ended::Failed(code)),
                    Asked::Stop(code, detail) => return Ok(Some((code, detail))),
                };
            let Ok(answer) = serde_json::from_value::<ProfileAnswer>(answer) else {
                return self.keep(&began, Ended::Failed("model_malformed"));
            };
            if let Some(stop) = self.overdue() {
                return Ok(Some(stop));
            }
            let apply = ApplyRefreshRequest {
                basis: basis.clone(),
                cursor_to: prepared.cursor_to.clone(),
                session_ids: prepared.session_ids.clone(),
                backlog: prepared.backlog,
                passed_stems: prepared.passed_stems.clone(),
                answer,
                allow_retry: retry,
            };
            let command = memory::Command::Apply {
                request: Box::new(apply),
                by,
            };
            let applied = match memory::exec(self.ctx, command) {
                Ok(memory::Outcome::Applied(applied)) => *applied,
                Ok(_) => return Err(step_error("memory apply")),
                // The turn was taken away while the answer was out:
                // nothing is stored, not even a failure.
                Err(error) if error.code() == "summaries_changed" => {
                    return Ok(Some(("summaries_changed", None)));
                }
                // The answer was refused for good, or the memory changed
                // under it: the profile's own failure.
                Err(error) if own_failure(error.code()) => {
                    return self.keep(&began, Ended::Failed(error.code()));
                }
                Err(error) => return Err(error),
            };
            match applied {
                ApplyRefreshOutcome::Written(written) => {
                    self.report.profile = Some(if written.revision.is_some() {
                        "written"
                    } else {
                        "unchanged"
                    });
                    return Ok(None);
                }
                ApplyRefreshOutcome::Retry { correction, .. } => {
                    request["correction"] = json!(correction);
                }
            }
        }
        // Not reached: the second `apply` allows no retry.
        self.keep(&began, Ended::Failed("model_malformed"))
    }

    /// Keep how a run that stored no answer `ended`, while what it
    /// `began` with still stands: the check and the write are one write
    /// of the store. Once the switch or the choice changed nothing is
    /// stored, not even a failure, and the worker ends as it does for an
    /// answer that came back too late.
    fn keep(&mut self, began: &WriterTurn, ended: Ended) -> Result<Option<Stop>, CommandError> {
        let at = self.host.now();
        let kept = self.ctx.store().write(|tx| -> crate::Result<bool> {
            let sessions = tx.sessions();
            let switch = sessions.summaries_now(began.provider)?;
            if !memory::stands(began, switch, &sessions.profile_turn_now()?) {
                return Ok(false);
            }
            match ended {
                Ended::NothingNew => sessions.keep_profile_run(at)?,
                Ended::Failed(code) => sessions.keep_profile_failure(at, code)?,
            }
            Ok(true)
        })?;
        if !kept {
            return Ok(Some(("summaries_changed", None)));
        }
        self.report.profile = Some(match ended {
            Ended::NothingNew => "nothing_new",
            Ended::Failed(_) => "failed",
        });
        Ok(None)
    }
}

/// Whether an `apply` error is the profile run's own: a refused answer, or
/// memory that changed while the answer was out.
fn own_failure(code: &str) -> bool {
    code.starts_with("profile_") || code == "memory_changed"
}
