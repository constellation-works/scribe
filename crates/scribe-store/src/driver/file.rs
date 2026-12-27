//! How the store uses `cw-fs`, the kit's file layer (durable writes, private
//! modes, capped reads, the advisory lock; STD-03 R4–R7, STD-05 R7–R9).
//!
//! The mechanisms are the kit's; the store calls them by their own names.
//! This module holds only what is scribe's own: the caps it states for a
//! read, and the one place its data directory differs from the kit's rule,
//! the root, which the operator may name through a symbolic link (the
//! decision "Store directories and files are owner-only"). The kit refuses a
//! link at the directory it is asked about, so the root is resolved first and
//! the kit checks the directory it points to. Nothing inside the root is ever
//! followed through a link.

use cw_fs::Cap;
use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::error::{Error, Result};

/// The configuration file's name under the data directory.
pub(crate) const CONFIG_FILE: &str = "config.toml";

/// The mode of a working directory: its owner's alone.
#[cfg(unix)]
const WORKDIR_MODE: u32 = 0o700;

/// Linux `O_DIRECTORY` on x86_64 (`00200000` in the kernel headers).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const DIRECTORY_OPEN: i32 = 0x10000;

/// Linux `O_DIRECTORY` on aarch64.
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const DIRECTORY_OPEN: i32 = 0x4000;

/// Apple `O_DIRECTORY` (`0x00100000` in the system headers).
#[cfg(target_os = "macos")]
const DIRECTORY_OPEN: i32 = 0x10_0000;

/// The entries directory's name under the data directory.
pub(crate) const ENTRIES_DIR: &str = "entries";

/// The session records directory's name under the data directory.
pub(crate) const SESSIONS_DIR: &str = "sessions";

/// The memory directory's name under the data directory.
pub(crate) const MEMORY_DIR: &str = "memory";

/// The control document's name under the data directory.
pub(crate) const CONTROL_FILE: &str = "control.json";

/// The proposals document's name under the data directory.
pub(crate) const PROPOSALS_FILE: &str = "proposals.json";

/// The store tags' stamp file.
pub(crate) const TAGS_FILE: &str = "tags.json";

/// Consumers' pickups of action entries, from format 8.
pub(crate) const PICKUPS_FILE: &str = "pickups.json";

/// Each `#scribe` annotation marker's outcome, from format 22
/// (2_design.md §14.5).
pub(crate) const MARKS_FILE: &str = "marks.json";

/// A record file's extension.
pub(crate) const RECORD_EXT: &str = ".md";

/// The most bytes the store reads from one record, document, stamp, memory
/// file or config. Far above anything the store writes;
/// it bounds a file that grew without limit (STD-02 R31).
const RECORD_CAP: Cap = Cap::bytes(64 * 1024 * 1024);

/// The most bytes the store reads from one file of a legacy archive: a
/// session transcript's record or a whole `audit.jsonl`, which grows with
/// every command.
const ARCHIVE_CAP: Cap = Cap::bytes(1024 * 1024 * 1024);

/// The most bytes a sign-in file may hold: far above a token's length.
const SIGN_IN_CAP: Cap = Cap::bytes(16 * 1024);

/// How the name of a file that `cw_fs::write_atomic` is still writing
/// begins.
const UNFINISHED_START: &str = ".cw-fs-tmp-";

/// How many random letters or digits follow [`UNFINISHED_START`].
const UNFINISHED_RANDOM: usize = 6;

/// A working directory, as it was when it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Workdir {
    /// Its physical path.
    pub(crate) path: PathBuf,
    /// The device it is on.
    pub(crate) device: u64,
    /// Its inode there.
    pub(crate) inode: u64,
}

/// What is at a path now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    /// A directory itself, not a link to one.
    pub(crate) directory: bool,
    /// The user id that owns it.
    pub(crate) owner: u32,
    pub(crate) device: u64,
    pub(crate) inode: u64,
}

impl Seen {
    /// Whether this is the directory `made`, still owned by `owner`.
    pub(crate) fn is(&self, made: &Workdir, owner: u32) -> bool {
        self.directory
            && self.owner == owner
            && self.device == made.device
            && self.inode == made.inode
    }
}

/// What became of a working directory an earlier worker left.
#[derive(Debug)]
pub(crate) enum Left {
    /// It was removed with everything in it.
    Removed,
    /// Nothing was at its path any more.
    Gone,
    /// What is at its path is not the directory that was made, so it was
    /// not touched.
    NotOurs,
    /// It is the directory, and it could not be removed.
    Kept,
}

/// Read a store file that `cw_fs::inspect_file` found, within [`RECORD_CAP`].
pub(crate) fn read(path: &Path) -> Result<Vec<u8>> {
    cw_fs::read(path, RECORD_CAP).map_err(Error::from)
}

/// Read a file of a legacy archive, within [`ARCHIVE_CAP`].
pub(crate) fn read_archived(path: &Path) -> Result<Vec<u8>> {
    cw_fs::read(path, ARCHIVE_CAP).map_err(Error::from)
}

/// `root` with a link at its own path resolved: the root may be one, and
/// what is checked is the directory it names. `None` when there is nothing
/// there yet.
pub(crate) fn resolve_root(root: &Path) -> Result<Option<PathBuf>> {
    #[expect(clippy::disallowed_methods, reason = "resolve the permitted root link")]
    let resolved = std::fs::canonicalize(root);
    match resolved {
        Ok(real) => Ok(Some(real)),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io("inspect", root, error)),
    }
}

/// Check the data directory; `Ok(false)` when it does not exist.
pub(crate) fn inspect_root(root: &Path) -> Result<bool> {
    match resolve_root(root)? {
        Some(real) => cw_fs::inspect_dir(&real).map_err(Error::from),
        None => Ok(false),
    }
}

/// Create the data directory owner-only if it does not exist.
pub(crate) fn prepare_dir(root: &Path) -> Result<()> {
    if !inspect_root(root)? {
        cw_fs::create_private_dir(root)?;
    }
    Ok(())
}

/// Create a directory inside the root owner-only if it does not exist.
pub(crate) fn prepare_subdir(dir: &Path) -> Result<()> {
    if !cw_fs::inspect_dir(dir)? {
        cw_fs::create_private_dir(dir)?;
    }
    Ok(())
}

/// Inspect the private file `name` in the private directory `dir` without
/// opening it, returning its metadata or `None` when either is missing. A
/// link, another user's entry or one open to a group or others is refused at
/// both, and a link at `dir` is never traversed.
pub(crate) fn inspect_private(dir: &Path, name: &str) -> Result<Option<std::fs::Metadata>> {
    if !cw_fs::inspect_dir(dir)? {
        return Ok(None);
    }
    let path = dir.join(name);
    if !cw_fs::inspect_file(&path)? {
        return Ok(None);
    }
    symlink_metadata(&path)
}

/// Read the private file `name` in the private directory `dir`, or `None`
/// when either is missing. A link, another user's entry or one open to a
/// group or others is refused at both, and nothing is read.
pub(crate) fn read_private(dir: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    if !cw_fs::inspect_dir(dir)? {
        return Ok(None);
    }
    let path = dir.join(name);
    if !cw_fs::inspect_file(&path)? {
        return Ok(None);
    }
    cw_fs::read(&path, SIGN_IN_CAP)
        .map(Some)
        .map_err(Error::from)
}

/// Replace the private file `name` in the private directory `dir` with
/// `bytes`, whole or not at all: mode 600, staged beside it and renamed.
/// What lies at the file's place must be nothing or this user's own private
/// regular file; a link, another kind of entry, another user's file or one
/// open to a group or others is refused and left as it is.
pub(crate) fn write_private(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = dir.join(name);
    cw_fs::inspect_file(&path)?;
    cw_fs::write_atomic(&path, bytes).map_err(Error::from)
}

/// Remove from the directory `dir` what a write that never finished left
/// there, and say whether there was something: every regular file whose
/// name has the kit's exact form, [`UNFINISHED_START`] and
/// [`UNFINISHED_RANDOM`] letters or digits. It may hold what was being
/// written, so none is passed over: one the kit's removal refuses, because
/// it is another user's or it or the directory is open to others, is an
/// error that names it. A link of that name, or anything else that is no
/// regular file, is left as it is and never followed. `Ok(false)` where
/// there is no directory.
///
/// # Errors
///
/// [`Error::Symlink`] when `dir` is a link, which is not followed; the
/// error of the listing, or of a removal, which names the file that is
/// left.
pub(crate) fn remove_unfinished(dir: &Path) -> Result<bool> {
    match symlink_metadata(dir)? {
        None => return Ok(false),
        Some(meta) if meta.file_type().is_symlink() => {
            return Err(Error::Symlink {
                path: dir.to_path_buf(),
            });
        }
        Some(meta) if !meta.is_dir() => return Ok(false),
        Some(_) => {}
    }
    let mut removed = false;
    for name in list_all(dir)? {
        let Some(text) = name.to_str() else { continue };
        let Some(random) = text.strip_prefix(UNFINISHED_START) else {
            continue;
        };
        if random.len() != UNFINISHED_RANDOM || !random.chars().all(|ch| ch.is_ascii_alphanumeric())
        {
            continue;
        }
        let path = dir.join(&name);
        if symlink_metadata(&path)?.is_some_and(|meta| meta.file_type().is_file()) {
            cw_fs::remove(&path)?;
            removed = true;
        }
    }
    Ok(removed)
}

/// Names that can be records: not hidden. A writer stages its temporary file
/// as a dot-file beside the target, and an editor leaves swap files the
/// same way; neither is a record.
pub(crate) fn visible(names: Vec<String>) -> impl Iterator<Item = String> {
    names.into_iter().filter(|name| !name.starts_with('.'))
}

/// The names in the data directory, sorted; none when it does not exist.
pub(crate) fn list_root(root: &Path) -> Result<Vec<String>> {
    match resolve_root(root)? {
        Some(real) => cw_fs::list(&real).map_err(Error::from),
        None => Ok(Vec::new()),
    }
}

/// Every entry name in `dir`, including Finder metadata hidden by
/// `cw_fs::list`.
pub(crate) fn list_all(dir: &Path) -> Result<Vec<OsString>> {
    #[expect(
        clippy::disallowed_methods,
        reason = "archive cleanup must see Finder metadata hidden by cw_fs::list"
    )]
    let entries = std::fs::read_dir(dir);
    let mut names = entries
        .map_err(|error| Error::io("list", dir, error))?
        .map(|entry| {
            entry
                .map(|entry| entry.file_name())
                .map_err(|error| Error::io("list", dir, error))
        })
        .collect::<Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

/// Remove the store file at `path`, which lies under the data directory
/// `root`, and flush its directory. `Ok(true)` when a file was unlinked and
/// `Ok(false)` when there was nothing to remove: a missing directory on the
/// way, or a file the unlink found already gone. Only a link at `root`
/// itself is resolved. Every directory between the root and the file is
/// checked before the file is inspected or removed: a link at any of them
/// is refused (`store_symlink`), never followed, however high in the tree
/// it sits, and a `..` is refused so the path cannot leave the root. A
/// `path` outside `root` is not resolved at all.
pub(crate) fn remove(root: &Path, path: &Path) -> Result<bool> {
    let Ok(rel) = path.strip_prefix(root) else {
        return unlink_checked(path);
    };
    let Some(real) = resolve_root(root)? else {
        return Ok(false);
    };
    let mut target = real;
    let mut names = rel.components().peekable();
    while let Some(component) = names.next() {
        let Component::Normal(name) = component else {
            let refusal = io::Error::new(
                io::ErrorKind::InvalidInput,
                "the path leaves the data directory",
            );
            return Err(Error::io("remove", path, refusal));
        };
        target.push(name);
        if names.peek().is_none() {
            break;
        }
        #[expect(clippy::disallowed_methods, reason = "refuse links inside the root")]
        let metadata = std::fs::symlink_metadata(&target);
        match metadata {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(Error::Symlink { path: target });
            }
            Ok(_) => {}
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(Error::io("inspect", &target, error)),
        }
    }
    unlink_checked(&target)
}

/// Unlink `path` once its parent and the file have been accepted, and say
/// whether the name was removed. The parent is judged first, so a link
/// there is refused before the file is inspected. A missing parent or file
/// is `Ok(false)`, including when the file disappears after it was accepted.
/// The parent's directory is flushed after a successful unlink, as
/// `cw_fs::remove` does.
fn unlink_checked(path: &Path) -> Result<bool> {
    if path.as_os_str().is_empty() {
        return cw_fs::remove(path).map_err(Error::from).map(|_| false);
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if path.file_name().is_some() && !cw_fs::inspect_dir(parent)? {
        return Ok(false);
    }
    if !cw_fs::inspect_file(path)? {
        return Ok(false);
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "unlink a store file the kit has judged, and report whether the name was removed"
    )]
    let unlinked = std::fs::remove_file(path);
    match unlinked {
        Ok(()) => {
            sync_parent(path)?;
            Ok(true)
        }
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(Error::io("remove", path, source)),
    }
}

/// Flush the directory that holds `path`. A filesystem that cannot flush a
/// directory answers with `EINVAL` or `ENOTSUP`; the file is already gone,
/// so that is not a failure. The open is read-only. `O_DIRECTORY` refuses
/// anything else at once, so it cannot wait on a FIFO, and std already sets
/// `O_CLOEXEC`. The flag is the kernel's own value: this file is also
/// compiled by the structure fixture, which does not depend on `rustix`.
#[cfg(unix)]
fn sync_parent(path: &Path) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;

    let dir = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    #[expect(
        clippy::disallowed_types,
        reason = "flush the parent directory after unlinking a store file, as cw-fs::remove does"
    )]
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // Shipped targets only. Anywhere else the flush stays read-only; std
    // still sets close-on-exec, and there is no `O_DIRECTORY` to name.
    #[cfg(any(
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        target_os = "macos",
    ))]
    options.custom_flags(DIRECTORY_OPEN);
    let opened = options.open(dir);
    let handle = opened.map_err(|error| Error::io("sync directory", dir, error))?;
    match handle.sync_all() {
        Ok(()) => Ok(()),
        // `ErrorKind` stands in for `Errno`: `InvalidInput` is `EINVAL` and
        // `Unsupported` is `ENOTSUP`. `Unsupported` also covers `ENOSYS`,
        // which the kit would still report; this file cannot name `Errno`.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
            ) =>
        {
            Ok(())
        }
        Err(error) => Err(Error::io("sync directory", dir, error)),
    }
}

/// This platform journals the removal; there is no directory flush.
#[cfg(not(unix))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the Unix twin can fail, and callers treat both alike"
)]
fn sync_parent(_path: &Path) -> Result<()> {
    Ok(())
}

/// Metadata of `path` without following a link, or `None` when missing.
pub(crate) fn symlink_metadata(path: &Path) -> Result<Option<std::fs::Metadata>> {
    #[expect(clippy::disallowed_methods, reason = "inspect without following links")]
    let metadata = std::fs::symlink_metadata(path);
    match metadata {
        Ok(meta) => Ok(Some(meta)),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io("inspect", path, error)),
    }
}

/// Remove an empty directory.
pub(crate) fn remove_empty_dir(path: &Path) -> Result<()> {
    #[expect(clippy::disallowed_methods, reason = "remove an empty store directory")]
    let result = std::fs::remove_dir(path);
    result.map_err(|error| Error::io("remove", path, error))
}

/// Create `path` and any missing parent directories.
pub(crate) fn create_dir_all(path: &Path) -> Result<()> {
    #[expect(clippy::disallowed_methods, reason = "create store directory parents")]
    let result = std::fs::create_dir_all(path);
    result.map_err(|error| Error::io("create", path, error))
}

/// Create the one directory `path`, owner-only. Anything already there is an
/// error, and so is a missing parent: neither is accepted or created.
pub(crate) fn create_new_dir(path: &Path) -> Result<()> {
    #[expect(clippy::disallowed_types, reason = "create one new store directory")]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    let result = builder.create(path);
    result.map_err(|error| Error::io("create directory", path, error))
}

/// Whether `dir` contains at least one entry.
pub(crate) fn dir_is_non_empty(dir: &Path) -> Result<bool> {
    #[expect(
        clippy::disallowed_methods,
        reason = "inspect store directory contents"
    )]
    let entries = std::fs::read_dir(dir);
    Ok(entries
        .map_err(|error| Error::io("list", dir, error))?
        .next()
        .is_some())
}

/// Pass a private, complete archive to the installer and remove it on return.
///
/// # Errors
///
/// Returns the staging error before invoking the installer if writing fails.
pub fn with_package_archive<T>(bytes: &[u8], install: impl FnOnce(&Path) -> T) -> io::Result<T> {
    use std::io::Write as _;
    let mut file = tempfile::Builder::new().suffix(".tgz").tempfile()?;
    file.write_all(bytes)?;
    let archive = file.into_temp_path();
    Ok(install(archive.as_ref()))
}

/// Run `work` with a new, empty directory outside the store that only its
/// owner can enter, whatever the umask is, and remove the directory and
/// everything in it on return.
///
/// # Errors
///
/// Returns the error of creating or resolving the directory, before `work`
/// is called.
pub fn with_private_workdir<T>(work: impl FnOnce(&Path) -> T) -> io::Result<T> {
    let (_dir, made) = private_workdir()?;
    Ok(work(&made.path))
}

/// A new, empty directory in the temporary folder, mode `0700` whatever the
/// umask is, and what it is known by. Dropping the first removes it.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "the working directory lies outside the store: set its mode, then name it by its \
        physical path and its inode"
)]
pub(crate) fn private_workdir() -> io::Result<(tempfile::TempDir, Workdir)> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let private = std::fs::Permissions::from_mode(WORKDIR_MODE);
    let dir = tempfile::Builder::new()
        .prefix("scribe-run-")
        .permissions(private.clone())
        .tempdir()?;
    // The umask can only have taken bits from the mode asked for: give the
    // owner all of them back.
    std::fs::set_permissions(dir.path(), private)?;
    let path = std::fs::canonicalize(dir.path())?;
    let found = std::fs::symlink_metadata(&path)?;
    let made = Workdir {
        path,
        device: found.dev(),
        inode: found.ino(),
    };
    Ok((dir, made))
}

/// A new, empty directory in the temporary folder and what it is known by.
#[cfg(not(unix))]
#[expect(
    clippy::disallowed_methods,
    reason = "a confinement names the directory by its physical path"
)]
pub(crate) fn private_workdir() -> io::Result<(tempfile::TempDir, Workdir)> {
    let dir = tempfile::Builder::new().prefix("scribe-run-").tempdir()?;
    let path = std::fs::canonicalize(dir.path())?;
    let made = Workdir {
        path,
        device: 0,
        inode: 0,
    };
    Ok((dir, made))
}

/// What is at a working directory's path now, without following a link.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "a working directory lies outside the store; the look follows no link"
)]
fn seen(path: &Path) -> io::Result<Seen> {
    use std::os::unix::fs::MetadataExt as _;
    let found = std::fs::symlink_metadata(path)?;
    Ok(Seen {
        directory: found.file_type().is_dir(),
        owner: found.uid(),
        device: found.dev(),
        inode: found.ino(),
    })
}

/// The user id that owns `dir`, which the caller has checked is the store's
/// own private directory: the user Scribe runs as.
#[cfg(unix)]
pub(crate) fn owner(dir: &Path) -> Result<u32> {
    seen(dir)
        .map(|seen| seen.owner)
        .map_err(|error| Error::io("inspect", dir, error))
}

/// Remove the working directory `left` and everything in it, when what is
/// at its path is still the directory that was made: a directory itself,
/// never a link to one, that `owner` owns, with the device and inode it was
/// made with. Anything else is left exactly as it is. Nothing inside it is
/// followed through a link: a link in it is removed, never its target.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "a working directory lies outside the store; std removes a tree without following \
        a link"
)]
pub(crate) fn remove_left_workdir(left: &Workdir, owner: u32) -> Left {
    let found = match seen(&left.path) {
        Ok(found) => found,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Left::Gone,
        Err(_) => return Left::Kept,
    };
    if !found.is(left, owner) {
        return Left::NotOurs;
    }
    match std::fs::remove_dir_all(&left.path) {
        Ok(()) => Left::Removed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Left::Gone,
        Err(_) => Left::Kept,
    }
}
