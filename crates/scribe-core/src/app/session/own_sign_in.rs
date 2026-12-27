//! Scribe's own sign-in as the commands meet it: usable, or what is wrong
//! with its file and the step that repairs it
//! (docs/design/worker/2_design.md §4). The file itself is read by the
//! store's one reader.

use std::path::Path;

use crate::store::{Error as StoreError, MIN_SECRET_CHARS, SignIn, SignInFile, Store};

/// The code of a sign-in file that does not exist. Nothing is wrong with a
/// store that has none until something needs the sign-in.
pub const SIGN_IN_MISSING: &str = "signin_missing";

/// What whoever sets up or removes Scribe's sign-in is told (§4).
pub const NOT_CANCELLED: &str = "Deleting Scribe's copy does not cancel the token: it stays \
     valid until it ends, and we know of no documented way to cancel it early";

/// The code of a sign-in file that holds an API key.
pub const SIGN_IN_API_KEY: &str = "signin_api_key";

/// Why the sign-in file gives no sign-in. Nothing of what the file holds is
/// in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInFault {
    /// The stable code.
    pub code: &'static str,
    /// What was found, with the file's path.
    pub detail: String,
    /// The step that repairs it, when there is one.
    pub fix: Option<String>,
}

/// The step that replaces Scribe's Claude Code sign-in at `path`.
#[must_use]
pub fn new_sign_in(path: &Path) -> String {
    format!(
        "remove {} and save the token of `claude setup-token` there again",
        path.display()
    )
}

/// The Claude Code sign-in of `store`, or why its file gives none.
///
/// # Errors
///
/// What is wrong with the file, [`SIGN_IN_MISSING`] included.
pub fn usable_sign_in(store: &Store) -> Result<SignIn, SignInFault> {
    let path = store.claude_sign_in_path();
    let again = new_sign_in(&path);
    let fault = |code, detail: String, fix| SignInFault { code, detail, fix };
    Err(match store.claude_sign_in() {
        Ok(SignInFile::Ready(token)) => return Ok(token),
        // By its form alone, before any call: nothing of the key is in
        // the fault.
        Ok(SignInFile::ApiKey(_)) => fault(
            SIGN_IN_API_KEY,
            format!(
                "{} holds an API key: Scribe signs in with the token of `claude setup-token` \
                 only, and makes no call with a key",
                path.display()
            ),
            Some(again),
        ),
        Ok(SignInFile::Missing) => fault(
            SIGN_IN_MISSING,
            format!("{} does not exist", path.display()),
            Some(format!(
                "run `claude setup-token` and save its token in {}, mode 600, in a folder of \
                 mode 700. {NOT_CANCELLED}",
                path.display()
            )),
        ),
        Ok(SignInFile::Empty) => fault(
            "signin_empty",
            format!("{} is empty", path.display()),
            Some(again),
        ),
        Ok(SignInFile::NotOneLine) => fault(
            "signin_malformed",
            format!("{} is not one line of text", path.display()),
            Some(again),
        ),
        Ok(SignInFile::NotAToken) => fault(
            "signin_malformed",
            format!(
                "{} does not hold a token: a token has at least {MIN_SECRET_CHARS} characters \
                 and no quote or backslash",
                path.display()
            ),
            Some(again),
        ),
        Err(error) => {
            let (code, fix) = match error.code() {
                "store_permissions" => ("signin_permissions", loosened(&error)),
                "store_symlink" => ("signin_link", Some(again)),
                "store_foreign_owner" => ("signin_owner", Some(again)),
                "store_not_regular" => ("signin_not_regular", Some(again)),
                _ => ("signin_unreadable", None),
            };
            fault(code, found_text(&error), fix)
        }
    })
}

/// What `error` found, as a sentence and never the step that fixes it: the
/// step is the fault's `fix` (output-contract.md, `status --check`). The text
/// of a permissions or a link error carries its step after what was found, so
/// those are built from the error's fields, and the step is left out.
fn found_text(error: &StoreError) -> String {
    if let StoreError::Permissions { path, mode, .. } = error {
        format!(
            "refusing {}: mode {mode:o} is open to other users",
            path.display()
        )
    } else if let StoreError::Symlink { path } = error {
        format!(
            "refusing {}: it is a symbolic link, and the store uses only regular files",
            path.display()
        )
    } else {
        error.to_string()
    }
}

/// The step that closes what `error` found open to other users, in the
/// kit's own words: a `chmod` that can be pasted into a shell, with the
/// path as one quoted word, or, for a path no command can name, what to
/// do by hand.
fn loosened(error: &StoreError) -> Option<String> {
    let StoreError::Permissions { .. } = error else {
        return None;
    };
    // The error's text is the kit's: what was found, then the remedy.
    let text = error.to_string();
    let remedy = text.strip_prefix(&format!("{}; ", found_text(error)))?;
    Some(
        remedy
            .strip_prefix("fix with: ")
            .unwrap_or(remedy)
            .to_owned(),
    )
}
