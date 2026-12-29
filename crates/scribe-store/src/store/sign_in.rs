//! Scribe's own provider sign-in (docs/design/worker/2_design.md §4): one
//! private file under the root, saved here from what the user pasted at
//! Scribe's prompt, or created by hand. It is read here and nowhere else,
//! and deleted here when the user asks for that. Nothing that
//! copies the store names this folder: an export writes only the files it
//! lists, and a snapshot only the database.

use std::path::{Path, PathBuf};

use super::Store;
use crate::driver::file;
use crate::error::{Error, Result};
use crate::redact::MIN_SECRET_CHARS;

/// The folder under the root that holds Scribe's own sign-ins.
pub const SIGN_IN_DIR: &str = "sign-in";

/// The Claude Code sign-in's file name in [`SIGN_IN_DIR`]: the token
/// `claude setup-token` prints, and a newline.
const CLAUDE_CODE: &str = "claude-code";

/// How ordinary and admin API keys begin. A key is no sign-in: Scribe signs in
/// with the token of `claude setup-token` only.
const API_KEY_PREFIXES: [&str; 2] = ["sk-ant-api", "sk-ant-admin"];

/// A provider sign-in. It is a secret: it has no `Debug` and no `Display`,
/// so it reaches a log, an error or an output only where code asks for it by
/// name.
#[derive(Clone, PartialEq, Eq)]
pub struct SignIn(String);

impl SignIn {
    /// The secret itself, for the one child that signs in with it and for
    /// the redactor that masks it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// What is at a sign-in's path.
#[derive(Clone, PartialEq, Eq)]
pub enum SignInFile {
    /// Nothing: the user has not created it.
    Missing,
    /// A private file with nothing in it.
    Empty,
    /// A private file that is not one line of printable ASCII without spaces.
    NotOneLine,
    /// One line that cannot be a token: shorter than the shortest value the
    /// redactor masks, or with a quote or a backslash, which a JSON text
    /// writes differently, so a mask would not find it there.
    NotAToken,
    /// One line in the form of an API key, which is no sign-in. Its value
    /// is kept for the redactor alone: nothing signs in with it.
    ApiKey(SignIn),
    /// A sign-in.
    Ready(SignIn),
}

impl SignInFile {
    /// What one line gives: the line a sign-in file holds, or the one the
    /// user pasted at Scribe's prompt. The one place that knows a token's
    /// form.
    #[must_use]
    pub fn of_line(line: &str) -> Self {
        if line.is_empty() {
            return Self::Empty;
        }
        if !line.chars().all(|ch| ch.is_ascii_graphic()) {
            return Self::NotOneLine;
        }
        if line.len() < MIN_SECRET_CHARS || line.contains(['"', '\\']) {
            return Self::NotAToken;
        }
        let secret = SignIn(line.to_owned());
        if API_KEY_PREFIXES
            .iter()
            .any(|prefix| line.starts_with(prefix))
        {
            return Self::ApiKey(secret);
        }
        Self::Ready(secret)
    }

    /// The secret the file holds, whether or not it is a sign-in, for the
    /// redactor that masks it.
    #[must_use]
    pub fn secret(self) -> Option<SignIn> {
        match self {
            Self::ApiKey(secret) | Self::Ready(secret) => Some(secret),
            Self::Missing | Self::Empty | Self::NotOneLine | Self::NotAToken => None,
        }
    }
}

impl Store {
    /// Where the Claude Code sign-in is kept, whether or not it exists.
    #[must_use]
    pub fn claude_sign_in_path(&self) -> PathBuf {
        self.root.join(SIGN_IN_DIR).join(CLAUDE_CODE)
    }

    /// The Claude Code sign-in file as it lies on disk, without opening it:
    /// which file it is and when it was last written or changed. Replacing
    /// or rewriting the file gives another value; nothing of what the file
    /// holds goes into it, not even its length. `None` when there is no
    /// file, the folder or file fails the store's privacy checks, or it
    /// cannot be examined.
    #[must_use]
    pub fn claude_sign_in_file(&self) -> Option<String> {
        let (_, meta) = self.inspect_claude_sign_in().ok()??;
        on_disk(&meta)
    }

    /// Read the Claude Code sign-in. A read: nothing is created or changed.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Symlink`], [`crate::Error::ForeignOwner`],
    /// [`crate::Error::Permissions`] or [`crate::Error::NotRegular`] when
    /// the folder or the file is not this user's own private one: a link, a
    /// file of another user, one a group or others can open, or a file with
    /// a second hard link. The store's
    /// read errors otherwise.
    pub fn claude_sign_in(&self) -> Result<SignInFile> {
        self.claude_sign_in_with_path().1
    }

    /// Read the sign-in and return the file location used by the operation,
    /// including when the read fails or the file is absent.
    pub fn claude_sign_in_with_path(&self) -> (PathBuf, Result<SignInFile>) {
        match file::resolve_root(&self.root) {
            Ok(Some(root)) => {
                let path = root.join(SIGN_IN_DIR).join(CLAUDE_CODE);
                let result = read_sign_in_at(&root);
                (path, result)
            }
            Ok(None) => (self.claude_sign_in_path(), Ok(SignInFile::Missing)),
            Err(error) => (self.claude_sign_in_path(), Err(error)),
        }
    }

    /// Save `sign_in` as the Claude Code sign-in file: one line, mode 600,
    /// in a folder of mode 700, whole or not at all, and say whether it was
    /// saved. The folder is created where there is none. What an
    /// interrupted save left is removed first. The file is then read back
    /// by [`Store::claude_sign_in`] and must give `sign_in`.
    ///
    /// `false` when the file gives a sign-in already, looked at right
    /// before the write: a caller asks for a token only where there is
    /// none, and one that appeared while it asked stays. Nothing is
    /// written then.
    ///
    /// Two saves at the same moment, or a save and a
    /// [`Store::forget_claude_sign_in`], leave one whole file or none: a
    /// save whose staged file was removed under it fails, and no token
    /// stays under another name.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Symlink`], [`crate::Error::ForeignOwner`],
    /// [`crate::Error::Permissions`] or [`crate::Error::NotRegular`] when
    /// the folder or what lies at the file's place is not this user's own
    /// private one; nothing is written then, and what lies there is left
    /// as it is. The errors of a write otherwise, also when the file read
    /// back does not give `sign_in`.
    pub fn save_claude_sign_in(&self, sign_in: &SignIn) -> Result<bool> {
        self.save_claude_sign_in_with_path(sign_in).1
    }

    /// Save the sign-in and return the file location used by the operation,
    /// including when the save fails.
    pub fn save_claude_sign_in_with_path(&self, sign_in: &SignIn) -> (PathBuf, Result<bool>) {
        let fallback = self.claude_sign_in_path();
        if let Err(error) = file::prepare_dir(&self.root) {
            // Preparation checks the root itself. Its error names the path
            // actually checked, including a resolved root alias.
            let root = if let Error::Io { path, .. }
            | Error::Permissions { path, .. }
            | Error::Symlink { path }
            | Error::ForeignOwner { path, .. }
            | Error::NotRegular { path, .. } = &error
            {
                path.as_path()
            } else {
                self.root.as_path()
            };
            return (root.join(SIGN_IN_DIR).join(CLAUDE_CODE), Err(error));
        }
        match file::resolve_root(&self.root) {
            Ok(Some(root)) => {
                let path = root.join(SIGN_IN_DIR).join(CLAUDE_CODE);
                let result = save_sign_in_at(&root, sign_in);
                (path, result)
            }
            Ok(None) => {
                let error = not_saved(&fallback, "its folder is gone");
                (fallback, Err(error))
            }
            Err(error) => (fallback, Err(error)),
        }
    }

    /// Delete the Claude Code sign-in file and what an interrupted save
    /// left of one, and say whether there was something. Only those: the
    /// folder stays. Neither is opened.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Symlink`] when the sign-in's folder or the file is
    /// a link: neither is followed or removed. The errors of removing a
    /// file otherwise, also for what a save left: the error names the
    /// file that is still there.
    pub fn forget_claude_sign_in(&self) -> Result<bool> {
        let Some(root) = file::resolve_root(&self.root)? else {
            return Ok(false);
        };
        let dir = root.join(SIGN_IN_DIR);
        // Check the directory before inspecting the file. Report presence
        // at this check even if another process removes the file first.
        let found = file::inspect_private(&dir, CLAUDE_CODE)?.is_some();
        if found {
            file::remove(&root, &dir.join(CLAUDE_CODE))?;
        }
        let left = file::remove_unfinished(&dir)?;
        Ok(found || left)
    }

    /// Inspect `<root>/sign-in` and `<root>/sign-in/claude-code` without
    /// opening the file: both must be this user's own private entries (no
    /// link, directory / regular file, owner-only mode) and the file must
    /// have a single hard link. Returns `Ok(None)` when the root, folder or
    /// file does not exist.
    fn inspect_claude_sign_in(&self) -> Result<Option<(PathBuf, file::PrivateMetadata)>> {
        let Some(root) = file::resolve_root(&self.root)? else {
            return Ok(None);
        };
        inspect_sign_in_at(&root)
    }
}

fn read_sign_in_at(root: &Path) -> Result<SignInFile> {
    let Some((path, _)) = inspect_sign_in_at(root)? else {
        return Ok(SignInFile::Missing);
    };
    let Some(dir) = path.parent() else {
        return Ok(SignInFile::Missing);
    };
    let Some(bytes) = file::read_private(dir, CLAUDE_CODE)? else {
        return Ok(SignInFile::Missing);
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(SignInFile::NotOneLine);
    };
    let line = text.strip_suffix('\n').map_or(text.as_str(), |line| {
        line.strip_suffix('\r').unwrap_or(line)
    });
    Ok(SignInFile::of_line(line))
}

fn save_sign_in_at(root: &Path, sign_in: &SignIn) -> Result<bool> {
    let dir = root.join(SIGN_IN_DIR);
    let path = dir.join(CLAUDE_CODE);
    file::prepare_subdir(&dir).map_err(|error| root_or_error(root, error))?;
    #[cfg(unix)]
    if let Some(meta) = file::symlink_metadata(&path)? {
        use std::os::unix::fs::MetadataExt as _;
        check_single_link(&path, meta.nlink())?;
    }
    file::remove_unfinished(&dir)?;
    // Only a file that gives a sign-in stops the save here. Whatever
    // else is wrong with the place, the write below refuses it.
    if matches!(read_sign_in_at(root), Ok(SignInFile::Ready(_))) {
        return Ok(false);
    }
    let mut line = sign_in.expose().as_bytes().to_vec();
    line.push(b'\n');
    file::write_private(&dir, CLAUDE_CODE, &line)?;
    if matches!(read_sign_in_at(root)?, SignInFile::Ready(read) if read == *sign_in) {
        Ok(true)
    } else {
        Err(not_saved(&path, "the file does not hold what was written"))
    }
}

fn inspect_sign_in_at(root: &Path) -> Result<Option<(PathBuf, file::PrivateMetadata)>> {
    let dir = root.join(SIGN_IN_DIR);
    let Some(meta) =
        file::inspect_private(&dir, CLAUDE_CODE).map_err(|error| root_or_error(root, error))?
    else {
        return Ok(None);
    };
    let path = dir.join(CLAUDE_CODE);
    #[cfg(unix)]
    check_single_link(&path, meta.st_nlink)?;
    Ok(Some((path, meta)))
}

/// The error of a save that wrote no usable file. Nothing of the sign-in
/// is in it.
fn not_saved(path: &Path, why: &'static str) -> Error {
    Error::io("save", path, std::io::Error::other(why))
}

/// Attribute a `NotADirectory` failure on `<root>/sign-in` to `root` itself
/// when `root` is not a directory, instead of naming a nonexistent child path.
fn root_or_error(root: &Path, error: Error) -> Error {
    let is_root_not_dir = matches!(
        &error,
        Error::Io { source, .. } if source.kind() == std::io::ErrorKind::NotADirectory
    ) && matches!(file::symlink_metadata(root), Ok(Some(meta)) if !meta.is_dir());
    if is_root_not_dir && let Error::Io { action, source, .. } = error {
        return Error::io(action, root, source);
    }
    error
}

/// Refuse a sign-in file that has a second name: whoever holds that name
/// reads or replaces the file without coming here, as with a lock file.
#[cfg(unix)]
fn check_single_link(path: &Path, links: impl Into<u64>) -> Result<()> {
    let links = links.into();
    if links == 1 {
        return Ok(());
    }
    Err(Error::NotRegular {
        path: path.to_path_buf(),
        found: format!("a file with {links} hard links"),
    })
}

/// Where a file lies and when it was written: its device and inode, and
/// its change and modification times.
#[cfg(unix)]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the twin for other platforms can find no time"
)]
fn on_disk(meta: &file::PrivateMetadata) -> Option<String> {
    Some(format!(
        "{}:{} {}.{:09} {}.{:09}",
        meta.st_dev,
        meta.st_ino,
        meta.st_ctime,
        meta.st_ctime_nsec,
        meta.st_mtime,
        meta.st_mtime_nsec,
    ))
}

/// When a file was written: the one sign of a replaced file this platform
/// gives.
#[cfg(not(unix))]
fn on_disk(meta: &std::fs::Metadata) -> Option<String> {
    let written = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!(
        "{}.{:09}",
        written.as_secs(),
        written.subsec_nanos()
    ))
}
