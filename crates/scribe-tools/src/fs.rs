//! The crate's file-system access: the only module that names `std::fs`
//! (`clippy.toml`). Everything else reaches a file through these names, so how
//! scribe opens a host file it does not own (beneath a root, without following
//! a link, without blocking on a pipe) is decided here.

use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

pub use std::fs::Metadata;

/// A host file handle opened through [`open_beneath`].
#[derive(Debug)]
pub struct File(
    #[expect(
        clippy::disallowed_types,
        reason = "the host file handle this adapter wraps"
    )]
    std::fs::File,
);

impl File {
    /// Query metadata for the underlying open file handle.
    ///
    /// # Errors
    ///
    /// When the operating system cannot stat the handle.
    pub fn metadata(&self) -> io::Result<Metadata> {
        self.0.metadata()
    }
}

impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Seek for File {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}

/// One entry returned by [`read_dir`].
#[derive(Debug)]
pub struct DirEntry(
    #[expect(
        clippy::disallowed_types,
        reason = "the host directory entry this adapter wraps"
    )]
    std::fs::DirEntry,
);

impl DirEntry {
    /// The full path to the entry.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.0.path()
    }

    /// The entry's bare file name.
    #[must_use]
    pub fn file_name(&self) -> OsString {
        self.0.file_name()
    }

    /// The entry's file type without following symbolic links.
    ///
    /// # Errors
    ///
    /// When the file type cannot be read.
    pub fn file_type(&self) -> io::Result<std::fs::FileType> {
        self.0.file_type()
    }
}

/// Iterator over directory entries returned by [`read_dir`].
#[derive(Debug)]
pub struct ReadDir(
    #[expect(
        clippy::disallowed_types,
        reason = "the host directory iterator this adapter wraps"
    )]
    std::fs::ReadDir,
);

impl Iterator for ReadDir {
    type Item = io::Result<DirEntry>;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|entry| entry.map(DirEntry))
    }
}

/// What [`inspect_owned`] found at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owned {
    /// Nothing is there.
    Missing,
    /// It has the asked-for type, belongs to this user and no other user
    /// can write it.
    Fits,
    /// It is a link, or not the asked-for type.
    WrongType,
    /// It belongs to another user or another user can write it.
    Foreign,
}

/// Resolve `path` to its canonical, absolute form.
///
/// # Errors
///
/// When `path` does not exist or cannot be resolved.
#[expect(clippy::disallowed_methods, reason = "resolve host paths for callers")]
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

/// Query metadata for `path`, following symbolic links.
///
/// # Errors
///
/// When `path` does not exist or cannot be inspected.
#[expect(clippy::disallowed_methods, reason = "stat host paths for callers")]
pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    std::fs::metadata(path)
}

/// Query metadata for `path` without following symbolic links.
///
/// # Errors
///
/// When `path` does not exist or cannot be inspected.
#[expect(
    clippy::disallowed_methods,
    reason = "stat host paths without following links"
)]
pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    std::fs::symlink_metadata(path)
}

/// Read the entries of directory `path`.
///
/// # Errors
///
/// When `path` is not a readable directory.
#[expect(
    clippy::disallowed_methods,
    reason = "list host directories for callers"
)]
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
    std::fs::read_dir(path).map(ReadDir)
}

/// Whether `e` is the refusal to open a link where a file or directory was
/// expected (`O_NOFOLLOW` on a link, or a directory component that is one).
pub fn is_link_refusal(error: &io::Error) -> bool {
    #[cfg(unix)]
    {
        use rustix::io::Errno;
        matches!(
            Errno::from_io_error(error),
            Some(Errno::LOOP | Errno::NOTDIR)
        )
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

/// Open the file at `root` joined with `parts`, every component opened
/// beneath the one before without following a link; the last without
/// blocking on a pipe.
///
/// # Errors
///
/// When a component is missing, is a link, or cannot be opened.
#[cfg(unix)]
pub fn open_beneath(root: &Path, parts: &[Component<'_>]) -> io::Result<File> {
    open_beneath_no_follow(&canonicalize(root)?, parts)
}

/// Like [`open_beneath`], but the root itself must also be a directory rather
/// than a symbolic link.
///
/// # Errors
///
/// When a component is missing, is a link, or cannot be opened.
#[cfg(unix)]
pub(crate) fn open_beneath_no_follow(root: &Path, parts: &[Component<'_>]) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open, openat};
    let mut dir = open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    for (count, part) in parts.iter().enumerate() {
        let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        if count + 1 != parts.len() {
            flags |= OFlags::DIRECTORY;
        } else {
            // A pipe swapped in for the file must not block the open; the
            // type check on the handle refuses it.
            flags |= OFlags::NONBLOCK;
        }
        dir = openat(&dir, part.as_os_str(), flags, Mode::empty())?;
    }
    #[expect(
        clippy::disallowed_types,
        reason = "wrap the descriptor opened beneath the root"
    )]
    let file = std::fs::File::from(dir);
    Ok(File(file))
}

/// [`open_beneath`] off Unix: a plain open of the joined path.
///
/// # Errors
///
/// When the file cannot be opened.
#[cfg(not(unix))]
pub fn open_beneath(root: &Path, parts: &[Component<'_>]) -> io::Result<File> {
    let mut path = root.to_path_buf();
    path.extend(parts.iter().map(|part| part.as_os_str()));
    #[expect(
        clippy::disallowed_types,
        reason = "plain open of a host file where descriptor-relative opens are unavailable"
    )]
    let opened = std::fs::File::open(path);
    opened.map(File)
}

/// Stream child names from a directory handle opened beneath `root`, without
/// following links in the root itself or any component of `subdir`.
///
/// # Errors
///
/// When the relative subdirectory is invalid, cannot be opened or listed, or
/// this host lacks descriptor-relative opens.
#[cfg(unix)]
pub fn read_dir_beneath(
    root: &Path,
    subdir: &Path,
) -> io::Result<impl Iterator<Item = io::Result<OsString>>> {
    use std::os::unix::ffi::OsStrExt;
    let parts: Vec<_> = subdir.components().collect();
    if parts
        .iter()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid subdirectory",
        ));
    }
    let file = open_beneath_no_follow(root, &parts)?;
    let names = rustix::fs::Dir::read_from(&file.0)?;
    Ok(names.map(|entry| {
        let entry = entry?;
        Ok(std::ffi::OsStr::from_bytes(entry.file_name().to_bytes()).to_owned())
    }))
}

/// Descriptor-relative directory reads are unsupported off Unix.
///
/// # Errors
///
/// Always.
#[cfg(not(unix))]
pub fn read_dir_beneath(
    _root: &Path,
    _subdir: &Path,
) -> io::Result<std::iter::Empty<io::Result<OsString>>> {
    Err(unsupported_transcripts())
}

#[cfg(not(unix))]
pub(crate) fn open_beneath_no_follow(_root: &Path, _parts: &[Component<'_>]) -> io::Result<File> {
    Err(unsupported_transcripts())
}

#[cfg(not(unix))]
fn unsupported_transcripts() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "safe Antigravity transcript access requires Unix",
    )
}

/// Open `path` read-only. `NOFOLLOW` refuses a link at the last name, and
/// `NONBLOCK` keeps a FIFO from stalling the open; the caller checks the file
/// type on the open handle, so a pipe swapped in is refused, not read.
///
/// # Errors
///
/// When `path` is missing, is a link, or cannot be opened.
#[cfg(unix)]
fn open_no_follow(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    #[expect(
        clippy::disallowed_types,
        reason = "wrap the descriptor opened without following a link"
    )]
    let file = std::fs::File::from(fd);
    Ok(File(file))
}

/// [`open_no_follow`] off Unix: a link at `path` is refused before the open.
///
/// # Errors
///
/// When `path` is missing, is a link, or cannot be opened.
#[cfg(not(unix))]
fn open_no_follow(path: &Path) -> io::Result<File> {
    if symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the Git metadata file is a link",
        ));
    }
    #[expect(
        clippy::disallowed_types,
        reason = "plain open of a host file where descriptor-relative opens are unavailable"
    )]
    let opened = std::fs::File::open(path);
    opened.map(File)
}

/// Inspect `path` without following a link: whether it is a directory
/// (`directory`) or a regular file of this user that no other user can
/// write. On non-unix hosts ownership is not checked.
///
/// This is the rule for a project's own files (`scribe init`), which others
/// may read; it is not the store's owner-only rule, which `cw-fs` applies.
///
/// # Errors
///
/// When the path cannot be inspected for a reason other than its absence.
pub fn inspect_owned(path: &Path, directory: bool) -> io::Result<Owned> {
    // `symlink_metadata("link/")` follows the final link on Unix. Rebuild the
    // path from its components so trailing separators and `.` cannot change
    // this no-follow check into a followed stat.
    let mut normalized = PathBuf::new();
    for component in path.components() {
        normalized.push(component.as_os_str());
    }
    let meta = match symlink_metadata(&normalized) {
        Ok(metadata) => metadata,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Owned::Missing),
        Err(error) => return Err(error),
    };
    if meta.file_type().is_symlink()
        || (directory && !meta.is_dir())
        || (!directory && !meta.is_file())
    {
        return Ok(Owned::WrongType);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o022 != 0 {
            return Ok(Owned::Foreign);
        }
    }
    Ok(Owned::Fits)
}

/// Read the regular file at `path` beneath `root` without following a link
/// in any component, refusing one that is foreign-owned, writable by others
/// or larger than `limit` bytes. `None` when a component is missing.
///
/// A project's own file read beneath its root: `cw-fs` leaves
/// descriptor-relative reads out of the kit, and its capped read demands the
/// store's owner-only mode, which a project file does not have.
///
/// # Errors
///
/// When `path` is not beneath `root`, a component is a link, the file fails
/// the checks above, or it cannot be read.
#[cfg(unix)]
pub fn read_bounded_beneath(root: &Path, path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    use std::os::unix::fs::MetadataExt;
    let relative = path.strip_prefix(root).map_err(io::Error::other)?;
    let parts: Vec<_> = relative.components().collect();
    if parts
        .iter()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(io::Error::other("non-normal path"));
    }
    let file = match open_beneath(root, &parts) {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o022 != 0
    {
        return Err(io::Error::other(
            "opened file is foreign-owned, writable by others or not regular",
        ));
    }
    read_bounded(file, limit).map(Some)
}

/// [`read_bounded_beneath`] off Unix: project initialization needs it.
///
/// # Errors
///
/// Always.
#[cfg(not(unix))]
pub fn read_bounded_beneath(
    _root: &Path,
    _path: &Path,
    _limit: u64,
) -> io::Result<Option<Vec<u8>>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "safe project initialization requires Unix",
    ))
}

/// Read at most `limit` bytes of the regular file at `path`, without
/// following a link at its last name: how `scribe update` reads its own
/// executable, the install receipt beside it and the npm manifest above it.
///
/// # Errors
///
/// When `path` is missing, a link or not a regular file, cannot be read, or
/// holds more than `limit` bytes.
pub fn read_no_follow(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = open_no_follow(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    read_bounded(file, limit)
}

fn read_bounded(file: File, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(io::Error::other(format!("file exceeds {limit} bytes")));
    }
    Ok(bytes)
}

/// Replace the regular file at `path` with `bytes` and give it exactly `mode`,
/// whatever the process umask, as `scribe update` installs a verified release
/// and then its install receipt: the bytes go to a new file beside `path`
/// (created exclusively, flushed), which is renamed over it, so a reader or a
/// running hook sees the whole old file or the whole new one. The staged file
/// is removed on any failure.
/// `path` must already be a regular file, not a link; anything else is
/// refused before a byte is written.
///
/// # Errors
///
/// When `path` is not a regular file, or staging, flushing or the rename
/// fails.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "scribe update replaces its own executable and receipt: stat, stage, rename (STD-02 \
        R5)"
)]
pub fn replace_file(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::other("the file is a link or not a regular file"));
    }
    stage_and_rename(path, bytes, mode)
}

/// Write `bytes` to the file at `path` and give it exactly `mode`, whether
/// a regular file is there already or none is: how the job that starts
/// Scribe's worker is written under the user's home. The bytes are staged
/// beside `path` and renamed over it, as [`replace_file`] does. The folders
/// above `path` that are missing are made first, each for the owner alone.
/// A link or anything else that is not a regular file at `path` is refused
/// before a byte is written, so the write cannot land in another file.
///
/// # Errors
///
/// When `path` holds something other than a regular file, or making a
/// folder, staging, flushing or the rename fails.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the timer's job is a host file under the user's home: stat, stage, rename (STD-02 \
        R5)"
)]
pub fn write_file(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Err(io::Error::other("the file is a link or not a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .ok_or_else(|| io::Error::other("the file has no parent directory"))?;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        Err(error) => return Err(error),
    }
    stage_and_rename(path, bytes, mode)
}

/// Write the file at `path`: unsupported off Unix, where Scribe installs no
/// job.
///
/// # Errors
///
/// Always.
#[cfg(not(unix))]
pub fn write_file(_path: &Path, _bytes: &[u8], _mode: u32) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "writing the timer's job requires Unix",
    ))
}

/// Remove the file at `path`. One that is gone already is fine. A link is
/// removed itself, never what it points at.
///
/// # Errors
///
/// When the file is there and cannot be removed.
#[expect(
    clippy::disallowed_methods,
    reason = "the timer's job is a host file under the user's home (STD-02 R5)"
)]
pub fn remove_file(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// Stage `bytes` in a new file beside `path`, created exclusively with
/// `mode` and flushed, and rename it over `path`. The staged file is
/// removed on any failure.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the one staged write behind replace_file and write_file (STD-02 R5)"
)]
fn stage_and_rename(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("the file has no parent directory"))?;
    // A name no other run is using: the pid and an attempt count, moving
    // past a leftover or a reused pid's file instead of failing on it.
    let (staged, mut file) = (0..64)
        .find_map(|attempt| {
            let staged = parent.join(format!(".scribe-update.{}.{attempt}", std::process::id()));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .open(&staged)
            {
                Ok(file) => Some(Ok((staged, file))),
                Err(source) if source.kind() == io::ErrorKind::AlreadyExists => None,
                Err(error) => Some(Err(error)),
            }
        })
        .unwrap_or_else(|| Err(io::Error::other("no free name to stage the file beside it")))?;
    let result = (|| {
        file.write_all(bytes)?;
        // The umask narrowed the mode the file was created with.
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&staged, path)?;
        if let Ok(dir) = std::fs::File::open(parent) {
            // A filesystem that cannot flush a directory keeps the rename as
            // it keeps any other.
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result
}

/// Replace the regular file at `path`: unsupported off Unix, where
/// `scribe update` reports how to install a release by hand instead.
///
/// # Errors
///
/// Always.
#[cfg(not(unix))]
pub fn replace_file(_path: &Path, _bytes: &[u8], _mode: u32) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "replacing the scribe binary requires Unix",
    ))
}
