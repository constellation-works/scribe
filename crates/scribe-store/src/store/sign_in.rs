//! Scribe's own provider sign-in (docs/design/worker/2_design.md §4): one
//! private file under the root that the user creates. It is read here and
//! nowhere else. Nothing that copies the store names this folder: an export
//! writes only the files it lists, and a snapshot only the database.

use std::path::PathBuf;

use super::Store;
use crate::driver::file;
use crate::error::Result;
use crate::redact::MIN_SECRET_CHARS;

/// The folder under the root that holds Scribe's own sign-ins.
pub const SIGN_IN_DIR: &str = "sign-in";

/// The Claude Code sign-in's file name in [`SIGN_IN_DIR`]: the token
/// `claude setup-token` prints, and a newline.
const CLAUDE_CODE: &str = "claude-code";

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
    /// A sign-in.
    Ready(SignIn),
}

impl Store {
    /// Where the Claude Code sign-in is kept, whether or not it exists.
    #[must_use]
    pub fn claude_sign_in_path(&self) -> PathBuf {
        self.root.join(SIGN_IN_DIR).join(CLAUDE_CODE)
    }

    /// Read the Claude Code sign-in. A read: nothing is created or changed.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Symlink`], [`crate::Error::ForeignOwner`],
    /// [`crate::Error::Permissions`] or [`crate::Error::NotRegular`] when
    /// the folder or the file is not this user's own private one: a link, a
    /// file of another user, or one a group or others can open. The store's
    /// read errors otherwise.
    pub fn claude_sign_in(&self) -> Result<SignInFile> {
        let Some(root) = file::resolve_root(&self.root)? else {
            return Ok(SignInFile::Missing);
        };
        let dir = root.join(SIGN_IN_DIR);
        let Some(bytes) = file::read_private(&dir, CLAUDE_CODE)? else {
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
        Ok(SignInFile::Ready(SignIn(line.to_owned())))
    }
}
