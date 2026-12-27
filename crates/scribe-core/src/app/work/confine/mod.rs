//! What one provider run may touch (docs/design/worker/2_design.md §4): the
//! provider's program, the system's own libraries and configuration, one
//! empty working folder, and the network. Everything else is hidden: the
//! rest of the home folder, the store, the transcripts and the sign-in file.
//!
//! `cw-sandbox` writes the confinement, Seatbelt on macOS and Bubblewrap on
//! Linux. There is no weaker mode: where the machine cannot confine, there
//! is no command to run.

#[cfg(target_os = "linux")]
mod bwrap;
#[cfg(target_os = "macos")]
mod seatbelt;

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::composition::Context;
#[cfg(target_os = "linux")]
use bwrap as platform;
#[cfg(target_os = "macos")]
use seatbelt as platform;

/// What is found where the home folder is not known.
const NO_HOME: &str =
    "HOME is unset, empty or relative, so the home folder cannot be hidden from a run";

/// The step that makes the home folder known.
const SET_HOME: &str = "set HOME to the user's home folder";

/// The program and the folder of one confined run.
pub(super) struct Cell<'a> {
    /// The provider's program, with every link resolved.
    pub(super) program: &'a Path,
    /// The run's own folder, with every link resolved: empty, and the only
    /// place it may write.
    pub(super) work: &'a Path,
    /// What the run must not see: the home folder, the store and the
    /// transcripts.
    pub(super) hidden: &'a [PathBuf],
}

/// Why this machine cannot confine a run.
pub(super) struct Unavailable {
    /// What was found, in a sentence.
    pub(super) found: String,
    /// The step that fixes it, where the worker knows one. It knows none
    /// where the system refuses to confine or a hidden folder lies where a
    /// run can read.
    pub(super) fix: Option<String>,
}

impl Unavailable {
    /// What was `found`, with no step known.
    pub(super) fn new(found: impl Into<String>) -> Self {
        Self {
            found: found.into(),
            fix: None,
        }
    }

    /// What was found and the step, as one sentence: for a report that has
    /// no place of its own for a step.
    pub(super) fn whole(&self) -> String {
        match &self.fix {
            Some(fix) => format!("{}; {fix}", self.found),
            None => self.found.clone(),
        }
    }
}

/// What a run must not see. With `HOME` unset, empty or relative the home
/// folder is not known and is not guessed, so there is nothing to confine a
/// run with.
pub(super) fn hidden(ctx: &Context) -> Result<Vec<PathBuf>, Unavailable> {
    ctx.hidden_from_runs().ok_or_else(|| Unavailable {
        found: String::from(NO_HOME),
        fix: Some(String::from(SET_HOME)),
    })
}

/// Whether a run can be confined here: [`probe`], and the home folder is
/// known.
pub(super) fn ready(ctx: &Context) -> Result<(), Unavailable> {
    probe()?;
    hidden(ctx).map(|_| ())
}

/// Whether a run can be confined here. A trial, cached for the process.
pub(super) fn probe() -> Result<(), Unavailable> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        platform::probe()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Err(Unavailable::new(
            "Scribe can confine a run only on macOS and Linux",
        ))
    }
}

/// The command that runs `cell.program` with `args`, confined, with an
/// empty environment. The caller adds the variables, the working directory
/// and the streams.
///
/// Nothing is written unless the cell holds: a confinement names paths as
/// they are given, so the program and the folder must be physical paths,
/// and none of what is hidden may lie where the run can read.
pub(super) fn command(
    ctx: &Context,
    cell: &Cell<'_>,
    args: &[&str],
) -> Result<Command, Unavailable> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        for path in [cell.program, cell.work] {
            if ctx.physical(path).as_deref() != Some(path) {
                return Err(Unavailable::new(format!(
                    "{} is not a physical path, so a run cannot be confined to it",
                    path.display()
                )));
            }
        }
        if let Some(exposed) = exposed(cell, &platform::readable(cell)) {
            return Err(exposed);
        }
        platform::command(cell, args)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (ctx, cell, args);
        probe().map(|()| unreachable!("no confinement on this platform"))
    }
}

/// Why `cell` would show a run something hidden, if it would: a hidden
/// path under a tree the run can read, or the run's own folder inside a
/// hidden one, where it would not be the run's alone.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn exposed(cell: &Cell<'_>, readable: &[PathBuf]) -> Option<Unavailable> {
    for hidden in cell.hidden {
        let open = readable
            .iter()
            .map(PathBuf::as_path)
            .chain([cell.work])
            .find(|open| hidden.starts_with(open));
        if let Some(open) = open {
            return Some(Unavailable::new(format!(
                "{} is inside {}, which a run can read",
                hidden.display(),
                open.display()
            )));
        }
        if cell.work.starts_with(hidden) {
            return Some(Unavailable {
                found: format!(
                    "the folder for temporary files is inside {}, which a run must not see",
                    hidden.display()
                ),
                fix: Some(format!(
                    "set TMPDIR to a folder outside {}",
                    hidden.display()
                )),
            });
        }
    }
    None
}
