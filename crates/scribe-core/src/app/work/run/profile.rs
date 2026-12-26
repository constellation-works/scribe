//! The worker's profile run (docs/design/worker/2_design.md §6): once a
//! week, after its windows, a worker rebuilds the profile with one
//! confined call, and one more for an answer that was refused.
//!
//! It is the plugin's `scribe-memory-refresh` job without Orbit. The steps
//! are the memory app's own `prepare` and `apply`, audited as `memory
//! refresh`. Whether the profile is this provider's to write is decided in
//! the write that reads the request, and again in the write that stores
//! the answer; the user's choice and the summary switch are read again
//! before every call, where a window's call reads the switch.

use scribe_tools::memory_refresh::{ApplyRefreshRequest, PROFILE_SCHEMA, ProfileAnswer};
use serde_json::json;

use super::{Asked, PROVIDER, Worker, prompt, step_error};
use crate::app::memory::{self, ApplyRefreshOutcome, Caller, WriterTurn};
use crate::runtime::error::CommandError;
use crate::session::ProfileWriter;

/// A stop that ends the worker: its code and what to say.
type Stop = (&'static str, Option<String>);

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
        let by = Caller::Worker(WriterTurn {
            provider: PROVIDER,
            switch: self.switch.changes,
            choice: turn.changes,
        });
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
            // Nothing to send: the week counts from here all the same.
            let at = self.host.now();
            store.write(|tx| tx.sessions().keep_profile_run(at))?;
            self.report.profile = Some("nothing_new");
            return Ok(None);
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
                    Asked::Failed(code, _) => return self.profile_failed(code),
                    Asked::Stop(code, detail) => return Ok(Some((code, detail))),
                };
            let Ok(answer) = serde_json::from_value::<ProfileAnswer>(answer) else {
                return self.profile_failed("model_malformed");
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
                    return self.profile_failed(error.code());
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
        self.profile_failed("model_malformed")
    }

    /// Keep that the profile run failed with `code`: the next is tried a
    /// day later, and `scribe status` names this one.
    fn profile_failed(&mut self, code: &'static str) -> Result<Option<Stop>, CommandError> {
        let at = self.host.now();
        self.ctx
            .store()
            .write(|tx| tx.sessions().keep_profile_failure(at, code))?;
        self.report.profile = Some("failed");
        Ok(None)
    }
}

/// Whether an `apply` error is the profile run's own: a refused answer, or
/// memory that changed while the answer was out.
fn own_failure(code: &str) -> bool {
    code.starts_with("profile_") || code == "memory_changed"
}
