//! Owner-only fixture directories for the command unit tests, whatever the
//! process umask (STD-05 R8).

use std::path::Path;

/// A temporary directory that is owner-only whatever the process umask, so
/// cw-fs accepts it as the ancestor of a private root. A plain `tempdir()`
/// takes the umask, and a umask of 002 leaves it group-writable.
pub(crate) fn private_tempdir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    owner_only(dir.path());
    dir
}

/// `create_dir_all` that leaves every directory it creates owner-only, whatever
/// the process umask: cw-fs refuses a group- or world-writable ancestor of a
/// private root.
pub(crate) fn private_dir_all(path: &Path) {
    let created: Vec<&Path> = path
        .ancestors()
        .take_while(|dir| !dir.as_os_str().is_empty() && !dir.exists())
        .collect();
    std::fs::create_dir_all(path).unwrap();
    for dir in created {
        owner_only(dir);
    }
}

fn owner_only(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
}
