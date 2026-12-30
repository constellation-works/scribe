//! `scribe update`: resolve the release once, bring the executable to it if
//! this install's owner is known, then converge every project in the target
//! directory that `init` recorded in the scribe root, through the new binary.
//! A receipt the root has no record of is reported and never converged.
//!
//! The flow owns the [`Children`] port: the four child processes it needs,
//! in its own values. `child.rs` implements it under supervision; tests pass
//! a substitute (STD-02 R42, STD-03 R19).

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::release::{self, INSTALL_RECEIPT, NPM_PACKAGE, Version};
use super::{BinaryStatus, Channel, Project, ProjectStatus, Unrecorded, UpdateReport};
use crate::Provider;
use crate::app::session::{self, TimerState};
use crate::composition::Context;
use crate::runtime::error::CommandError;

/// The step a new binary leaves to a user of the Orbit plugin: an older
/// plugin can refuse a newer Scribe's answers, and summaries then stop.
const PLUGIN_STEP: &str = concat!(
    "If Orbit writes your summaries, upgrade Scribe's Orbit plugin to this release too. ",
    "From the Orbit workspace that hosts Scribe's routines, copy this release's plugin ",
    "outside every repository, keeping the .orbit-plugin directory name: `",
    "PLUGIN_TMP=\"$(TMPDIR=/tmp mktemp -d)\"; ",
    "if git -C \"$PLUGIN_TMP\" rev-parse --git-dir >/dev/null 2>&1; ",
    "then echo \"$PLUGIN_TMP is inside a repository\" >&2; ",
    "else PLUGIN_SRC=\"$PLUGIN_TMP/.orbit-plugin\"; ",
    "cp -R <checkout>/plugin/.orbit-plugin \"$PLUGIN_SRC\" && ",
    "orbit plugin upgrade scribe \"$PLUGIN_SRC\" --grant fs; fi`. ",
    "scribe status shows whether summaries still work.",
);

/// The most bytes a release document or sidecar may have.
const METADATA_CAP: usize = 1024 * 1024;

/// The most bytes a release binary, and so the running one, may have, as the
/// npm installer allows.
const BINARY_CAP: usize = 256 * 1024 * 1024;

/// Clears the npm wrapper's two download overrides for the one recovery
/// command (`npm/README.md`, "Environment variables"): `SCRIBE_BINARY` would
/// run another binary and `SCRIBE_SKIP_DOWNLOAD=1` would skip the download.
const NPM_RECOVERY_ENV: &str = "env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD";

/// How guidance names a scribe root whose path is not one portable shell
/// word: by where the user selected it, never by printing the path.
const ROOT_BY_REFERENCE: &str = concat!(
    "with --root naming the data directory this update read ",
    "(the --root or SCRIBE_ROOT you gave it, or ~/.scribe if you gave neither)"
);

/// The receipt `init` leaves for each provider, under the project.
const RECEIPTS: [(Provider, &str); 2] = [
    (Provider::ClaudeCode, ".claude/scribe-init.json"),
    (Provider::Codex, ".codex/scribe-init.json"),
];

/// One HTTPS download.
pub(super) struct Fetch<'f> {
    /// The address.
    pub(super) url: &'f str,
    /// Whether it is a GitHub API document, which asks for JSON.
    pub(super) github_api: bool,
    /// The most bytes kept; more ends the download as a failure.
    pub(super) cap: usize,
}

/// Why a child did not do its job.
pub(super) enum ChildError {
    /// The program is not executable on `PATH`.
    Missing(&'static str),
    /// It could not start, failed, timed out or wrote too much: one line.
    Failed(String),
}

impl ChildError {
    /// The failure as the end of a sentence about the step.
    fn said(&self) -> String {
        match self {
            Self::Missing(program) => format!("needs {program}, which is not executable on PATH"),
            Self::Failed(message) => format!("failed: {message}"),
        }
    }
}

/// The children `update` runs: the update flow's port onto other processes.
pub(super) trait Children {
    /// Download `fetch.url` and return its bytes.
    fn fetch(&self, fetch: &Fetch<'_>) -> Result<Vec<u8>, ChildError>;

    /// Run `npm install -g <package>`.
    fn npm_install(&self, archive: &[u8]) -> Result<(), ChildError>;

    /// Run `executable`'s `init` for `provider` in `target`, returning its
    /// JSON report.
    fn init(
        &self,
        executable: &Path,
        provider: Provider,
        target: &Path,
    ) -> Result<Vec<u8>, ChildError>;

    /// Run `executable`'s `summary refresh`, returning its JSON report.
    fn refresh_timer(&self, executable: &Path) -> Result<Vec<u8>, ChildError>;
}

/// What the user asked `update` for.
pub(super) struct Request<'u> {
    pub(super) version: Option<Version>,
    pub(super) check: bool,
    pub(super) target: Option<&'u Path>,
}

/// The executable that runs `update`: the path it ran as and the file it
/// resolves to.
pub(super) struct Executable {
    /// The path it ran as: `init` points hooks at this, so the new binary's
    /// `init` runs as this path too.
    pub(super) invoked: PathBuf,
    /// The file it resolves to: the one replaced.
    pub(super) resolved: PathBuf,
}

impl Executable {
    /// The running executable.
    pub(super) fn current() -> Result<Self, CommandError> {
        let invoked = crate::composition::current_exe()?;
        let resolved =
            scribe_tools::fs::canonicalize(&invoked).map_err(|source| CommandError::Read {
                what: String::from("installed scribe executable"),
                source,
            })?;
        Ok(Self { invoked, resolved })
    }
}

/// What `update` knows about the npm package before it runs npm.
struct Npm<'n> {
    /// The manifest above the running binary.
    manifest: &'n Path,
    /// The running binary's digest, or `None` when it could not be read.
    digest: Option<&'n str>,
}

/// Who installed the running executable, from recorded provenance only
/// (STD-03 R29): never from where it is or what it is called.
enum Owner {
    /// `install.sh` (or an earlier `update`): its receipt beside the binary
    /// holds the binary's digest.
    Installer {
        /// The receipt, rewritten after a replacement.
        receipt: PathBuf,
        /// The digest the receipt and the binary agreed on.
        digest: String,
    },
    /// The npm package: its manifest names it above the binary.
    Npm {
        /// The package manifest, whose version npm must move.
        manifest: PathBuf,
        /// The binary's digest before npm runs, which npm must change.
        digest: Option<String>,
    },
    /// Neither: `make install`, a copy, or a binary changed since.
    Unowned,
}

impl Owner {
    fn channel(&self) -> Channel {
        match self {
            Self::Installer { .. } => Channel::Installer,
            Self::Npm { .. } => Channel::Npm,
            Self::Unowned => Channel::Unowned,
        }
    }
}

/// The receipts found, split by the scribe root's record of the projects
/// `init` set up.
/// Where a suggested `update` command points: the project directory and the
/// scribe root this update read, so following it reaches the same store.
#[derive(Clone, Copy)]
pub(super) struct Place<'p> {
    pub(super) target: &'p Path,
    pub(super) root: &'p Path,
}

/// What the new binary's `init` did in one project, or its `summary refresh`
/// for the job.
struct Converged {
    /// Whether it changed a file.
    changed: bool,
    /// The step left about the timer, when its job could not be loaded.
    timer: Option<String>,
}

struct Found {
    /// The projects `init` recorded: the ones converged.
    projects: Vec<Project>,
    /// The receipts with no record: reported, never converged.
    unrecorded: Vec<Unrecorded>,
    /// Why the record could not be read, when it could not: every receipt
    /// is then unrecorded.
    unreadable: Option<String>,
}

/// Run `update` with `children`. `admit` is called with the release once,
/// before the first change to the executable or the timer's job.
pub(super) fn update(
    ctx: &Context,
    children: &dyn Children,
    executable: &Executable,
    request: Request<'_>,
    signing_pub: impl FnOnce() -> Result<Option<String>, CommandError>,
    admit: impl FnOnce(Version) -> Result<(), cw_base::Error>,
) -> Result<UpdateReport, CommandError> {
    let target = project_dir(ctx, request.target)?;
    let owner = owner(&executable.resolved);
    let running = Version::running();
    // A `latest` resolves once, here, and every later step takes this
    // version (STD-03 R27).
    let release = match request.version {
        Some(version) => version,
        None => newest(children)?,
    };
    // Without `--version`, `update` only moves forward: a newest release
    // older than the running executable is reported, never installed.
    let older = request.version.is_none() && release < running;
    let Found {
        mut projects,
        unrecorded,
        unreadable,
    } = recorded(ctx, receipts(&target));
    let current = release == running;
    let mut report = UpdateReport {
        running: running.to_string(),
        release: release.to_string(),
        channel: owner.channel(),
        executable: executable.resolved.clone(),
        binary: if current {
            BinaryStatus::Current
        } else if older {
            BinaryStatus::Newer
        } else {
            BinaryStatus::Available
        },
        projects: Vec::new(),
        unrecorded: Vec::new(),
        changed: false,
        next: Vec::new(),
    };
    let root = selected_root(ctx);
    let place = Place {
        target: &target,
        root: &root,
    };
    let unrecorded_steps = unrecorded_steps(&unrecorded, unreadable.as_deref(), &root);
    if request.check {
        if older {
            report.next.push(format!(
                "The newest published release, {release}, is older than the running scribe {running}, so scribe update keeps {running}. {}",
                install_older(release, &owner, &executable.resolved, place)
            ));
        } else if !current {
            report.next.push(match &owner {
                Owner::Npm { .. } => format!(
                    "Run scribe update to install {release}. It verifies the signed package before running {}.",
                    npm_command(release)
                ),
                Owner::Installer { .. } => format!("Run scribe update to install {release}."),
                Owner::Unowned => format!(
                    "Neither install.sh nor npm installed {}, so scribe update does not replace it. {}",
                    executable.resolved.display(),
                    by_hand(release, &executable.resolved, place)
                ),
            });
        }
        report
            .next
            .extend(project_steps(&projects, &unrecorded, &target, true));
        report.next.extend(unrecorded_steps);
        report.projects = projects;
        report.unrecorded = unrecorded;
        return Ok(report);
    }
    if older {
        return Err(CommandError::Update {
            code: "update_downgrade_refused",
            message: format!(
                "the newest published release, {release}, is older than the running scribe {running}, so scribe update does not install it; nothing changed. {}",
                install_older(release, &owner, &executable.resolved, place)
            ),
        });
    }
    let timer_admit = if !current {
        report.binary = match &owner {
            Owner::Installer { receipt, digest } => {
                let signing_pub = signing_pub()?;
                let binary = download(
                    children,
                    release,
                    &executable.resolved,
                    place,
                    signing_pub.as_deref(),
                )?;
                admit(release)?;
                replace(
                    &executable.resolved,
                    receipt,
                    digest,
                    &binary,
                    release,
                    place,
                )?;
                BinaryStatus::Replaced
            }
            Owner::Npm { manifest, digest } => {
                let archive = verified_asset(
                    children,
                    release,
                    &format!("npm-{release}.tgz"),
                    signing_pub()?.as_deref(),
                )?;
                admit(release)?;
                npm_upgrade(
                    children,
                    &archive,
                    &executable.resolved,
                    Npm {
                        manifest,
                        digest: digest.as_deref(),
                    },
                    release,
                    place,
                )?;
                BinaryStatus::Upgraded
            }
            Owner::Unowned => {
                return Err(CommandError::Update {
                    code: "binary_unowned",
                    message: format!(
                        "neither install.sh nor npm installed {}, so scribe update does not replace it with {release}; nothing changed. {}",
                        executable.resolved.display(),
                        by_hand(release, &executable.resolved, place)
                    ),
                });
            }
        };
        report.changed = true;
        report.next.push(String::from(PLUGIN_STEP));
        None
    } else {
        Some(admit)
    };
    // The first `init` of the new binary brings the timer's job up to it
    // (worker design §2). With no project no `init` runs.
    if projects.is_empty() {
        // Once the executable has been replaced, this process is the old
        // binary: its own path may name a deleted file and its job may be
        // the old one, so only the new binary writes the job (STD-03 R26).
        match timer_admit {
            None => match refresh_by_new_binary(children, &executable.invoked, &root) {
                Ok(refreshed) => {
                    report.changed |= refreshed.changed;
                    report.next.extend(refreshed.timer);
                }
                Err(step) => {
                    if TimerState::read(ctx).state == "installed" {
                        report.next.push(step);
                    }
                }
            },
            Some(admit) => {
                if let Some(plan) = session::refresh_timer_plan(ctx) {
                    // Migrate the old worker invocation. Refresh only touches an
                    // existing job for this store, after audit admission succeeds.
                    admit(release)?;
                    let timer = plan.carry_out(ctx);
                    report.changed = true;
                    report
                        .next
                        .extend(timer_step(&serde_json::json!({"timer": timer})));
                }
            }
        }
    }
    for project in &mut projects {
        let converged = converge(children, &executable.invoked, project, &root)?;
        project.status = if converged.changed {
            ProjectStatus::Updated
        } else {
            ProjectStatus::Unchanged
        };
        report.changed |= converged.changed;
        report.next.extend(converged.timer);
    }
    report
        .next
        .extend(project_steps(&projects, &unrecorded, &target, false));
    report.next.extend(unrecorded_steps);
    report.projects = projects;
    report.unrecorded = unrecorded;
    Ok(report)
}

/// Read the provenance of `executable`. Anything unreadable or ambiguous is
/// unowned.
fn owner(executable: &Path) -> Owner {
    if let Some(manifest) = release::npm_manifest(executable)
        && scribe_tools::fs::read_no_follow(&manifest, METADATA_CAP as u64)
            .is_ok_and(|document| release::is_npm_package(&document))
    {
        return Owner::Npm {
            manifest,
            digest: digest_of(executable),
        };
    }
    let Some(receipt) = executable.parent().map(|dir| dir.join(INSTALL_RECEIPT)) else {
        return Owner::Unowned;
    };
    let recorded = scribe_tools::fs::read_no_follow(&receipt, 1024)
        .ok()
        .and_then(|bytes| release::parse_checksum(&bytes).ok());
    match (recorded, digest_of(executable)) {
        (Some(recorded), Some(actual)) if recorded == actual => Owner::Installer {
            receipt,
            digest: actual,
        },
        _ => Owner::Unowned,
    }
}

/// The SHA-256 of the regular file at `path`, or `None` when it cannot be
/// read without following a link.
fn digest_of(path: &Path) -> Option<String> {
    scribe_tools::fs::read_no_follow(path, BINARY_CAP as u64)
        .ok()
        .map(|bytes| scribe_store::digest::bytes_sha256(&bytes))
}

/// The project directory: `--target`, or the working directory, resolved.
fn project_dir(ctx: &Context, target: Option<&Path>) -> Result<PathBuf, CommandError> {
    let dir = match target {
        Some(dir) => dir.to_path_buf(),
        None => ctx.cwd().ok_or_else(|| {
            CommandError::Usage(String::from(
                "the working directory cannot be read; pass --target <dir>",
            ))
        })?,
    };
    let resolved = scribe_tools::fs::canonicalize(&dir).map_err(|source| CommandError::Read {
        what: format!("project directory {}", dir.display()),
        source,
    })?;
    if !scribe_tools::fs::metadata(&resolved).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(CommandError::Usage(format!(
            "{} is not a directory; pass --target <dir>",
            dir.display()
        )));
    }
    Ok(resolved)
}

/// The providers whose `init` receipt is a regular file in `dir`.
fn receipts(dir: &Path) -> Vec<Project> {
    RECEIPTS
        .iter()
        .filter(|(_, receipt)| {
            scribe_tools::fs::symlink_metadata(dir.join(receipt))
                .is_ok_and(|metadata| metadata.file_type().is_file())
        })
        .map(|&(provider, _)| Project {
            provider,
            target: dir.to_path_buf(),
            status: ProjectStatus::Found,
        })
        .collect()
}

/// Keep the `found` receipts whose project `init` recorded in the scribe
/// root (STD-05 R1): a receipt is a file in the directory, and only the
/// root's own record shows that this user ran `init` there. A record that
/// cannot be read converges nothing, and the binary still updates.
fn recorded(ctx: &Context, found: Vec<Project>) -> Found {
    let targets = ctx.store().read().init_targets();
    let known: Result<Vec<bool>, _> = found
        .iter()
        .map(|project| targets.contains(project.provider, &project.target))
        .collect();
    let (known, unreadable) = match known {
        Ok(known) => (known, None),
        Err(error) => (vec![false; found.len()], Some(error.to_string())),
    };
    let mut sorted = Found {
        projects: Vec::new(),
        unrecorded: Vec::new(),
        unreadable,
    };
    for (project, known) in found.into_iter().zip(known) {
        if known {
            sorted.projects.push(project);
        } else {
            sorted.unrecorded.push(Unrecorded {
                provider: project.provider,
                target: project.target,
            });
        }
    }
    sorted
}

/// The newest published release, from the GitHub API.
fn newest(children: &dyn Children) -> Result<Version, CommandError> {
    let url = release::latest_url();
    let fallback = "pass --version <X.Y.Z> with a tag from \
        https://github.com/constellation-works/scribe/releases";
    let document = children
        .fetch(&Fetch {
            url: &url,
            github_api: true,
            cap: METADATA_CAP,
        })
        .map_err(|error| {
            failed(format!(
                "the newest-release lookup {}; {fallback}",
                error.said()
            ))
        })?;
    release::parse_latest(&document).map_err(|message| failed(format!("{message}; {fallback}")))
}

/// Download `release` for this platform, verify the signed checksum list
/// against `signing_pub` before trusting any digest in it, then verify the
/// binary against that list.
fn download(
    children: &dyn Children,
    release: Version,
    executable: &Path,
    place: Place<'_>,
    signing_pub: Option<&str>,
) -> Result<Vec<u8>, CommandError> {
    let platform = release::target().ok_or_else(|| {
        failed(String::from(
            "no scribe release is published for this platform; build from a checkout with make install",
        ))
    })?;
    verified_asset(children, release, platform, signing_pub).map_err(|mut error| {
        if let CommandError::Update {
            code: "update_failed",
            message,
        } = &mut error
        {
            message.push(' ');
            message.push_str(&by_hand(release, executable, place));
        }
        error
    })
}

/// Verify the exact named asset before handing its bytes to an installer.
fn verified_asset(
    children: &dyn Children,
    release: Version,
    platform: &str,
    signing_pub: Option<&str>,
) -> Result<Vec<u8>, CommandError> {
    let (binary_url, _sidecar_url) = release::asset_urls(release, platform);
    let (checksums_url, signature_url) = release::checksums_urls(release);
    let fetch = |url: &str, cap| {
        children
            .fetch(&Fetch {
                url,
                github_api: false,
                cap,
            })
            .map_err(|error| {
                failed(format!(
                    "the download of {url} {}; nothing was replaced.",
                    error.said()
                ))
            })
    };
    let manifest = fetch(&checksums_url, METADATA_CAP)?;
    let signature = fetch(&signature_url, METADATA_CAP)?;
    let verified = match signing_pub {
        Some(public_key_pem) => {
            release::verify_checksum_signature_with_key(&manifest, &signature, public_key_pem)
        }
        None => release::verify_checksum_signature(&manifest, &signature),
    };
    verified.map_err(|message| CommandError::Update {
        code: "checksum_signature_mismatch",
        message: format!("{message}; nothing was replaced"),
    })?;
    let tag = format!("# scribe-release {}", release.tag());
    let mut identities = manifest
        .split(|&byte| byte == b'\n')
        .filter(|line| line.starts_with(b"# scribe-release "));
    if identities.next() != Some(tag.as_bytes()) || identities.next().is_some() {
        return Err(failed(String::from(
            "signed release tag mismatch or missing tag in an older list. Nothing was replaced.",
        )));
    }
    let asset = format!("scribe-{platform}");
    let expected = release::checksum_for_asset(&manifest, &asset).map_err(failed)?;
    let binary = fetch(&binary_url, BINARY_CAP)?;
    if scribe_store::digest::bytes_sha256(&binary) != expected {
        return Err(CommandError::Update {
            code: "checksum_mismatch",
            message: format!(
                "scribe-{platform} {} does not match its published SHA-256; nothing was replaced",
                release.tag()
            ),
        });
    }
    Ok(binary)
}

/// Replace `executable` with the verified `binary`, then record its digest
/// in `receipt`, so the next `update` knows it wrote it. The executable is
/// hashed again first: one that changed while the release downloaded is no
/// longer the one the receipt recorded, so it is reported, not overwritten.
/// When the receipt cannot be rewritten after the binary was, the two
/// disagree and the next `update` reports the binary as unowned, with the
/// `install.sh` commands that record both again.
fn replace(
    executable: &Path,
    receipt: &Path,
    digest: &str,
    binary: &[u8],
    release: Version,
    place: Place<'_>,
) -> Result<(), CommandError> {
    replace_after_check(executable, receipt, digest, binary, release, place, || {})
}

/// Take the preceding generation's parent lock. Only an absent lock whose
/// creation is denied, by permission or by a read-only filesystem, may be
/// skipped; an existing lock that cannot be opened, is contended or is unsafe
/// is refused.
pub(super) fn take_legacy_lock(
    legacy_path: &Path,
    acquire: impl FnOnce(&Path) -> Result<cw_fs::Lock, cw_fs::Error>,
) -> Result<Option<cw_fs::Lock>, CommandError> {
    match acquire(legacy_path) {
        Ok(lock) => Ok(Some(lock)),
        Err(cw_fs::Error::Io { ref source, .. })
            if matches!(
                source.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
            ) && scribe_tools::fs::symlink_metadata(legacy_path)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(error) => Err(failed(format!(
            "could not lock installation: {}",
            scribe_store::Error::from(error)
        ))),
    }
}

/// The callback marks the checked point for deterministic concurrency tests.
pub(super) fn replace_after_check(
    executable: &Path,
    receipt: &Path,
    digest: &str,
    binary: &[u8],
    release: Version,
    place: Place<'_>,
    checked: impl FnOnce(),
) -> Result<(), CommandError> {
    let install_dir = receipt.parent().unwrap_or_else(|| Path::new("."));
    let lock_path = install_dir.join(".scribe-install.lock");
    let legacy_path = install_dir
        .parent()
        .unwrap_or(install_dir)
        .join(".scribe-install.lock");
    // Take the old lock first to serialize this writer with either prior
    // generation.
    let _legacy_lock = if legacy_path == lock_path {
        None
    } else {
        take_legacy_lock(&legacy_path, |path| {
            cw_fs::Lock::acquire(path, "scribe update", Duration::from_secs(10))
        })?
    };
    let _lock = cw_fs::Lock::acquire(&lock_path, "scribe update", Duration::from_secs(10))
        .map_err(|error| {
            let error = scribe_store::Error::from(error);
            failed(format!("could not lock installation: {error}"))
        })?;
    let recorded = scribe_tools::fs::read_no_follow(receipt, 1024)
        .ok()
        .and_then(|bytes| release::parse_checksum(&bytes).ok());
    if digest_of(executable).as_deref() != Some(digest) || recorded.as_deref() != Some(digest) {
        return Err(CommandError::Update {
            code: "binary_unowned",
            message: format!(
                "{} changed while {release} downloaded, so it no longer matches its install receipt and scribe update does not replace it; nothing changed. {}",
                executable.display(),
                by_hand(release, executable, place)
            ),
        });
    }
    checked();
    scribe_tools::fs::replace_file(executable, binary, 0o755).map_err(|source| {
        failed(format!(
            "the verified release could not replace {}: {source}",
            executable.display()
        ))
    })?;
    let digest = format!("{}\n", scribe_store::digest::bytes_sha256(binary));
    scribe_tools::fs::replace_file(receipt, digest.as_bytes(), 0o644).map_err(|source| {
        failed(format!(
            "{} was replaced, but its install receipt {} was not: {source}; reinstall with install.sh",
            executable.display(),
            receipt.display()
        ))
    })
}

/// `path` as one portable POSIX shell word when it is valid UTF-8 and free of
/// the characters the output sink escapes (controls, line and paragraph
/// separators, bidirectional marks): as is when it holds only characters a
/// shell never splits or expands, or in POSIX single quotes otherwise, with
/// each `'` closed, escaped and reopened. Returns `None` for any other path, so
/// callers fall back to non-runnable guidance instead of emitting
/// shell-specific quoting such as ANSI-C `$'...'`.
pub(super) fn shell_word(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    if text.chars().any(scribe_tools::text::output_escapes) {
        return None;
    }
    Some(scribe_tools::text::shell_word(text))
}

/// How to install an older `release` the user did not name: an owned binary
/// reruns `update` with that `--version` for the same project, and an unowned
/// one is installed by hand, as for any release.
fn install_older(release: Version, owner: &Owner, executable: &Path, place: Place<'_>) -> String {
    match owner {
        Owner::Unowned => format!(
            "Neither install.sh nor npm installed {}, so scribe update does not replace it. {}",
            executable.display(),
            by_hand(release, executable, place)
        ),
        Owner::Npm { .. } | Owner::Installer { .. } => {
            let step = rerun_update_step(release, place);
            if step.starts_with('`') {
                format!("To install {release} anyway, run {step}.")
            } else {
                format!("To install {release} anyway, {step}.")
            }
        }
    }
}

/// The follow-up `scribe update` step for `place`, against the scribe root
/// this update read: a copy-pasteable command when both paths quote
/// portably in POSIX `sh`, directory-relative when only the root does, and
/// otherwise guidance that refers to the root instead of printing it.
fn rerun_update_step(release: Version, place: Place<'_>) -> String {
    match (shell_word(place.root), shell_word(place.target)) {
        (Some(root_word), Some(target_word)) => code_span(&format!(
            "scribe --root {root_word} update --version {release} --target {target_word}"
        )),
        (Some(root_word), None) => format!(
            "change to the project directory and run {}",
            code_span(&format!(
                "scribe --root {root_word} update --version {release} --target ."
            ))
        ),
        (None, _) => format!(
            "change to the project directory and run `scribe update --version {release} --target .` {ROOT_BY_REFERENCE}"
        ),
    }
}

/// Wrap a rendered shell command in backticks, choosing a longer fence when the
/// command itself contains a backtick so the span stays intact.
fn code_span(command: &str) -> String {
    if !command.contains('`') {
        return format!("`{command}`");
    }
    let mut longest = 0_usize;
    let mut current = 0_usize;
    for byte in command.bytes() {
        if byte == b'`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    let fence = "`".repeat(longest + 1);
    format!("{fence} {command} {fence}")
}

/// The command that upgrades the npm package to `release`.
fn npm_command(release: Version) -> String {
    format!("npm install -g --offline ./scribe-npm-{release}.tgz")
}

pub(super) fn non_utf8_npm_recovery(
    package_dir: &Path,
    place: Place<'_>,
    release: Version,
) -> Option<CommandError> {
    if package_dir.to_str().is_some()
        && place.target.to_str().is_some()
        && place.root.to_str().is_some()
    {
        return None;
    }
    let command = npm_command(release);
    let follow_up = match shell_word(place.root) {
        Some(root_word) => format!(
            "then run {} with that same install directory",
            code_span(&format!(
                "<absolute-UTF-8-directory>/scribe --root {root_word} update --version {release} --target ."
            ))
        ),
        None => format!(
            "then run `<absolute-UTF-8-directory>/scribe update --version {release} --target .` with that same install directory, {ROOT_BY_REFERENCE}"
        ),
    };
    Some(CommandError::Update {
        code: "npm_binary_missing",
        message: format!(
            "`{command}` upgraded the npm package, but its native binary is missing because postinstall did not run; no projects were converged. The package, project or data directory path is not UTF-8, so the Node shim cannot reliably recover it. To recover without passing those paths through Node, download install.sh, scribe-checksums.txt and its .sig from https://github.com/constellation-works/scribe/releases/tag/{tag}, verify the list signature with an independently trusted release-signing.pub, require exactly one signed tag matching {tag}, and match the installer SHA-256 to its signed entry (stop on failure), and run `SCRIBE_INSTALL_DIR=<absolute-UTF-8-directory> sh install.sh {tag}` with a directory you choose. In your shell, change to the original project directory using its native path (for example, shell completion), {follow_up}. This installs a separate native binary and updates the project hooks to use it; the original npm package still needs repair or removal.",
            tag = release.tag()
        ),
    })
}

/// Upgrade the npm package to `release`, then check that npm upgraded this
/// package: its manifest names `release` and its binary changed. An `npm` on
/// `PATH` from another Node, or a project-local or `npx` copy running scribe,
/// installs into another prefix and leaves this one as it was; that is
/// reported with the command, and nothing converges through the old binary.
/// An npm that upgraded the package but skipped its postinstall leaves no
/// binary at all; that is reported with the way to download it.
fn npm_upgrade(
    children: &dyn Children,
    archive: &[u8],
    executable: &Path,
    package: Npm<'_>,
    release: Version,
    place: Place<'_>,
) -> Result<(), CommandError> {
    let target = place.target;
    let command = npm_command(release);
    let then = rerun_update_step(release, place);
    children.npm_install(archive).map_err(|error| match error {
        ChildError::Missing(_) => CommandError::Update {
            code: "npm_required",
            message: format!(
                "npm owns {}, and npm is not executable on PATH. Restore npm and retry the update. For manual installation, verify the signed release archive as documented before running `{command}`, then {then}",
                executable.display()
            ),
        },
        ChildError::Failed(_) => failed(format!(
            "`{command}` {}; repair npm and retry the update, then {then}",
            error.said()
        )),
    })?;
    let installed = scribe_tools::fs::read_no_follow(package.manifest, METADATA_CAP as u64)
        .ok()
        .and_then(|document| release::npm_version(&document));
    let after = digest_of(executable);
    if installed == Some(release) && after.is_none() {
        if !scribe_tools::fs::symlink_metadata(executable)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        {
            return Err(CommandError::Update {
                code: "npm_binary_unusable",
                message: format!(
                    "`{command}` upgraded the package to {release}, but the native binary at {} cannot be read as a regular file and is unusable; no projects were converged. Repair or reinstall the npm package, then {then}",
                    executable.display()
                ),
            });
        }
        // npm replaced the package but its postinstall did not run (npm 12
        // blocks install scripts by default, and `--ignore-scripts` skips
        // them), so there is no native binary yet. The package's own
        // `scribe` command downloads and verifies it on first run.
        // The shim is named by path: a bare `scribe` may be another install
        // earlier on PATH, which has no way to download this package's binary.
        // The shim honors two documented overrides that would defeat the
        // recovery when the caller's shell sets them: `SCRIBE_BINARY` runs
        // another binary, and `SCRIBE_SKIP_DOWNLOAD=1` makes the installer
        // write nothing. `env -u` clears both for this one command only.
        let package_dir = package.manifest.parent().unwrap_or(package.manifest);
        if let Some(error) = non_utf8_npm_recovery(package_dir, place, release) {
            return Err(error);
        }
        let (via_shim_step, then_step) = match (
            shell_word(place.root),
            shell_word(&package_dir.join("bin").join("scribe.js")),
            shell_word(executable),
            shell_word(target),
        ) {
            (Some(root_word), Some(shim), Some(exe_word), Some(target_word)) => (
                format!(
                    "Run {}",
                    code_span(&format!(
                        "{NPM_RECOVERY_ENV} node {shim} --root {root_word} update --version {release} --target {target_word}"
                    ))
                ),
                code_span(&format!(
                    "{exe_word} --root {root_word} update --version {release} --target {target_word}"
                )),
            ),
            (Some(root_word), _, _, _) => (
                format!(
                    "Change to the project directory and run {}",
                    code_span(&format!(
                        "{NPM_RECOVERY_ENV} node <package-dir>/bin/scribe.js --root {root_word} update --version {release} --target ."
                    ))
                ),
                format!(
                    "change to the project directory and run {}",
                    code_span(&format!(
                        "<scribe-binary> --root {root_word} update --version {release} --target ."
                    ))
                ),
            ),
            (None, _, _, _) => (
                format!(
                    "Change to the project directory and run `{NPM_RECOVERY_ENV} node <package-dir>/bin/scribe.js update --version {release} --target .` {ROOT_BY_REFERENCE}"
                ),
                format!(
                    "change to the project directory and run `<scribe-binary> update --version {release} --target .` {ROOT_BY_REFERENCE}"
                ),
            ),
        };
        return Err(CommandError::Update {
            code: "npm_binary_missing",
            message: format!(
                "`{command}` upgraded the package at {} to {release}, but npm did not run its postinstall (npm 12 blocks install scripts unless approved, and `ignore-scripts` skips them), so there is no native binary at {} and no project hook can run it yet. {via_shim_step}: this package's own `scribe` command downloads and verifies the binary on its first run, then converges the projects, and npm's script policy stays as it is; the `env -u` prefix clears the wrapper's `SCRIBE_BINARY` and `SCRIBE_SKIP_DOWNLOAD` for this command only, since a nonempty `SCRIBE_BINARY` would otherwise run another binary and `SCRIBE_SKIP_DOWNLOAD=1` would otherwise skip the download. Approve the postinstall instead only when `npm config get ignore-scripts` prints `false`: while `ignore-scripts` is set, npm overrides `allow-scripts` and the approval runs nothing, without a warning. Verify the signed {NPM_PACKAGE} release archive as documented, then from its directory run `npm install -g --offline --allow-scripts=\"$PWD/scribe-npm-{release}.tgz\" ./scribe-npm-{release}.tgz`, then {then_step}",
                package_dir.display(),
                executable.display()
            ),
        });
    }
    if installed != Some(release) || after.is_none() || after.as_deref() == package.digest {
        return Err(CommandError::Update {
            code: "npm_not_upgraded",
            message: format!(
                "`{command}` ran, but the package at {} was not upgraded to {release}: the npm on PATH installs into another prefix (another Node version, or a project-local or npx copy of scribe ran). Verify the signed {NPM_PACKAGE} release archive as documented, then from its directory run `{command}` with the npm of the Node that installed {}, then {then}",
                package
                    .manifest
                    .parent()
                    .unwrap_or(package.manifest)
                    .display(),
                executable.display()
            ),
        });
    }
    Ok(())
}

/// Run the new binary's `init` for `project`, and report whether it changed
/// a file and what it could not do about the timer. Its own refusals (a
/// user edit, a missing runtime) end `update` with init's message and the
/// command to rerun, against `root`, the scribe root the child was given.
fn converge(
    children: &dyn Children,
    executable: &Path,
    project: &Project,
    root: &Path,
) -> Result<Converged, CommandError> {
    let provider = project.provider;
    let root_word = shell_word(root);
    let command = match (
        shell_word(executable),
        root_word.as_deref(),
        shell_word(&project.target),
    ) {
        (Some(exe_word), Some(root_word), Some(target_word)) => Some(code_span(&format!(
            "{exe_word} --root {root_word} --provider {provider} init --target {target_word}"
        ))),
        _ => None,
    };
    let rerun = match root_word.as_deref() {
        Some(root_word) => format!(
            "rerun {} (or {}) with the updated binary",
            code_span(&format!(
                "scribe --root {root_word} --provider {provider} init --target ."
            )),
            code_span(&format!("scribe --root {root_word} update"))
        ),
        None => format!(
            "rerun `scribe --provider {provider} init --target .` (or `scribe update`) with the updated binary, {ROOT_BY_REFERENCE}"
        ),
    };
    let stdout = children
        .init(executable, project.provider, &project.target)
        .map_err(|error| match &command {
            Some(command) => failed(format!(
                "{command} {}; resolve it, then rerun it or scribe update with the same --root",
                error.said()
            )),
            None => failed(format!(
                "{provider} init for the target project {}; resolve it, then change to the project directory and {rerun}",
                error.said(),
            )),
        })?;
    let report: serde_json::Value =
        serde_json::from_slice(&stdout).map_err(|_| match &command {
            Some(command) => failed(format!("{command} did not print its JSON report")),
            None => failed(format!(
                "{} init for the target project did not print its JSON report",
                project.provider
            )),
        })?;
    let changed = report
        .get("changed")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| match &command {
            Some(command) => failed(format!("{command} printed no `changed` in its report")),
            None => failed(format!(
                "{} init for the target project printed no `changed` in its report",
                project.provider
            )),
        })?;
    Ok(Converged {
        changed,
        timer: timer_step(&report),
    })
}

/// Have the new binary at `executable` write its own job where the one
/// installed for this store differs, and say what became of it. An error is
/// the step left to the user when it did not say: an older release has no
/// `summary refresh`. Its `status` names the commands it does have.
fn refresh_by_new_binary(
    children: &dyn Children,
    executable: &Path,
    root: &Path,
) -> Result<Converged, String> {
    let status = match (shell_word(executable), shell_word(root)) {
        (Some(exe_word), Some(root_word)) => {
            code_span(&format!("{exe_word} --root {root_word} status"))
        }
        _ => format!("`scribe status` {ROOT_BY_REFERENCE}"),
    };
    let step = |said: String| {
        format!(
            "No project was converged, and the installed scribe did not refresh the timer's \
             job: it {said}. Run {status}. Where it reports timer_missing, run the step it names."
        )
    };
    let stdout = children
        .refresh_timer(executable)
        .map_err(|error| step(error.said()))?;
    let report: serde_json::Value = serde_json::from_slice(&stdout)
        .map_err(|_| step(String::from("did not print its JSON report")))?;
    let changed = report
        .get("changed")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| step(String::from("printed no `changed` in its report")))?;
    Ok(Converged {
        changed,
        timer: timer_step(&report),
    })
}

/// The step an `init` or `summary refresh` report leaves about the timer:
/// none unless the new binary tried to load its job again and could not,
/// which its report says with a code. The words are the new binary's own,
/// on one line.
fn timer_step(report: &serde_json::Value) -> Option<String> {
    let timer = report.get("timer")?;
    timer.get("code")?.as_str()?;
    let said = |name| {
        timer
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    };
    let line = format!(
        "The timer of `scribe summary run` could not be loaded again, so no timer runs: {}; {}",
        said("detail"),
        said("fix")
    );
    Some(line.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The commands that install `release` over `executable` by hand, for when
/// `update` cannot or may not: the checksum installer into its directory,
/// then `update` to converge.
fn by_hand(release: Version, executable: &Path, place: Place<'_>) -> String {
    let dir = executable
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .and_then(shell_word)
        .unwrap_or_else(|| String::from("<dir>"));
    let tag = release.tag();
    let install = code_span(&format!("SCRIBE_INSTALL_DIR={dir} sh install.sh {tag}"));
    let rerun = rerun_update_step(release, place);
    format!(
        "To install it by hand, download install.sh, scribe-checksums.txt and its .sig from https://github.com/constellation-works/scribe/releases/tag/{tag}, verify the list signature with an independently trusted release-signing.pub, require exactly one signed tag matching {tag}, and match the installer SHA-256 to its signed entry (stop on failure) and run {install}, then {rerun}."
    )
}

/// What is left to do for the projects: nothing found, or the restart and
/// hook review a changed scaffold needs.
fn project_steps(
    projects: &[Project],
    unrecorded: &[Unrecorded],
    dir: &Path,
    check: bool,
) -> Vec<String> {
    if projects.is_empty() {
        if !unrecorded.is_empty() {
            return Vec::new();
        }
        return vec![format!(
            "No scribe init receipt in {}; pass --target <dir> for each initialized project.",
            dir.display()
        )];
    }
    if check {
        return Vec::new();
    }
    let mut steps = Vec::new();
    for project in projects {
        if project.status != ProjectStatus::Updated {
            continue;
        }
        steps.push(match project.provider {
            Provider::Codex => format!(
                "Restart or resume Codex in {} and review its scribe hooks in Settings > Hooks (desktop) or /hooks (CLI).",
                dir.display()
            ),
            Provider::ClaudeCode | Provider::Antigravity => format!(
                "Restart Claude Code in {} and review its hooks.",
                dir.display()
            ),
        });
    }
    steps
}

/// What is left to do for the receipts the scribe root has no record of:
/// the `init` that records each in `root`, for a project the user set up,
/// and why none was converged when the record could not be read.
fn unrecorded_steps(
    unrecorded: &[Unrecorded],
    unreadable: Option<&str>,
    root: &Path,
) -> Vec<String> {
    let mut steps = Vec::new();
    if let Some(error) = unreadable
        && !unrecorded.is_empty()
    {
        steps.push(format!(
            "The scribe root's record of the projects scribe init set up could not be read ({error}), so no project was converged."
        ));
    }
    for project in unrecorded {
        steps.push(format!(
            "{} holds a {} scribe init receipt that this scribe root has no record of, so scribe update left the project as it is. If you set scribe up in that project, {}; otherwise leave it.",
            project.target.display(),
            project.provider,
            adopt_step(project, root)
        ));
    }
    steps
}

/// The `init` that records `project` in the scribe root `root`, the one
/// this update read, so the record lands in the store that reported it
/// unrecorded (STD-05 R1): a copyable command when both paths quote
/// portably, directory-relative when only the root does, and otherwise
/// guidance that refers to the root instead of printing it.
fn adopt_step(project: &Unrecorded, root: &Path) -> String {
    let provider = project.provider;
    match (shell_word(root), shell_word(&project.target)) {
        (Some(root_word), Some(target_word)) => format!(
            "run {} once to record it",
            code_span(&format!(
                "scribe --root {root_word} --provider {provider} init --target {target_word}"
            ))
        ),
        (Some(root_word), None) => format!(
            "change to the project directory and run {} once to record it",
            code_span(&format!(
                "scribe --root {root_word} --provider {provider} init --target ."
            ))
        ),
        (None, _) => format!(
            "change to the project directory and run `scribe --provider {provider} init --target .` once {ROOT_BY_REFERENCE}, to record it there"
        ),
    }
}

/// The scribe root this update read, made absolute so the advice names it
/// from any directory: a relative `--root` or `SCRIBE_ROOT` is joined to the
/// working directory, where the `init` children resolve it too, and kept as
/// given when that cannot be read.
fn selected_root(ctx: &Context) -> PathBuf {
    let root = ctx.root();
    if root.is_absolute() {
        return root.to_path_buf();
    }
    ctx.cwd()
        .map_or_else(|| root.to_path_buf(), |cwd| cwd.join(root))
}

/// An update step that failed, under the one code scripts branch on.
fn failed(message: String) -> CommandError {
    CommandError::Update {
        code: "update_failed",
        message,
    }
}
