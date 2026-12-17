//! Dispatch app operations through the kit and settle them after the surface renders.

use std::marker::PhantomData;

use super::Context;
use crate::runtime::audit::{Admission, Audit, Audited, Mode};
use crate::runtime::error::CommandError;

struct Invocation<F> {
    audit: Option<Audit>,
    run: F,
}

/// The transaction committed. File cleanup can still fail and must reach
/// the caller without changing the kit's outcome for the committed items.
struct Completed<O> {
    outcome: O,
    cleanup: crate::Result<()>,
}

struct Scribe<'a, F, O>(PhantomData<(&'a Context, F, O)>);

impl<'a, F, O> cw_app::App for Scribe<'a, F, O>
where
    F: FnOnce(&Admission<'_>) -> Result<O, CommandError>,
    O: Audited,
{
    type State = &'a Context;

    type Command = Invocation<F>;

    type Outcome = Completed<O>;

    type Error = CommandError;

    fn audit(command: &Self::Command) -> Option<cw_app::AuditMeta> {
        let meta = command.audit.as_ref()?.meta;
        Some(match meta.mode {
            Mode::Single | Mode::Independent => cw_app::AuditMeta::new(meta.command),
            Mode::Items | Mode::Hook | Mode::SessionStep | Mode::Stepwise => {
                cw_app::AuditMeta::itemized(meta.command)
            }
        })
    }

    fn subject(_: &cw_app::Ctx<'_, Self::State>, command: &Self::Command) -> Option<String> {
        command.audit.as_ref()?.subject.target.clone()
    }

    fn run(
        ctx: &cw_app::Ctx<'_, Self::State>,
        command: Self::Command,
    ) -> Result<Self::Outcome, CommandError> {
        let Invocation { audit, run } = command;
        let admission = Admission {
            handle: *ctx.audit(),
            notes: Default::default(),
            attempted: std::cell::Cell::new(false),
        };
        let handle = &admission;
        let complete = |outcome| Completed {
            outcome,
            cleanup: Ok(()),
        };
        let Some(audit) = audit else {
            return run(handle).map(complete);
        };
        let state = ctx.state();
        match audit.meta.mode {
            // The kit still admits and settles the single command, while its
            // independently committed steps remain available for recovery.
            Mode::Independent => run(handle).map(complete),
            Mode::Single => {
                // The commit is the mutation: a cleanup failure after it is
                // returned beside the outcome, so the audit records success.
                let (outcome, cleanup) = state.store().transaction_and_cleanup(|| run(handle))?;
                Ok(Completed { outcome, cleanup })
            }
            Mode::Stepwise => {
                let result = run(handle);
                if let Err(error) = &result
                    && !handle.attempted.get()
                {
                    let note = handle.notes.borrow().clone();
                    handle.admit([cw_app::Item::refused(audit.subject.target, error.code())
                        .on_instruction(note.session, note.message)])?;
                }
                result.map(complete)
            }
            Mode::Items | Mode::Hook | Mode::SessionStep => {
                let ((outcome, batch), cleanup) = state.store().transaction_and_cleanup(|| {
                    let result = run(handle);
                    let outcome = match result {
                        Ok(outcome) => outcome,
                        Err(error) if audit.meta.mode != Mode::Hook => {
                            let note = handle.notes.borrow();
                            handle.admit([cw_app::Item::refused(
                                audit.subject.target.clone(),
                                error.code(),
                            )
                            .on_instruction(note.session.clone(), note.message.clone())])?;
                            return Err(error);
                        }
                        Err(error) => return Err(error),
                    };
                    let note = handle.notes.borrow();
                    let items = outcome.lines().into_iter().map(|line| {
                        let target = line.target.or_else(|| audit.subject.target.clone());
                        let item = match line.error_code {
                            None => cw_app::Item::wrote(target),
                            Some(code) => cw_app::Item::refused(target, code),
                        };
                        item.on_instruction(note.session.clone(), note.message.clone())
                    });
                    let batch = handle.admit(items)?;
                    Ok((outcome, batch))
                })?;
                if audit.meta.mode == Mode::SessionStep {
                    batch.committed();
                }
                Ok(Completed { outcome, cleanup })
            }
        }
    }

    fn target(completed: &Self::Outcome) -> Option<String> {
        completed.outcome.lines().into_iter().next()?.target
    }
}

thread_local! {
    static PENDING: std::cell::RefCell<Option<Vec<cw_app::Pending>>> =
        const { std::cell::RefCell::new(None) };
}

/// Restore the enclosing surface, including when rendering unwinds.
struct OutputScope(Option<Vec<cw_app::Pending>>);

impl Drop for OutputScope {
    fn drop(&mut self) {
        PENDING.set(self.0.take());
    }
}

/// Run the surface through output, then settle the commands it rendered.
pub fn after_output<R>(render: impl FnOnce() -> R) -> R {
    let scope = OutputScope(PENDING.replace(Some(Vec::new())));
    let result = render();
    let pending = PENDING.take().unwrap_or_default();
    drop(scope);
    for record in pending {
        settle(record);
    }
    result
}

fn settle(pending: cw_app::Pending) {
    if let Some(warning) = pending.settle() {
        tracing::warn!(
            command = warning.command(), error = %warning.error(), "could not settle the audit log"
        );
    }
}

pub(crate) fn declare_audit(
    ctx: &Context,
    meta: Option<crate::runtime::audit::AuditMeta>,
    subject: impl FnOnce() -> crate::runtime::audit::AuditSubject,
) -> Result<Option<Audit>, CommandError> {
    if meta.is_some() {
        let root = ctx.store().audit_root()?;
        scribe_store::Store::open(root).preflight_write()?;
    }
    Ok(Audit::declared(meta, subject))
}

pub(crate) fn execute<O: Audited>(
    ctx: &Context,
    audit: Option<Audit>,
    run: impl FnOnce(&Admission<'_>) -> Result<O, CommandError>,
) -> Result<O, CommandError> {
    let root = ctx.store().audit_root()?;
    if audit.is_some() {
        scribe_store::Store::open(&root).preflight_write()?;
    }
    let runtime = cw_app::Runtime::new(root, ctx);
    let actor = audit
        .as_ref()
        .and_then(|audit| audit.subject.author.clone());
    let origin = cw_app::Origin::new(ctx.surface(), actor);
    let finished = cw_app::exec::<Scribe<'_, _, O>>(&runtime, &origin, Invocation { audit, run });
    let (result, pending) = finished.into_parts();
    PENDING.with_borrow_mut(|queue| match queue {
        Some(queue) => queue.push(pending),
        None => settle(pending),
    });
    let completed = result?;
    completed.cleanup?;
    Ok(completed.outcome)
}
