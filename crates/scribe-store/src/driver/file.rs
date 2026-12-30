//! How the store uses `cw-fs`, the kit's file layer (durable writes, private
//! modes, capped reads, the advisory lock; STD-03 R4–R7, STD-05 R7–R9).
//!
//! The kit supplies the mechanisms except for descriptor-relative sign-in
//! inspection, which needs the metadata from the check itself.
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

/// A single metadata snapshot, including the fields used for privacy checks.
#[cfg(unix)]
pub(crate) type PrivateMetadata = rustix::fs::Stat;

#[cfg(not(unix))]
pub(crate) type PrivateMetadata = std::fs::Metadata;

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

#[cfg(all(test, unix))]
thread_local! {
    /// Interleave a rename at a private entry check on this test thread only.
    pub(crate) static AFTER_CHECK: std::cell::Cell<fn(&Path)> =
        const { std::cell::Cell::new(|_| {}) };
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
        Err(source) if source.kind() == io::ErrorKind::NotFound => match symlink_metadata(root)? {
            Some(metadata) if metadata.file_type().is_symlink() => Err(Error::Symlink {
                path: root.to_owned(),
            }),
            _ => Ok(None),
        },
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

/// Pin the sign-in directory before checking it. The kit's path checks
/// cannot return the checked metadata, so apply its rules to the two
/// snapshots here. Never open the child, even for a mode-000 file.
#[cfg(unix)]
pub(crate) fn inspect_private(dir: &Path, name: &str) -> Result<Option<PrivateMetadata>> {
    use rustix::fs::{AtFlags, Mode, OFlags, fstat, open, statat};
    use rustix::io::Errno;

    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
    let folder = match open(dir, flags, Mode::empty()) {
        Ok(folder) => folder,
        Err(Errno::NOENT) => return Ok(None),
        Err(error) => {
            // Preserve the kit's specific refusal (including a directory
            // symlink). This diagnostic lookup can never admit a child.
            cw_fs::inspect_dir(dir)?;
            return Err(Error::io("inspect", dir, error.into()));
        }
    };
    let parent = fstat(&folder).map_err(|error| Error::io("inspect", dir, error.into()))?;
    check_private_mode(dir, parent.st_uid, parent.st_mode, "700")?;
    #[cfg(test)]
    AFTER_CHECK.get()(dir);
    let path = dir.join(name);
    let child = match statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(child) => child,
        Err(Errno::NOENT) => return Ok(None),
        Err(error) => return Err(Error::io("inspect", &path, error.into())),
    };
    check_regular(&path, &child)?;
    check_private_mode(&path, child.st_uid, child.st_mode, "600")?;
    #[cfg(test)]
    AFTER_CHECK.get()(&path);
    Ok(Some(child))
}

#[cfg(unix)]
fn check_regular(path: &Path, meta: &PrivateMetadata) -> Result<()> {
    use cw_fs::EntryKind;
    use rustix::fs::FileType;

    let found = match FileType::from_raw_mode(meta.st_mode) {
        FileType::RegularFile => return Ok(()),
        FileType::Symlink => {
            return Err(Error::Symlink {
                path: path.to_owned(),
            });
        }
        FileType::Directory => EntryKind::Directory,
        FileType::Fifo => EntryKind::Fifo,
        FileType::Socket => EntryKind::Socket,
        FileType::BlockDevice | FileType::CharacterDevice => EntryKind::Device,
        FileType::Unknown => EntryKind::Other,
    };
    Err(cw_fs::Error::NotRegular {
        path: path.to_owned(),
        found,
    }
    .into())
}

#[cfg(unix)]
fn check_private_mode(
    path: &Path,
    owner: u32,
    mode: impl Into<u32>,
    fix: &'static str,
) -> Result<()> {
    let uid = rustix::process::geteuid().as_raw();
    if owner != uid {
        return Err(Error::ForeignOwner {
            path: path.to_owned(),
            owner,
            uid,
        });
    }
    let mode = mode.into() & 0o7777;
    if mode & 0o077 != 0 {
        return Err(Error::Permissions {
            path: path.to_owned(),
            mode,
            fix,
        });
    }
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn inspect_private(dir: &Path, name: &str) -> Result<Option<PrivateMetadata>> {
    if !cw_fs::inspect_dir(dir)? {
        return Ok(None);
    }
    let path = dir.join(name);
    let Some(meta) = symlink_metadata(&path)? else {
        return Ok(None);
    };
    if meta.is_symlink() {
        return Err(Error::Symlink { path });
    }
    if !meta.is_file() {
        let found = if meta.is_dir() {
            cw_fs::EntryKind::Directory
        } else {
            cw_fs::EntryKind::Other
        };
        return Err(cw_fs::Error::NotRegular { path, found }.into());
    }
    Ok(Some(meta))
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
/// `root`, and flush its directory. Only a link at `root` itself is
/// resolved. Every directory between the root and the file is checked
/// before the kit acts: a link at any of them is refused (`store_symlink`),
/// never followed, however high in the tree it sits, and a `..` is refused
/// so the path cannot leave the root. A `path` outside `root` is not
/// resolved at all.
pub(crate) fn remove(root: &Path, path: &Path) -> Result<()> {
    let Ok(rel) = path.strip_prefix(root) else {
        return cw_fs::remove(path).map_err(Error::from);
    };
    let Some(real) = resolve_root(root)? else {
        return Ok(());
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
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(Error::io("inspect", &target, error)),
        }
    }
    cw_fs::remove(&target).map_err(Error::from)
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
