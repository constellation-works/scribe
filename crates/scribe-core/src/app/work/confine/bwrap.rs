//! The Bubblewrap plan of one run, on Linux.

use cw_sandbox::bwrap::{Network, Plan, probe as probe_wrapper};
use std::path::PathBuf;
use std::process::Command;

use super::{Cell, Unavailable};

/// The system's own programs and libraries.
const DIRECTORIES: &[&str] = &["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64"];

/// What a program reads to resolve a name and check a certificate.
const FILES: &[&str] = &[
    "/etc/resolv.conf",
    "/etc/hosts",
    "/etc/nsswitch.conf",
    "/etc/passwd",
    "/etc/group",
    "/etc/localtime",
    "/etc/ld.so.cache",
];

/// The certificate stores, where they exist.
const READABLE: &[&str] = &["/etc/ssl", "/etc/ca-certificates", "/etc/pki"];

pub(super) fn probe() -> Result<(), Unavailable> {
    let found = probe_wrapper(None);
    if found.available() {
        Ok(())
    } else {
        Err(Unavailable::new(format!(
            "Bubblewrap cannot confine here: {found:?}"
        )))
    }
}

/// Every tree and file a run can read here, besides its own folder.
pub(super) fn readable(cell: &Cell<'_>) -> Vec<PathBuf> {
    [DIRECTORIES, FILES, READABLE]
        .into_iter()
        .flatten()
        .map(PathBuf::from)
        .chain([cell.program.to_path_buf()])
        .collect()
}

/// The plan of one run. The root is empty, so a path that is not bound does
/// not exist. The system's own paths are bound first, then the program,
/// read-only, then the working folder, the only writable bind and the last
/// one: `confine/mod.rs` has checked that both are physical paths and that
/// nothing a run must not see lies under any of them.
pub(super) fn command(cell: &Cell<'_>, args: &[&str]) -> Result<Command, Unavailable> {
    let refuse = |error: cw_sandbox::Error| Unavailable::new(error.to_string());
    let found = probe_wrapper(None);
    let Some(wrapper) = found.wrapper() else {
        return Err(Unavailable::new(format!(
            "Bubblewrap cannot confine here: {found:?}"
        )));
    };
    let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
    // An empty root: a path that is not bound does not exist.
    let mut plan = Plan::empty_root(wrapper.clone(), Network::Host);
    plan.runtime(&paths(DIRECTORIES), &paths(FILES), &paths(READABLE))
        .map_err(refuse)?;
    let text = |path: &std::path::Path| {
        path.to_str()
            .map(str::to_owned)
            .ok_or_else(|| Unavailable::new(format!("{} is not UTF-8", path.display())))
    };
    let program = text(cell.program)?;
    let work = text(cell.work)?;
    plan.raw([String::from("--ro-bind"), program.clone(), program]);
    plan.raw([String::from("--bind"), work.clone(), work]);
    // Seal the root itself, after the binds.
    plan.raw(["--remount-ro", "/"]);
    plan.chdir(cell.work).map_err(refuse)?;
    plan.confine(cell.program, args).map_err(refuse)
}
