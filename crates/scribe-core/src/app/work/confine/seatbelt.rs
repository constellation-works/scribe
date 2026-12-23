//! The Seatbelt profile of one run, on macOS.

use cw_sandbox::seatbelt::{Profile, literal, probe_once, subpath};
use std::path::Path;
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
    profile.raw("(allow file-write-data (literal \"/dev/null\"))\n");
    // All or nothing: Seatbelt cannot allow one host.
    profile.raw("(allow network*)\n");
    profile.confine(cell.program, args).map_err(refuse)
}

/// The filter for the program: its application bundle when it is inside
/// one, else the file alone.
fn program_filter(program: &Path) -> cw_sandbox::Result<String> {
    let bundle = program
        .ancestors()
        .find(|dir| dir.extension().is_some_and(|ext| ext == "app"));
    match bundle {
        Some(bundle) => subpath(bundle),
        None => literal(program),
    }
}
