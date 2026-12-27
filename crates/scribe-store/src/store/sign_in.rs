//! Scribe's own provider sign-in (docs/design/worker/2_design.md §4): one
//! private file under the root that the user creates. It is read here and
//! nowhere else, and deleted here when the user asks for that. Nothing that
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

/// How an Anthropic API key begins. A key is no sign-in: Scribe signs in
/// with the token of `claude setup-token` only.
const API_KEY_START: &str = "sk-ant-api";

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
    /// A private file that is not one line of printable text.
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
        let Some((path, _)) = self.inspect_claude_sign_in()? else {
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
        if line.is_empty() {
            return Ok(SignInFile::Empty);
        }
        if !line.chars().all(|ch| ch.is_ascii_graphic()) {
            return Ok(SignInFile::NotOneLine);
        }
        if line.len() < MIN_SECRET_CHARS || line.contains(['"', '\\']) {
            return Ok(SignInFile::NotAToken);
        }
        let secret = SignIn(line.to_owned());
        if line.starts_with(API_KEY_START) {
            return Ok(SignInFile::ApiKey(secret));
        }
        Ok(SignInFile::Ready(secret))
    }

    /// Delete the Claude Code sign-in file, and say whether there was one.
    /// Only that file: the folder stays. The file is not opened.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Symlink`] when the sign-in's folder or the file is
    /// a link: neither is followed or removed. The errors of removing a
    /// file otherwise.
    pub fn forget_claude_sign_in(&self) -> Result<bool> {
        let path = self.claude_sign_in_path();
        // A link at the folder is refused by the removal itself, before
        // anything is removed; this only says whether there is a file.
        let found = file::symlink_metadata(&path)?.is_some();
        file::remove(&self.root, &path)?;
        Ok(found)
    }

    /// Inspect `<root>/sign-in` and `<root>/sign-in/claude-code` without
    /// opening the file: both must be this user's own private entries (no
    /// link, directory / regular file, owner-only mode) and the file must
    /// have a single hard link. Returns `Ok(None)` when the root, folder or
    /// file does not exist.
    fn inspect_claude_sign_in(&self) -> Result<Option<(PathBuf, std::fs::Metadata)>> {
        let Some(root) = file::resolve_root(&self.root)? else {
            return Ok(None);
        };
        let dir = root.join(SIGN_IN_DIR);
        let Some(meta) = file::inspect_private(&dir, CLAUDE_CODE)? else {
            return Ok(None);
        };
        let path = dir.join(CLAUDE_CODE);
        check_single_link(&path, &meta)?;
        Ok(Some((path, meta)))
    }
}

/// Refuse a sign-in file that has a second name: whoever holds that name
/// reads or replaces the file without coming here, as with a lock file.
#[cfg(unix)]
fn check_single_link(path: &Path, meta: &std::fs::Metadata) -> Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    let links = meta.nlink();
    if links == 1 {
        return Ok(());
    }
    Err(Error::NotRegular {
        path: path.to_path_buf(),
        found: format!("a file with {links} hard links"),
    })
}

/// No link count to check on this platform.
#[cfg(not(unix))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the Unix twin can fail, and the caller treats both alike"
)]
fn check_single_link(_path: &Path, _meta: &std::fs::Metadata) -> Result<()> {
    Ok(())
}

/// Where a file lies and when it was written: its device and inode, and
/// its change and modification times.
#[cfg(unix)]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the twin for other platforms can find no time"
)]
fn on_disk(meta: &std::fs::Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    Some(format!(
        "{}:{} {}.{:09} {}.{:09}",
        meta.dev(),
        meta.ino(),
        meta.ctime(),
        meta.ctime_nsec(),
        meta.mtime(),
        meta.mtime_nsec(),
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
