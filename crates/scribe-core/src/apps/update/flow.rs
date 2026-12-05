//! `scribe update`: resolve the release, bring the executable to it, then
//! converge every project `init` scaffolded in the target directory.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::child::{self, BASE_ENV, NETWORK_ENV, NPM_ENV};
use super::release::{self, NPM_PACKAGE, Version};
use super::{BinaryStatus, Channel, Project, ProjectStatus, UpdateReport};
use crate::Provider;
use crate::composition::Context;
use crate::runtime::errors::CommandError;

/// How long the newest-release lookup and a sidecar download may take.
const METADATA_DEADLINE: Duration = Duration::from_secs(120);

/// How long a binary download or `npm install -g` may take.
const INSTALL_DEADLINE: Duration = Duration::from_secs(600);

/// How long one project's `init` may take.
const INIT_DEADLINE: Duration = Duration::from_secs(180);

/// The most bytes a release document or sidecar may have.
const METADATA_CAP: usize = 1024 * 1024;

/// The most bytes a release binary may have, as the npm installer allows.
const BINARY_CAP: usize = 256 * 1024 * 1024;

/// The most bytes `npm` or `init` may write to stdout.
const CHILD_STDOUT_CAP: usize = 4 * 1024 * 1024;

/// The flags every download runs with: no `.curlrc`, a failure on an HTTP
/// error, HTTPS on every hop, and a few retries, as `install.sh` downloads.
const CURL_FLAGS: &[&str] = &[
    "--disable",
    "--fail",
    "--silent",
    "--show-error",
    "--location",
    "--retry",
    "3",
    "--proto",
    "=https",
    "--proto-redir",
    "=https",
];

/// The receipt `init` leaves for each provider, under the project.
const RECEIPTS: [(Provider, &str); 2] = [
    (Provider::ClaudeCode, ".claude/scribe-init.json"),
    (Provider::Codex, ".codex/scribe-init.json"),
];

/// What the user asked `update` for.
pub(super) struct Request<'u> {
    pub(super) version: Option<Version>,
    pub(super) check: bool,
    pub(super) target: Option<&'u Path>,
}

/// Run `update`. `admit` is called with the release once, before the first
/// change to the executable.
pub(super) fn update(
    ctx: &Context,
    request: Request<'_>,
    admit: impl FnOnce(Version) -> Result<(), cw_base::Error>,
) -> Result<UpdateReport, CommandError> {
    // `init` points hooks at the path the executable ran as, so the new
    // binary's `init` runs as that path too; the file replaced is the one it
    // resolves to.
    let invoked = crate::composition::current_exe()?;
    let executable =
        scribe_tools::fs::canonicalize(&invoked).map_err(|source| CommandError::Read {
            what: String::from("installed scribe executable"),
            source,
        })?;
    let channel = if release::npm_owned(&executable) {
        Channel::Npm
    } else {
        Channel::Standalone
    };
    let target = project_dir(ctx, request.target)?;
    let running = Version::running();
    let release = match request.version {
        Some(version) => version,
        None => newest(ctx)?,
    };
    let mut projects = receipts(&target);
    let current = release == running;
    let mut report = UpdateReport {
        running: running.to_string(),
        release: release.to_string(),
        channel,
        executable,
        binary: if current {
            BinaryStatus::Current
        } else {
            BinaryStatus::Available
        },
        projects: Vec::new(),
        changed: false,
        next: Vec::new(),
    };
    if request.check {
        if !current {
            report.next.push(match channel {
                Channel::Standalone => format!("Run scribe update to install {release}."),
                Channel::Npm => format!(
                    "Run scribe update to install {release}; it runs {}.",
                    npm_command(release)
                ),
            });
        }
        report.next.extend(project_steps(&projects, &target, true));
        report.projects = projects;
        return Ok(report);
    }
    if !current {
        admit(release)?;
        report.binary = match channel {
            Channel::Standalone => {
                replace(ctx, &report.executable, release)?;
                BinaryStatus::Replaced
            }
            Channel::Npm => {
                npm_upgrade(ctx, &report.executable, release)?;
                BinaryStatus::Upgraded
            }
        };
        report.changed = true;
    }
    for project in &mut projects {
        let changed = converge(ctx, &invoked, project, release)?;
        project.status = if changed {
            ProjectStatus::Updated
        } else {
            ProjectStatus::Unchanged
        };
        report.changed |= changed;
    }
    report.next.extend(project_steps(&projects, &target, false));
    report.projects = projects;
    Ok(report)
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
    if !scribe_tools::fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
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
                .is_ok_and(|m| m.file_type().is_file())
        })
        .map(|&(provider, _)| Project {
            provider,
            target: dir.to_path_buf(),
            status: ProjectStatus::Found,
        })
        .collect()
}

/// The newest published release, from the GitHub API.
fn newest(ctx: &Context) -> Result<Version, CommandError> {
    let document = download(
        ctx,
        "the newest-release lookup",
        &release::latest_url(),
        METADATA_DEADLINE,
        METADATA_CAP,
        true,
    )?;
    release::parse_latest(&document).map_err(|message| {
        failed(format!(
            "{message}; pass --version <X.Y.Z> to install a known release"
        ))
    })
}

/// Download `url` with `curl`, keeping at most `cap` bytes.
fn download(
    ctx: &Context,
    what: &str,
    url: &str,
    deadline: Duration,
    cap: usize,
    api: bool,
) -> Result<Vec<u8>, CommandError> {
    let curl = ctx.find_program("curl").ok_or_else(|| {
        failed(String::from(
            "curl is not executable on PATH; scribe update downloads releases with it",
        ))
    })?;
    let max_time = deadline.as_secs().to_string();
    let mut args = CURL_FLAGS.to_vec();
    args.extend(["--max-time", &max_time]);
    if api {
        args.extend(["--header", "Accept: application/vnd.github+json"]);
    }
    args.push(url);
    let env = ctx.child_env(&[BASE_ENV, NETWORK_ENV].concat());
    child::run(
        what,
        &curl,
        &args,
        env,
        deadline + Duration::from_secs(10),
        cap,
    )
    .map(|finished| finished.stdout)
    .map_err(|child::Failed(message)| failed(message))
}

/// Download `release` for this platform, verify it against its sidecar, and
/// only then replace `executable` with it.
fn replace(ctx: &Context, executable: &Path, release: Version) -> Result<(), CommandError> {
    let target = release::target().ok_or_else(|| {
        failed(String::from(
            "no scribe release is published for this platform; build from a checkout with make install",
        ))
    })?;
    let (binary_url, sidecar_url) = release::asset_urls(release, target);
    let sidecar = download(
        ctx,
        "the checksum download",
        &sidecar_url,
        METADATA_DEADLINE,
        METADATA_CAP,
        false,
    )?;
    let expected = release::parse_checksum(&sidecar).map_err(failed)?;
    let binary = download(
        ctx,
        "the release download",
        &binary_url,
        INSTALL_DEADLINE,
        BINARY_CAP,
        false,
    )?;
    let actual = crate::text::bytes_sha256(&binary);
    if actual != expected {
        return Err(CommandError::Update {
            code: "checksum_mismatch",
            message: format!(
                "scribe-{target} {} does not match its published SHA-256; nothing was replaced",
                release.tag()
            ),
        });
    }
    scribe_tools::fs::replace_executable(executable, &binary).map_err(|source| {
        failed(format!(
            "the verified release could not replace {}: {source}",
            executable.display()
        ))
    })
}

/// The command that upgrades the npm package to `release`.
fn npm_command(release: Version) -> String {
    format!("npm install -g {NPM_PACKAGE}@{release}")
}

/// Upgrade the npm package to `release`, then check that it left a binary at
/// `executable`.
fn npm_upgrade(ctx: &Context, executable: &Path, release: Version) -> Result<(), CommandError> {
    let command = npm_command(release);
    let npm = ctx.find_program("npm").ok_or_else(|| CommandError::Update {
        code: "npm_required",
        message: format!(
            "npm owns {}, and npm is not executable on PATH; run `{command}`, then scribe update to converge your projects",
            executable.display()
        ),
    })?;
    let package = format!("{NPM_PACKAGE}@{release}");
    let env = ctx.child_env(&[BASE_ENV, NETWORK_ENV, NPM_ENV].concat());
    child::run(
        &format!("`{command}`"),
        &npm,
        &["install", "-g", &package],
        env,
        INSTALL_DEADLINE,
        CHILD_STDOUT_CAP,
    )
    .map_err(|child::Failed(message)| failed(message))?;
    if !scribe_tools::fs::symlink_metadata(executable).is_ok_and(|m| m.file_type().is_file()) {
        return Err(failed(format!(
            "npm installed {package} but not its binary at {} (its install script did not run); run scribe --version once to download it, then scribe update",
            executable.display()
        )));
    }
    Ok(())
}

/// Run the new binary's `init` for `project`, and report whether it changed
/// a file. Its own refusals (a user edit, a missing runtime) end `update`
/// with init's message.
fn converge(
    ctx: &Context,
    executable: &Path,
    project: &Project,
    release: Version,
) -> Result<bool, CommandError> {
    let root = ctx.root().to_string_lossy().into_owned();
    let target = project.target.to_string_lossy().into_owned();
    let args = [
        "--root",
        root.as_str(),
        "--provider",
        project.provider.as_str(),
        "--json",
        "init",
        "--target",
        target.as_str(),
    ];
    let what = format!(
        "scribe {release} init --provider {} --target {target}",
        project.provider
    );
    let finished = child::run(
        &what,
        executable,
        &args,
        ctx.child_env(BASE_ENV),
        INIT_DEADLINE,
        CHILD_STDOUT_CAP,
    )
    .map_err(|child::Failed(message)| {
        failed(format!(
            "{message}; resolve it, then rerun scribe update to converge the rest"
        ))
    })?;
    let report: serde_json::Value = serde_json::from_slice(&finished.stdout)
        .map_err(|_| failed(format!("{what} did not print its JSON report")))?;
    report
        .get("changed")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| failed(format!("{what} printed no `changed` in its report")))
}

/// What is left to do for the projects: nothing found, or the restart and
/// hook review a changed scaffold needs.
fn project_steps(projects: &[Project], dir: &Path, check: bool) -> Vec<String> {
    if projects.is_empty() {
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

/// An update step that failed, under the one code scripts branch on.
fn failed(message: String) -> CommandError {
    CommandError::Update {
        code: "update_failed",
        message,
    }
}
