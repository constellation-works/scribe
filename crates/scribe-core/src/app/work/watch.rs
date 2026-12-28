//! What ends a worker from outside its own steps
//! (docs/design/worker/2_design.md §2, §9): its 30-minute deadline, and a
//! summary switch that changes while a call waits for its answer.
//!
//! A watcher thread looks every two seconds. To stop, it says why and sends
//! this process, and only this process, the stop signal. `cw-supervise`
//! holds that signal while a provider runs: it stops the provider's process
//! group first and then lets the signal end the worker. With no provider
//! running the signal ends the worker at once. Nothing is written on the
//! way: the call was counted before it was sent, the window is untouched,
//! and the next worker runs it again.

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;
use time::OffsetDateTime;

use super::run::DEADLINE;
use crate::Provider;
use crate::session::Summaries;

/// How often the watcher looks.
const EVERY: Duration = Duration::from_secs(2);

/// No call is waiting.
const IDLE: i64 = -1;

/// What the worker tells its watcher: whether a call is waiting, and for
/// which state of the switch.
pub(super) struct Calling(AtomicI64);

impl Calling {
    pub(super) const fn new() -> Self {
        Self(AtomicI64::new(IDLE))
    }

    /// A call began while the switch's counter stood at `changes`.
    pub(super) fn began(&self, changes: u32) {
        self.0.store(i64::from(changes), Ordering::SeqCst);
    }

    /// The call ended.
    pub(super) fn ended(&self) {
        self.0.store(IDLE, Ordering::SeqCst);
    }

    fn changes(&self) -> Option<u32> {
        u32::try_from(self.0.load(Ordering::SeqCst)).ok()
    }
}

/// What the watcher watches.
pub(super) struct Watch<'a> {
    /// The store's root, read afresh at every look.
    pub(super) root: PathBuf,
    pub(super) provider: Provider,
    pub(super) began: OffsetDateTime,
    pub(super) calling: &'a Calling,
    /// Says on stderr why the worker stops.
    pub(super) warn: &'a (dyn Fn(&str) + Sync),
}

impl Watch<'_> {
    /// Watch until `ended` closes, which the worker does when it is done.
    pub(super) fn run(&self, ended: &Receiver<()>) {
        while ended.recv_timeout(EVERY) == Err(RecvTimeoutError::Timeout) {
            if let Some(why) = self.stop() {
                (self.warn)(&why);
                end_this_process();
                return;
            }
        }
    }

    /// Why the worker must stop now, or `None`.
    pub(super) fn stop(&self) -> Option<String> {
        if OffsetDateTime::now_utc() - self.began >= DEADLINE {
            return Some(format!(
                "scribe summary run: stopped at its {}-minute limit",
                DEADLINE.as_secs() / 60
            ));
        }
        let changes = self.calling.changes()?;
        // A switch that cannot be read just now stops nothing: `apply`
        // checks it again before anything is stored.
        let switch = scribe_store::Store::open(&self.root)
            .read()
            .sessions()
            .summaries(self.provider)
            .ok()?;
        (switch.position != Summaries::On || switch.changes != changes).then(|| {
            format!(
                "scribe summary run: summaries for {} changed during a call; the call was stopped",
                self.provider
            )
        })
    }
}

/// Send this process the stop signal. It goes to this process id alone,
/// never to a process group, so no parent and no shell receives it.
#[cfg(unix)]
fn end_this_process() {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    if let Ok(id) = i32::try_from(std::process::id()) {
        // Nothing can be done about a failure: the worker's own checks
        // before each call and each write still end it.
        let _ = kill(Pid::from_raw(id), Signal::SIGTERM);
    }
}

#[cfg(not(unix))]
fn end_this_process() {}
