//! The Seatbelt profile of one run, on macOS.

use cw_sandbox::seatbelt::{Profile, literal, probe_once, subpath};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Cell, Unavailable};

/// What any program on macOS reads to start, resolve a name and check a
/// certificate: the system's own programs, libraries and configuration.
/// None of it is the user's.
const SYSTEM: &[&str] = &[
    "/usr",
    "/bin",
    "/sbin",
    "/System",
    "/Library/Apple",
    "/private/etc",
    "/private/var/db/dyld",
    "/private/var/db/timezone",
];

/// The devices a program reads.
const DEVICES: &[&str] = &["/dev/null", "/dev/urandom", "/dev/random"];

/// The one device a program writes.
const SINK: &str = "/dev/null";

pub(super) fn probe() -> Result<(), Unavailable> {
    let found = probe_once();
    if found.available() {
        Ok(())
    } else {
        Err(Unavailable(format!(
            "Seatbelt cannot confine here: {found:?}"
        )))
    }
}

/// Every tree and file a run can read here, besides its own folder.
pub(super) fn readable(cell: &Cell<'_>) -> Vec<PathBuf> {
    SYSTEM
        .iter()
        .map(PathBuf::from)
        .chain([bundle(cell.program).unwrap_or(cell.program).to_path_buf()])
        .collect()
}

/// The profile of one run. It has `(deny default)` and allow clauses only,
/// so no clause can undo a deny, and every path in it is written by the
/// crate's own `literal` or `subpath`, which resolve and escape it.
pub(super) fn command(cell: &Cell<'_>, args: &[&str]) -> Result<Command, Unavailable> {
    let refuse = |error: cw_sandbox::Error| Unavailable(error.to_string());
    let mut system = String::new();
    for path in SYSTEM {
        system.push_str(&subpath(Path::new(path)).map_err(refuse)?);
        system.push(' ');
    }
    let mut devices = String::new();
    for path in DEVICES {
        devices.push_str(&literal(Path::new(path)).map_err(refuse)?);
        devices.push(' ');
    }
    let program = program_filter(cell.program).map_err(refuse)?;
    let work = subpath(cell.work).map_err(refuse)?;
    let mut profile = Profile::deny_default();
    // The program, and the system's own programs: each child is confined
    // by the same profile.
    profile.raw(&format!("(allow process-exec {program} {system})\n"));
    profile.raw(&format!("(allow file-read* {program} {system}{devices})\n"));
    profile.raw(&format!("(allow file-read* file-write* {work})\n"));
    let sink = literal(Path::new(SINK)).map_err(refuse)?;
    profile.raw(&format!("(allow file-write-data {sink})\n"));
    // All or nothing: Seatbelt cannot allow one host.
    profile.raw("(allow network*)\n");
    profile.confine(cell.program, args).map_err(refuse)
}

/// The filter for the program: its application bundle when it is inside
/// one, else the file alone.
fn program_filter(program: &Path) -> cw_sandbox::Result<String> {
    match bundle(program) {
        Some(bundle) => subpath(bundle),
        None => literal(program),
    }
}

/// The innermost application bundle `program` is inside, if any.
fn bundle(program: &Path) -> Option<&Path> {
    program
        .ancestors()
        .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
}
