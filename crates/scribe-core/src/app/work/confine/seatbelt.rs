//! The Seatbelt profile of one run, on macOS.

use cw_sandbox::seatbelt::{Profile, ReadBoundary, literal, probe_once, subpath};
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

/// The socket of the system's name resolver: the one Unix socket a run may
/// connect to, since a name is looked up through it.
const RESOLVER: &str = "/private/var/run/mDNSResponder";

pub(super) fn probe() -> Result<(), Unavailable> {
    let found = probe_once();
    if found.available() {
        Ok(())
    } else {
        Err(Unavailable::new(format!(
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

/// The profile of one run: `(deny default)`, the allows, and last the
/// crate's read boundary around what is hidden. Every path in it is written
/// by the crate, which resolves and escapes it.
///
/// The start allows a look at any path, its size, owner and times, so the
/// allows alone would leave what is hidden visible though not readable.
/// The boundary closes each hidden tree to every read, a look included,
/// and opens again only what the run may read where that lies inside one,
/// with a look at the directories on the way: a provider installed under
/// the home folder. It comes last and nothing follows it, so its denies
/// decide on every macOS.
pub(super) fn command(cell: &Cell<'_>, args: &[&str]) -> Result<Command, Unavailable> {
    let refuse = |error: cw_sandbox::Error| Unavailable::new(error.to_string());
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
    // Outbound to an address, any address: Seatbelt cannot allow one host.
    // Nothing else of the network: a run binds and accepts nothing, and
    // reaches no Unix socket by its path, such as an agent's in the home
    // folder, but the resolver's.
    profile.raw("(allow network-outbound (remote ip \"*:*\"))\n");
    let resolver = literal(Path::new(RESOLVER)).map_err(refuse)?;
    profile.raw(&format!("(allow network-outbound {resolver})\n"));
    // What the run may read and a hidden tree holds: the boundary opens
    // these again. Without them it only closes.
    let inside = |path: &&Path| cell.hidden.iter().any(|hidden| path.starts_with(hidden));
    let trees: Vec<PathBuf> = SYSTEM
        .iter()
        .map(Path::new)
        .chain(bundle(cell.program))
        .filter(inside)
        .map(Path::to_path_buf)
        .collect();
    let files: Vec<PathBuf> = Some(cell.program)
        .filter(|_| bundle(cell.program).is_none())
        .filter(inside)
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    profile
        .read_boundary(ReadBoundary {
            denied_subpaths: cell.hidden,
            readable_subpaths: &trees,
            readable_files: &files,
        })
        .map_err(refuse)?;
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
