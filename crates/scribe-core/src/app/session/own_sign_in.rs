//! Scribe's own sign-in as the commands meet it: usable, or what is wrong
//! with its file and the step that repairs it; and saving the token the
//! user pasted at Scribe's prompt (docs/design/worker/2_design.md §4). The
//! file itself is read and written by the store's one place for it.

use std::path::Path;

use crate::store::{Error as StoreError, MIN_SECRET_CHARS, SIGN_IN_DIR, SignIn, SignInFile, Store};

#[cfg(test)]
mod tests;

/// The code of a sign-in file that does not exist. Nothing is wrong with a
/// store that has none until something needs the sign-in.
pub const SIGN_IN_MISSING: &str = "signin_missing";

/// What whoever sets up or removes Scribe's sign-in is told (§4).
pub const NOT_CANCELLED: &str = "Deleting Scribe's copy does not cancel the token: it stays \
     valid until it ends, and we know of no documented way to cancel it early";

/// The code of a sign-in file that holds an API key.
pub const SIGN_IN_API_KEY: &str = "signin_api_key";

/// The code of a pasted token that could not be saved as the sign-in file.
pub const SIGN_IN_NOT_SAVED: &str = "signin_not_saved";

/// What the user pasted at Scribe's prompt. It may be a secret: it has no
/// `Debug` and no `Display`, and nothing but [`save_typed`] reads it.
pub struct Typed(Option<String>);

impl Typed {
    /// One line as it was read, with its line end or without.
    #[must_use]
    pub const fn line(text: String) -> Self {
        Self(Some(text))
    }

    /// More than one line was pasted: none of it is kept.
    #[must_use]
    pub const fn more_than_one_line() -> Self {
        Self(None)
    }
}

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

/// The step that replaces Scribe's Claude Code sign-in at `path` with a
/// new token, for a sign-in the provider refused.
#[must_use]
pub fn new_sign_in(path: &Path) -> String {
    format!(
        "run `scribe summary off --forget-sign-in`, then `scribe summary on` at a terminal, \
         which asks for a new token of `claude setup-token`; or replace {} by hand",
        path.display()
    )
}

/// The step for a sign-in file at `path` that holds no token: the prompt
/// replaces it.
fn paste_again(path: &Path) -> String {
    format!(
        "run `scribe summary on` at a terminal: it asks for the token of `claude setup-token` \
         and replaces {}; or save the token there by hand",
        path.display()
    )
}

/// The step for something at `path` that is not the user's own file:
/// Scribe writes nothing there.
fn clear_the_place(path: &Path) -> String {
    format!(
        "remove {} yourself, then run `scribe summary on` at a terminal, which asks for the \
         token of `claude setup-token`",
        path.display()
    )
}

/// Whether `error` refuses `store`'s own `<root>/sign-in` entry because what
/// lies at that resolved path is not a directory. `cw_fs::inspect_dir` reports
/// [`std::io::ErrorKind::NotADirectory`] as [`StoreError::Io`], whereas
/// [`StoreError::NotRegular`] is only produced for `<root>/sign-in/claude-code`.
fn dir_not_a_directory(file: &Path, error: &StoreError) -> bool {
    let StoreError::Io { path, source, .. } = error else {
        return false;
    };
    if source.kind() != std::io::ErrorKind::NotADirectory {
        return false;
    }
    file.parent().is_some_and(|dir| *path == dir)
}

/// What the user has to remove for `error` at the sign-in file `file`: the
/// sign-in's folder where the error is the folder's own, since removing the
/// file and saving again would leave a link, another user's folder, or a
/// non-directory entry as it is.
fn refused_place<'a>(error: &StoreError, file: &'a Path) -> &'a Path {
    if dir_not_a_directory(file, error) {
        return file.parent().unwrap_or(file);
    }
    if let StoreError::Symlink { path } | StoreError::ForeignOwner { path, .. } = error
        && path.ends_with(SIGN_IN_DIR)
    {
        return file.parent().unwrap_or(file);
    }
    file
}

/// Whether `summary on` may ask for the token at its prompt: the place
/// is empty or holds the user's own file without a token in it. A usable
/// sign-in is not asked for, and where the place is not the user's own
/// private file nothing is asked or written.
#[must_use]
pub fn asks_for_token(fault: &SignInFault) -> bool {
    matches!(
        fault.code,
        SIGN_IN_MISSING | SIGN_IN_API_KEY | "signin_empty" | "signin_malformed"
    )
}

/// Save what the user pasted at Scribe's prompt as the Claude Code sign-in
/// of `store`, when it has a token's form.
///
/// # Errors
///
/// Why nothing was saved, by the codes of the file's reader for what was
/// pasted and for the place, or [`SIGN_IN_NOT_SAVED`]. Nothing of what was
/// pasted is in the fault.
pub fn save_typed(store: &Store, typed: Typed) -> Result<(), SignInFault> {
    save_typed_after(store, typed, || {}, || {})
}

fn save_typed_after(
    store: &Store,
    typed: Typed,
    before: impl FnOnce(),
    after: impl FnOnce(),
) -> Result<(), SignInFault> {
    let again = || {
        Some(String::from(
            "run `scribe summary on` again and paste the token that `claude setup-token` prints, \
             as one line",
        ))
    };
    let refused = |code, detail: &str| SignInFault {
        code,
        detail: format!("{detail}; nothing was saved"),
        fix: again(),
    };
    let Typed(Some(text)) = typed else {
        return Err(refused(
            "signin_malformed",
            "what was pasted is more than one line",
        ));
    };
    let token = match SignInFile::of_line(text.trim()) {
        SignInFile::Ready(token) => token,
        SignInFile::Missing | SignInFile::Empty => {
            return Err(refused("signin_empty", "nothing was pasted"));
        }
        SignInFile::NotOneLine => {
            return Err(refused(
                "signin_malformed",
                "what was pasted is not one line of printable ASCII without spaces",
            ));
        }
        SignInFile::NotAToken => {
            return Err(SignInFault {
                code: "signin_malformed",
                detail: format!(
                    "what was pasted is not a token: a token has at least {MIN_SECRET_CHARS} \
                     characters and no quote or backslash; nothing was saved"
                ),
                fix: again(),
            });
        }
        SignInFile::ApiKey(_) => {
            return Err(refused(
                SIGN_IN_API_KEY,
                "what was pasted is an API key: Scribe signs in with the token of `claude \
                 setup-token` only, and makes no call with a key",
            ));
        }
    };
    before();
    let (path, result) = store.save_claude_sign_in_with_path(&token);
    after();
    let saved = result.map_err(|error| match place_code(&path, &error) {
        Some((code, fix)) => SignInFault {
            code,
            detail: format!("{}; nothing was saved", found_text(&path, &error)),
            fix: fix.or_else(|| Some(clear_the_place(refused_place(&error, &path)))),
        },
        None => SignInFault {
            code: SIGN_IN_NOT_SAVED,
            detail: format!("{error}; the token was not saved"),
            fix: Some(format!(
                "see that {} can be written, then run `scribe summary on` again",
                path.parent().unwrap_or(&path).display()
            )),
        },
    })?;
    if saved {
        return Ok(());
    }
    // Asked for because there was none: one that appeared since stays.
    Err(SignInFault {
        code: SIGN_IN_NOT_SAVED,
        detail: format!(
            "{} holds a sign-in that was not there when the token was asked for; it stays as \
             it is, and the pasted token was not saved",
            path.display()
        ),
        fix: Some(String::from(
            "run `scribe summary on` again to use the sign-in that is there; to replace it, \
             run `scribe summary off --forget-sign-in` first",
        )),
    })
}

/// The code of a place that is not the user's own private file or folder,
/// and the step where the error itself names one.
fn place_code(file: &Path, error: &StoreError) -> Option<(&'static str, Option<String>)> {
    if dir_not_a_directory(file, error) {
        return Some(("signin_not_regular", None));
    }
    Some(match error.code() {
        "store_permissions" => ("signin_permissions", loosened(file, error)),
        "store_symlink" => ("signin_link", None),
        "store_foreign_owner" => ("signin_owner", None),
        "store_not_regular" => ("signin_not_regular", None),
        _ => return None,
    })
}

/// The Claude Code sign-in of `store`, or why its file gives none.
///
/// # Errors
///
/// What is wrong with the file, [`SIGN_IN_MISSING`] included.
pub fn usable_sign_in(store: &Store) -> Result<SignIn, SignInFault> {
    usable_sign_in_after(store, || {}, || {})
}

fn usable_sign_in_after(
    store: &Store,
    before: impl FnOnce(),
    after: impl FnOnce(),
) -> Result<SignIn, SignInFault> {
    before();
    let (path, result) = store.claude_sign_in_with_path();
    let again = paste_again(&path);
    let fault = |code, detail: String, fix| SignInFault { code, detail, fix };
    after();
    Err(match result {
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
                "run `scribe summary on` at a terminal: it asks for the token of `claude \
                 setup-token` and saves it in {}; or save it there by hand, mode 600, in a \
                 folder of mode 700. {NOT_CANCELLED}",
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
            format!(
                "{} is not one line of printable ASCII without spaces",
                path.display()
            ),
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
            let clear = || Some(clear_the_place(refused_place(&error, &path)));
            let (code, fix) = match place_code(&path, &error) {
                Some((code, fix)) => (code, fix.or_else(clear)),
                // A file over the store's cap is no token, and the prompt
                // asks only once it is gone.
                None if matches!(error, StoreError::TooLarge { .. }) => {
                    ("signin_unreadable", clear())
                }
                None => ("signin_unreadable", None),
            };
            fault(code, found_text(&path, &error), fix)
        }
    })
}

/// What `error` found, as a sentence and never the step that fixes it: the
/// step is the fault's `fix` (output-contract.md, `status --check`). The text
/// of a permissions or a link error carries its step after what was found, so
/// those are built from the error's fields, and the step is left out.
fn found_text(file: &Path, error: &StoreError) -> String {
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
    } else if let StoreError::Io { path, .. } = error
        && dir_not_a_directory(file, error)
    {
        format!("refusing {}: it is not a directory", path.display())
    } else {
        error.to_string()
    }
}

/// The step that closes what `error` found open to other users, in the
/// kit's own words: a `chmod` that can be pasted into a shell, with the
/// path as one quoted word, or, for a path no command can name, what to
/// do by hand.
fn loosened(file: &Path, error: &StoreError) -> Option<String> {
    let StoreError::Permissions { .. } = error else {
        return None;
    };
    // The error's text is the kit's: what was found, then the remedy.
    let text = error.to_string();
    let remedy = text.strip_prefix(&format!("{}; ", found_text(file, error)))?;
    Some(
        remedy
            .strip_prefix("fix with: ")
            .unwrap_or(remedy)
            .to_owned(),
    )
}
