//! Provider transcripts on this host: discovery under the transcript roots,
//! the provenance check, and reads through one checked handle
//! (docs/design/0-scribe/2_design.md §4.1).
//!
//! A hook payload's `transcript_path` is a claim, not authority (STD-05 R1).
//! Before scribe acts on a session it confirms the path is this user's
//! transcript for that session: under a transcripts root, named for the
//! session, a regular file (not a link) owned by this uid and writable by no
//! group or other user. That stops a confused agent or a mistyped command,
//! not a hostile process of the same user (STD-05 R5).
//!
//! The functions take a [`Scope`], the resolved roots and provider, never
//! the caller's context: composition resolves the roots and passes them down.

pub mod antigravity;
#[cfg(unix)]
mod attribution;
mod claude;
pub mod codex;
mod parse;
#[cfg(all(test, unix))]
mod tests;
mod timestamp;

#[cfg(unix)]
use scribe_store::ClaudeCapturePosition;
use scribe_store::Provider;
use scribe_store::session::SessionId;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use crate::fs::{self, File, Metadata};

// Transcript bytes read into typed messages (the domain's `transcript`
// until ORB-27921 PR 5-12), at this module's path.
pub use attribution::{attribute, mention_counts};
pub use parse::*;

const PASS_TAIL_BYTES: u64 = 256 * 1024;

const CODEX_HEADER_BYTES: u64 = 64 * 1024;

const MAX_CHECKED_BYTES: u64 = 64 * 1024 * 1024;

/// Why an Antigravity log past the 64 MiB bound is refused.
pub const ANTIGRAVITY_TOO_LARGE: &str = "Antigravity transcript exceeds 64 MiB";

/// A Codex rollout longer than [`MAX_CHECKED_BYTES`] is streamed: one record,
/// and the conversation records kept, are each bounded by the same 64 MiB a
/// whole rollout was, so no record a whole read accepted is refused.
const CODEX_STREAM: codex::Bounds = codex::Bounds {
    record: MAX_CHECKED_BYTES,
    kept: MAX_CHECKED_BYTES,
};

/// Where a provider's transcripts are, and which provider's they are.
pub struct Scope<'a> {
    roots: Vec<&'a Path>,
    provider: Provider,
}

impl<'a> Scope<'a> {
    /// The transcripts under `roots`, read as `provider`'s.
    #[must_use]
    pub fn new(roots: Vec<&'a Path>, provider: Provider) -> Self {
        Self { roots, provider }
    }

    /// The root `path` lies under, if any.
    fn root_of(&self, path: &Path) -> Option<&'a Path> {
        self.roots.iter().copied().find(|root| {
            if self.provider == Provider::Antigravity {
                antigravity::session_for(root, path).is_some()
            } else {
                path.starts_with(root)
            }
        })
    }

    /// The root `path` lies under, or why none applies: no transcripts root
    /// is configured at all, or `path` lies under none of them.
    fn root_for(&self, path: &Path) -> Result<&'a Path, String> {
        if self.roots.is_empty() {
            return Err(String::from(
                "no transcripts directory: set HOME, CLAUDE_CONFIG_DIR or CODEX_HOME for the selected provider",
            ));
        }
        self.root_of(path).ok_or_else(|| {
            String::from("the transcript is outside the configured transcript roots")
        })
    }
}

/// Whether a transcript that passed its checks is there yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranscriptState {
    /// The transcript exists and passed.
    Present,
    /// The path is right but there is no file yet.
    Missing,
}

/// Why a transcript could not be read.
#[derive(Debug)]
pub enum Unreadable {
    /// The provenance check refused it; the text is why.
    Refused(String),
    /// The file could not be opened or read.
    Io(std::io::Error),
}

/// Why the transcript tree could not be listed.
#[derive(Debug)]
pub enum DiscoverError {
    /// A directory or one of its entries could not be read.
    Read {
        /// The path that could not be read.
        what: String,
        /// Why.
        source: std::io::Error,
    },
    /// The tree is too large, or names a session twice; the text is why.
    Refused(String),
}

/// One read of a Claude transcript's new records ([`claude_window`]).
#[cfg(unix)]
pub enum ClaudeRead {
    /// The file changed during the read (cut short, truncated or rewritten
    /// in place): read it again.
    Retry,
    /// The new complete records, or `None` when there are none.
    Window(Option<ClaudeWindow>),
}

/// What a Claude read does when only the file's modification time differs from
/// a saved place at its end. Every other misfit reads the file from the start.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touched {
    /// Read from the start: an edit of the same size may sit where the place's
    /// samples do not look.
    ReadAgain,
    /// Take the place as fitting: there are no new records.
    TakeAsRead,
}

/// A Claude transcript's new complete records and where they end.
#[cfg(unix)]
pub struct ClaudeWindow {
    /// The records' bytes.
    pub bytes: Vec<u8>,
    /// Whether the read resumed from the saved position.
    pub resumed: bool,
    /// Where the records end, for the next read.
    pub position: ClaudeCapturePosition,
}

/// Whether a Codex read parses the rollout and checks its identity.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rollout {
    Verify,
    Unparsed,
    Header,
}

/// A checked read: the bytes with the verified Codex host identity when the
/// rollout was verified.
type CheckedRead = Option<(Vec<u8>, Option<SessionId>)>;

/// TranscriptState entries found under a root: regular files, and entries named
/// like a transcript whose file type is refused (a link, a device, a
/// directory). A refused entry is present, not absent: it is never read. Every
/// refused entry is kept, sorted by id and path, even when several in one root
/// share a session id; a caller that opens them checks each one.
#[derive(Debug, Default)]
pub struct Discovered {
    /// The regular transcripts, by session id.
    pub files: Vec<(SessionId, PathBuf)>,
    /// The entries named like a transcript whose file type is refused.
    pub refused: Vec<(SessionId, PathBuf)>,
    /// The session ids named by more than one transcript, kept out of
    /// `files`. Only [`listed_for`] fills it; the other listings refuse a
    /// duplicate instead.
    pub ambiguous: Vec<SessionId>,
}

/// When `path` was last modified, when it is a regular file and the file
/// system says, without following a link in its last component.
#[must_use]
pub fn modified(path: &Path) -> Option<std::time::SystemTime> {
    let meta = fs::symlink_metadata(path).ok()?;
    meta.file_type()
        .is_file()
        .then(|| meta.modified().ok())
        .flatten()
}

/// Open `path` checked, read its complete records after `prior`, at most about
/// `limit` bytes of them, and ask for a retry when the file changed during the
/// read. `touched` says whether a change of modification time alone leaves
/// `prior` in place.
///
/// # Errors
///
/// [`Unreadable`].
#[cfg(unix)]
pub fn claude_window(
    scope: &Scope<'_>,
    path: &Path,
    session: &SessionId,
    prior: Option<&ClaudeCapturePosition>,
    limit: Option<u64>,
    touched: Touched,
) -> Result<Option<ClaudeRead>, Unreadable> {
    let Some((mut file, meta)) = open_checked(scope, path, session)? else {
        return Ok(None);
    };
    let window = match claude::read_window(&mut file, &meta, prior, limit, touched) {
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Ok(Some(ClaudeRead::Retry));
        }
        result => result.map_err(Unreadable::Io)?,
    };
    let after = file.metadata().map_err(Unreadable::Io)?;
    // Retry a truncation or same-size rewrite during the read.
    // Appends past the snapshot's end are for the next hook.
    if after.len() < meta.len()
        || (after.len() == meta.len()
            && after.modified().map_err(Unreadable::Io)?
                != meta.modified().map_err(Unreadable::Io)?)
    {
        return Ok(Some(ClaudeRead::Retry));
    }
    Ok(Some(ClaudeRead::Window(window.map(|window| {
        ClaudeWindow {
            bytes: window.bytes,
            resumed: window.resumed,
            position: window.position,
        }
    }))))
}

/// The path-shape half of the provenance check: `path` is absolute, free of
/// `.` and `..`, under `root`, and named for `session`. Reads nothing.
fn check_shape(path: &Path, session: &SessionId, root: &Path) -> Result<(), String> {
    let inside = path.is_absolute()
        && !path
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
        && path.starts_with(root);
    if !inside {
        return Err(format!(
            "the transcript path is not under {}",
            root.display()
        ));
    }
    let codex_name = path
        .file_stem()
        .and_then(|text| text.to_str())
        .is_some_and(|text| text.starts_with("rollout-") && text.ends_with(&format!("-{session}")));
    let named = path.extension().is_some_and(|entry| entry == "jsonl")
        && path
            .file_stem()
            .is_some_and(|stem| stem == session.as_str())
        || (path.extension().is_some_and(|entry| entry == "jsonl") && codex_name);
    if !named {
        return Err(String::from(
            "the transcript is not named for the payload's session_id",
        ));
    }
    Ok(())
}

/// Check `path` is this user's Claude Code transcript for `session`, under
/// `root` (the transcripts directory). The error is why not, for the reply.
///
/// This inspects the path and reads nothing: a caller that goes on to read
/// the transcript uses [`read_checked`], which checks the file it opened
/// rather than the name it was told, so a swap in between cannot redirect
/// the read.
fn check_transcript(
    path: &Path,
    session: &SessionId,
    root: &Path,
) -> Result<TranscriptState, String> {
    check_shape(path, session, root)?;
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(TranscriptState::Missing);
        }
        Err(error) => return Err(format!("cannot inspect the transcript: {error}")),
    };
    if !meta.file_type().is_file() {
        return Err(String::from("the transcript is not a regular file"));
    }
    let real_root = fs::canonicalize(root)
        .map_err(|error| format!("cannot resolve transcript root: {error}"))?;
    let real =
        fs::canonicalize(path).map_err(|error| format!("cannot resolve transcript: {error}"))?;
    if !real.starts_with(&real_root) {
        return Err(String::from("transcript escapes its physical root"));
    }
    private_to_this_user(&meta)?;
    Ok(TranscriptState::Present)
}

/// Whether the transcript is this user's alone to write: owned by this uid,
/// with no group or other write bit. Every provenance decision calls this on
/// the file it checked (path preflight, open handle, handle read), so a
/// writable transcript is refused whichever entry point reached it (STD-05 R9).
#[cfg(unix)]
fn private_to_this_user(meta: &Metadata) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let uid = rustix::process::geteuid().as_raw();
    if meta.uid() != uid {
        return Err(format!(
            "the transcript is owned by uid {}, not this user (uid {uid})",
            meta.uid()
        ));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(String::from(
            "the transcript is writable by another user (a group or other write bit is set)",
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn private_to_this_user(_meta: &Metadata) -> Result<(), String> {
    Ok(())
}

/// Provider-aware check. Codex names rollouts with a timestamp prefix and
/// supplies the session identity in host metadata, which must agree.
pub fn check(
    scope: &Scope<'_>,
    path: &Path,
    session: &SessionId,
) -> Result<TranscriptState, String> {
    if scope.provider == Provider::Antigravity {
        return read_checked(scope, path, session)
            .map(|bytes| {
                if bytes.is_some() {
                    TranscriptState::Present
                } else {
                    TranscriptState::Missing
                }
            })
            .map_err(|unreadable| match unreadable {
                Unreadable::Refused(why) => why,
                Unreadable::Io(error) => error.to_string(),
            });
    }
    let root = scope.root_for(path)?;
    let found = check_transcript(path, session, root)?;
    let codex_name = path
        .file_stem()
        .and_then(|text| text.to_str())
        .is_some_and(|text| text.starts_with("rollout-"));
    if codex_name != (scope.provider == Provider::Codex) {
        return Err(String::from(
            "transcript provider does not match --provider",
        ));
    }
    if matches!(found, TranscriptState::Present) && scope.provider == Provider::Codex {
        let (_, verified) = read_for_verified(scope, path).map_err(|error| error.to_string())?;
        if verified.as_ref() != Some(session) {
            return Err(String::from("Codex session_meta does not match session_id"));
        }
    }
    Ok(found)
}

/// Check `path` is this user's transcript for `session` and read it, through
/// one handle: the file is opened once, every component below the
/// transcripts root without following links (and without blocking on a
/// pipe), and its type, owner and bytes come from that open file. A path
/// swapped for a link or another file after discovery is refused or read as
/// what it now is under the root, never followed out of it.
///
/// `Ok(None)` is a transcript that does not exist yet, like
/// [`TranscriptState::Missing`]; the error is why not, for the reply.
pub fn read_checked(
    scope: &Scope<'_>,
    path: &Path,
    session: &SessionId,
) -> Result<Option<Vec<u8>>, Unreadable> {
    let Some((bytes, verified)) = read_checked_with(scope, path, session, Rollout::Verify)? else {
        return Ok(None);
    };
    if scope.provider == Provider::Codex && verified.as_ref() != Some(session) {
        return Err(Unreadable::Refused(String::from(
            "Codex session_meta does not match session_id",
        )));
    }
    Ok(Some(bytes))
}

/// Read complete conversation records from a bounded tail of a checked
/// transcript. Codex also checks its opening identity on the same handle.
/// The caller must use a full checked read before preparing model input.
///
/// # Errors
///
/// [`Unreadable`]. A path that no longer exists returns `Ok(None)`.
pub fn read_tail(
    scope: &Scope<'_>,
    path: &Path,
    session: &SessionId,
) -> Result<Option<Vec<Message>>, Unreadable> {
    let Some((mut file, meta)) = open_checked(scope, path, session)? else {
        return Ok(None);
    };
    // The tail is bounded whatever the file's length, and a full Codex read
    // streams a rollout of any length (`read_codex`), so only Antigravity
    // keeps its whole-file bound here.
    if scope.provider == Provider::Antigravity && meta.len() > MAX_CHECKED_BYTES {
        return Err(Unreadable::Refused(String::from(ANTIGRAVITY_TOO_LARGE)));
    }
    let mut header = Vec::new();
    if scope.provider == Provider::Codex {
        (&mut file)
            .take(CODEX_HEADER_BYTES)
            .read_to_end(&mut header)
            .map_err(Unreadable::Io)?;
    }
    let start = meta.len().saturating_sub(PASS_TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).map_err(Unreadable::Io)?;
    let mut bytes = Vec::new();
    file.take(meta.len() - start)
        .read_to_end(&mut bytes)
        .map_err(Unreadable::Io)?;
    if u64::try_from(bytes.len()).ok() != Some(meta.len() - start) {
        return Err(Unreadable::Io(std::io::Error::from(
            std::io::ErrorKind::UnexpectedEof,
        )));
    }

    // Exclude the first (possibly cut) line and the provider's unfinished
    // final line. Read only through the original snapshot's end.
    let mut tail = bytes.as_slice();
    if start > 0 {
        tail = tail
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(&[], |at| &tail[at + 1..]);
    }
    let complete_end = tail
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |at| at + 1);
    if complete_end < tail.len()
        && serde_json::from_slice::<serde::de::IgnoredAny>(&tail[complete_end..]).is_err()
    {
        tail = &tail[..complete_end];
    }
    let messages = match scope.provider {
        Provider::ClaudeCode => Ok(parse_claude(tail).0),
        Provider::Codex => codex::tail_messages(&header, tail, session),
        Provider::Antigravity => antigravity::parse(tail),
    };
    messages.map(Some).map_err(Unreadable::Refused)
}

/// [`read_checked`] without its Codex rollout check: the file's path,
/// type, owner, mode and size are checked on the one open handle and its
/// bytes returned unparsed, for a caller that classifies a Codex session
/// itself before parsing it (the instruction check refuses a `codex exec`
/// rollout as not interactive rather than as unreadable).
pub fn read_checked_bytes(
    scope: &Scope<'_>,
    path: &Path,
    session: &SessionId,
) -> Result<Option<Vec<u8>>, Unreadable> {
    read_checked_with(scope, path, session, Rollout::Unparsed)
        .map(|checked| checked.map(|(bytes, _)| bytes))
}

/// Read only the transcript prelude, with the same path and open-handle checks.
pub fn claude_header(
    scope: &Scope<'_>,
    path: &Path,
    session: &SessionId,
) -> Result<Option<Vec<u8>>, Unreadable> {
    read_checked_with(scope, path, session, Rollout::Header)
        .map(|checked| checked.map(|(bytes, _)| bytes))
}

fn read_checked_with(
    scope: &Scope<'_>,
    path: &Path,
    session: &SessionId,
    rollout: Rollout,
) -> Result<CheckedRead, Unreadable> {
    let Some((file, _)) = open_checked(scope, path, session)? else {
        return Ok(None);
    };
    read_opened(scope, path, file, rollout)
        .map(|(bytes, verified)| Some((bytes, verified)))
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::InvalidInput {
                Unreadable::Refused(error.to_string())
            } else {
                Unreadable::Io(error)
            }
        })
}

/// Open and check one file before any read or seek.
pub fn open_checked(
    scope: &Scope<'_>,
    path: &Path,
    session: &SessionId,
) -> Result<Option<(File, Metadata)>, Unreadable> {
    let refused = |why: &str| Unreadable::Refused(String::from(why));
    if scope.provider == Provider::Antigravity {
        if scope
            .root_of(path)
            .and_then(|root| antigravity::session_for(root, path))
            .as_ref()
            != Some(session)
        {
            return Err(refused(
                "the Antigravity transcript must be under a configured root and named for the conversation id",
            ));
        }
    } else {
        let root = scope.root_for(path).map_err(Unreadable::Refused)?;
        check_shape(path, session, root).map_err(Unreadable::Refused)?;
        let codex_name = path
            .file_stem()
            .and_then(|text| text.to_str())
            .is_some_and(|text| text.starts_with("rollout-"));
        if codex_name != (scope.provider == Provider::Codex) {
            return Err(refused("transcript provider does not match --provider"));
        }
    }
    let file = match open_transcript(scope, path) {
        Ok(file) => file,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) if fs::is_link_refusal(&source) => {
            return Err(refused("the transcript is not a regular file"));
        }
        Err(error) => return Err(Unreadable::Io(error)),
    };
    let meta = file.metadata().map_err(Unreadable::Io)?;
    if !meta.is_file() {
        return Err(refused("the transcript is not a regular file"));
    }
    private_to_this_user(&meta).map_err(Unreadable::Refused)?;
    Ok(Some((file, meta)))
}

/// Read a transcript [`check`] passed, through the same handle discipline as
/// [`read_checked`] (opened without following links, validated on the open
/// file). Prefer [`read_checked`] when the caller has no other use for the
/// separate check.
pub fn read_for(scope: &Scope<'_>, path: &Path) -> std::io::Result<Vec<u8>> {
    read_for_verified(scope, path).map(|(bytes, _)| bytes)
}

fn read_for_verified(
    scope: &Scope<'_>,
    path: &Path,
) -> std::io::Result<(Vec<u8>, Option<SessionId>)> {
    let file = open_transcript(scope, path)?;
    read_opened(scope, path, file, Rollout::Verify)
}

fn invalid(why: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, why)
}

/// Open `path` beneath the transcripts root it lies in, never following a
/// link.
fn open_transcript(scope: &Scope<'_>, path: &Path) -> std::io::Result<File> {
    let root = scope.root_of(path).ok_or_else(|| {
        invalid(String::from(
            "the transcript is outside the configured transcript roots",
        ))
    })?;
    let relative = path
        .strip_prefix(root)
        .map_err(|_| invalid(String::from("the transcript escapes its configured root")))?;
    let parts: Vec<_> = relative.components().collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(invalid(String::from("invalid transcript path")));
    }
    if scope.provider == Provider::Antigravity {
        fs::open_beneath_no_follow(root, &parts)
    } else {
        fs::open_beneath(root, &parts)
    }
}

/// Validate the open `file` and read its bytes, with the verified Codex host
/// identity when the rollout was verified. The owner and write-bit check
/// runs on the handle before any byte is read, for every provider. An
/// Antigravity log is bounded at 64 MiB. A Codex rollout is read through
/// [`read_codex`] and must name the session its own metadata does.
fn read_opened(
    scope: &Scope<'_>,
    path: &Path,
    mut file: File,
    rollout: Rollout,
) -> std::io::Result<(Vec<u8>, Option<SessionId>)> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(invalid(String::from(
            "the transcript is not a regular file",
        )));
    }
    private_to_this_user(&meta).map_err(invalid)?;
    if rollout == Rollout::Header && scope.provider != Provider::Antigravity {
        let mut bytes = Vec::new();
        file.take(64 * 1024).read_to_end(&mut bytes)?;
        return Ok((bytes, None));
    }
    if scope.provider == Provider::ClaudeCode {
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        return Ok((bytes, None));
    }
    if scope.provider == Provider::Antigravity {
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_CHECKED_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_CHECKED_BYTES {
            return Err(invalid(String::from(ANTIGRAVITY_TOO_LARGE)));
        }
        antigravity::parse(&bytes).map_err(invalid)?;
        return Ok((bytes, None));
    }
    let bytes = read_codex(&mut file, meta.len())?;
    if rollout == Rollout::Unparsed {
        return Ok((bytes, None));
    }
    let verified = codex::parse(&bytes).map_err(invalid)?;
    let named = path
        .file_stem()
        .and_then(|text| text.to_str())
        .is_some_and(|text| {
            text.starts_with("rollout-") && text.ends_with(&format!("-{}", verified.session))
        });
    if !named {
        return Err(invalid(String::from(
            "Codex transcript name and host session identity disagree",
        )));
    }
    let session = verified.session;
    Ok((bytes, Some(session)))
}

/// Read an opened Codex rollout from its start. One up to
/// [`MAX_CHECKED_BYTES`] is read whole, as before. A longer one, or one that
/// grew past that during the read, is streamed from its start keeping only
/// the records [`codex::parse`] reads ([`codex::conversation_records`]), so
/// its length bounds neither the memory the read takes nor whether it is
/// read, and a partial final record waits for the next read.
fn read_codex(file: &mut File, len: u64) -> std::io::Result<Vec<u8>> {
    if len <= MAX_CHECKED_BYTES {
        let mut bytes = Vec::new();
        (&mut *file)
            .take(MAX_CHECKED_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= MAX_CHECKED_BYTES {
            return Ok(bytes);
        }
        drop(bytes);
        file.seek(SeekFrom::Start(0))?;
    }
    codex::conversation_records(BufReader::new(file), CODEX_STREAM)
}

/// The session id a directory entry is named for, if its name is a transcript's.
fn named_session(name: &std::ffi::OsStr, provider: Provider) -> Option<SessionId> {
    let stem = name.to_str()?.strip_suffix(".jsonl")?;
    let raw = if provider == Provider::Codex {
        if !stem.starts_with("rollout-") || stem.len() < 36 {
            return None;
        }
        stem.get(stem.len() - 36..)?
    } else {
        stem
    };
    raw.parse::<SessionId>().ok()
}

/// The session id a Codex rollout file is named for, whichever session a hook
/// reported with it. A name is a claim: read the file checked under this id.
#[must_use]
pub fn rollout_session(path: &Path) -> Option<SessionId> {
    named_session(path.file_name()?, Provider::Codex)
}

/// Discover only the provider's expected layout; never follow directory links.
/// Also reports entries named like a transcript that are not regular files, so
/// a caller can tell a refused entry from an absent one. With `only`, another
/// session's entries are neither kept nor compared, so a duplicate id
/// elsewhere in the tree is not an error.
fn discover(
    dir: &Path,
    provider: Provider,
    only: Option<&SessionId>,
    tolerant: bool,
) -> Result<Discovered, DiscoverError> {
    let mut pending = vec![(dir.to_path_buf(), 0usize)];
    let mut found = std::collections::BTreeMap::new();
    let mut refused = std::collections::BTreeSet::new();
    let mut ambiguous = std::collections::BTreeSet::new();
    let mut count = 0usize;
    while let Some((parent, depth)) = pending.pop() {
        let entries = match fs::read_dir(&parent) {
            Ok(dir) => dir,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(DiscoverError::Read {
                    what: parent.display().to_string(),
                    source,
                });
            }
        };
        for entry in entries {
            let entry = entry.map_err(|source| DiscoverError::Read {
                what: parent.display().to_string(),
                source,
            })?;
            count += 1;
            if count > 100_000 {
                return Err(DiscoverError::Refused(String::from(
                    "transcript discovery exceeds 100000 files/directories",
                )));
            }
            let kind = entry.file_type().map_err(|source| DiscoverError::Read {
                what: entry.path().display().to_string(),
                source,
            })?;
            let max_depth = if provider == Provider::Codex { 3 } else { 1 };
            let id = named_session(&entry.file_name(), provider);
            if kind.is_dir() && depth < max_depth {
                pending.push((entry.path(), depth + 1));
            }
            let Some(id) = id else {
                continue;
            };
            if only.is_some_and(|only| only != &id) {
                continue;
            }
            if !kind.is_file() {
                refused.insert((id, entry.path()));
                continue;
            }
            if ambiguous.contains(&id) {
                continue;
            }
            if found.insert(id.clone(), entry.path()).is_some() {
                if !tolerant {
                    return Err(DiscoverError::Refused(String::from(
                        "ambiguous duplicate transcript session id",
                    )));
                }
                found.remove(&id);
                ambiguous.insert(id);
            }
        }
    }
    Ok(Discovered {
        files: found.into_iter().collect(),
        refused: refused.into_iter().collect(),
        ambiguous: ambiguous.into_iter().collect(),
    })
}

/// Discover the active provider's live and archived rollouts without duplicates.
pub fn files_for(scope: &Scope<'_>) -> Result<Vec<(SessionId, PathBuf)>, DiscoverError> {
    Ok(discovered_for(scope)?.files)
}

/// [`files_for`], with the refused entries of every root.
pub fn discovered_for(scope: &Scope<'_>) -> Result<Discovered, DiscoverError> {
    discovered_only(scope, None, false)
}

/// [`discovered_for`] in one walk that reports a session id named twice in
/// `ambiguous` instead of failing the whole listing, so a caller probing many
/// sessions refuses only the ambiguous ones. Any other failure is still the
/// listing's: a cap or a read error applies to every session alike.
pub fn listed_for(scope: &Scope<'_>) -> Result<Discovered, DiscoverError> {
    discovered_only(scope, None, true)
}

fn discovered_only(
    scope: &Scope<'_>,
    only: Option<&SessionId>,
    tolerant: bool,
) -> Result<Discovered, DiscoverError> {
    let mut all = std::collections::BTreeMap::new();
    let mut refused = Vec::new();
    let mut ambiguous = std::collections::BTreeSet::new();
    for root in scope.roots.iter().copied() {
        let found = match scope.provider {
            Provider::Antigravity => antigravity::discover(root, scope, only)?,
            provider @ (Provider::ClaudeCode | Provider::Codex) => {
                discover(root, provider, only, tolerant)?
            }
        };
        ambiguous.extend(found.ambiguous);
        for (id, path) in found.files {
            if ambiguous.contains(&id) {
                continue;
            }
            if all.insert(id.clone(), path).is_some() {
                if !tolerant {
                    return Err(DiscoverError::Refused(String::from(
                        if scope.provider == Provider::Antigravity {
                            "session exists in multiple Antigravity transcript roots"
                        } else {
                            "session exists in both active and archived transcript roots"
                        },
                    )));
                }
                all.remove(&id);
                ambiguous.insert(id);
            }
        }
        refused.extend(found.refused);
    }
    // A duplicate found in a later root also removes what an earlier one kept.
    all.retain(|id, _| !ambiguous.contains(id));
    if scope.provider == Provider::Antigravity {
        for (id, _) in &refused {
            all.remove(id);
        }
    }
    Ok(Discovered {
        files: all.into_iter().collect(),
        refused,
        ambiguous: ambiguous.into_iter().collect(),
    })
}

/// The transcript of `id` among [`files_for`], for a caller that needs only
/// its own transcript. A duplicate id
/// belonging to another session elsewhere in the tree is not an error here;
/// a duplicate of `id` itself still is.
pub fn locate_own(scope: &Scope<'_>, id: &SessionId) -> Result<Option<PathBuf>, DiscoverError> {
    let found = discovered_only(scope, Some(id), false)?;
    let candidates = if scope.provider == Provider::Antigravity && !found.refused.is_empty() {
        found.refused
    } else {
        found.files
    };
    Ok(candidates.into_iter().next().map(|(_, path)| path))
}
