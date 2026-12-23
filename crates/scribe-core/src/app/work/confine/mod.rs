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

use std::path::Path;
use std::process::Command;

#[cfg(target_os = "linux")]
use bwrap as platform;
#[cfg(target_os = "macos")]
use seatbelt as platform;

/// The program and the folder of one confined run.
pub(super) struct Cell<'a> {
    /// The provider's program, with every link resolved.
    pub(super) program: &'a Path,
    /// The run's own folder, with every link resolved: empty, and the only
    /// place it may write.
    pub(super) work: &'a Path,
}

/// Why this machine cannot confine a run, in a sentence.
pub(super) struct Unavailable(pub(super) String);

/// Whether a run can be confined here. A trial, cached for the process.
pub(super) fn probe() -> Result<(), Unavailable> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        platform::probe()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Err(Unavailable(String::from(
            "Scribe can confine a run only on macOS and Linux",
        )))
    }
}

/// The command that runs `cell.program` with `args`, confined, with an
/// empty environment. The caller adds the variables, the working directory
/// and the streams.
pub(super) fn command(cell: &Cell<'_>, args: &[&str]) -> Result<Command, Unavailable> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        platform::command(cell, args)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (cell, args);
        probe().map(|()| unreachable!("no confinement on this platform"))
    }
}
