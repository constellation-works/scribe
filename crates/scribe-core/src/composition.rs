//! Composition (STD-02 R2): the one place that resolves anything about the
//! host. It reads selected configuration and log values and captures a
//! separate process snapshot for the terminal decision
//! ([`Env::from_process`]), picks the data directory, constructs the store,
//! and hands the apps resolved values (STD-02 R3). It knows nothing
//! about argument parsing or rendering. Outside this module, nothing in the
//! core reads an environment variable or uses `std::fs` (`clippy.toml`).
//!
//! [`Context`]'s ports and its own failures report a
//! [`CommandError`](crate::runtime::error::CommandError).

mod execute;
mod host;

use cw_app::env::{
    CLICOLOR_FORCE, COLUMNS, EnvVar, FORMAT as KIT_FORMAT, HOME, NO_COLOR, ROOT as KIT_ROOT, TERM,
};
use std::borrow::Cow;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

use crate::config::{ANTHROPIC_API_KEY, CLAUDE_CODE_OAUTH_TOKEN, OPENAI_API_KEY};
use crate::runtime::error::CommandError;
use crate::store::{SignIn, SignInFile};
use crate::{Config, Label, Provider, Redactor, SessionId, Store, unresolved_redact_env};

pub use execute::after_output;
pub(crate) use execute::{declare_audit, execute};

/// Define an accessor of the context's state: public to the binary's tests
/// (`test-support`), which read the store and the clock they run against,
/// and crate-visible otherwise, so the binary holds the context opaquely
/// (ORB-27921 step 3).
macro_rules! state_accessor {
    ($(#[$meta:meta])* fn $name:ident $($rest:tt)*) => {
        $(#[$meta])*
        #[cfg(any(test, feature = "test-support"))]
        pub fn $name $($rest)*
        $(#[$meta])*
        #[cfg(not(any(test, feature = "test-support")))]
        pub(crate) fn $name $($rest)*
    };
}

/// The program's name: the prefix of its own variables (`SCRIBE_ROOT`,
/// `SCRIBE_FORMAT`, `SCRIBE_LOG`).
pub const APP: &str = "scribe";

/// `SCRIBE_ROOT`: specialize the kit's shared declaration with Scribe's
/// concrete default. The same declaration supplies the name used by reads
/// and the generated usage table.
const SCRIBE_ROOT: EnvVar = KIT_ROOT.with_default("`$HOME/.scribe`");

/// `SCRIBE_FORMAT`: the terminal decision reads the kit's `FORMAT` declaration
/// through `AppEnv::format`; add Scribe's default and CLI override to that same
/// declaration for the generated usage table.
pub const FORMAT: EnvVar = KIT_FORMAT.with_default("`auto`").with_flag("--format");

/// `SCRIBE_LOG`: the log filter the binary's tracing reads, on stderr. A
/// filter that does not parse is reported, and logging uses `warn`.
pub const LOG: EnvVar = EnvVar::app(
    "LOG",
    "The log filter for stderr, in `tracing` syntax such as `debug`.",
)
.with_default("`warn`");

/// `CLAUDE_CONFIG_DIR`: where Claude Code keeps its state instead of
/// `~/.claude`, and so its transcripts (under `projects`).
pub const CLAUDE_CONFIG_DIR: EnvVar = EnvVar::global(
    "CLAUDE_CONFIG_DIR",
    "Where Claude Code keeps its state, and so its transcripts under `projects`.",
)
.with_default("`$HOME/.claude`");

/// `PATH`: the directories the runtime is searched for on. `init` refuses a
/// runtime that is not executable on it.
pub(crate) const PATH: EnvVar = EnvVar::global(
    "PATH",
    "The directories searched for the `claude` or `codex` program, and for `curl` and `npm` by `update`. `init` refuses a runtime that is not executable on them.",
);

/// `CODEX_HOME`: Codex's state directory, which Codex transcripts are read
/// from.
pub(crate) const CODEX_HOME: EnvVar = EnvVar::global(
    "CODEX_HOME",
    "Codex's state directory. Codex transcripts are read from its `sessions` and `archived_sessions`.",
)
.with_default("`$HOME/.codex`");

/// `CLAUDE_CODE_ENTRYPOINT`: set by Claude Code on its hooks, `cli` when a
/// person types into the session and `sdk-cli` for `claude -p`.
pub const CLAUDE_CODE_ENTRYPOINT: EnvVar = EnvVar::global(
    "CLAUDE_CODE_ENTRYPOINT",
    "Set by Claude Code on its hooks: `cli` in an interactive session, `sdk-cli` for `claude -p`. Only `cli` and `claude-desktop` get the memory page at session start.",
);

/// `CLAUDE_CODE_SESSION_ID`: the Claude Code session a command runs in.
pub const CLAUDE_CODE_SESSION_ID: EnvVar = EnvVar::global(
    "CLAUDE_CODE_SESSION_ID",
    "The Claude Code session a command runs in. `group` names it as the caller, and `entry add` reads it for a quote-less refresh.",
);

/// `CODEX_THREAD_ID`: the Codex session a command runs in.
pub const CODEX_THREAD_ID: EnvVar = EnvVar::global(
    "CODEX_THREAD_ID",
    "The Codex session a command runs in, which `group` names as the caller for Codex.",
);

/// `ANTIGRAVITY_APP_DATA_DIR`: an additional Antigravity transcript root.
pub const ANTIGRAVITY_APP_DATA_DIR: EnvVar = EnvVar::global(
    "ANTIGRAVITY_APP_DATA_DIR",
    "Where Antigravity keeps its state and transcripts under `brain`, searched alongside the existing `$HOME/.gemini/antigravity-cli`, `antigravity` and `antigravity-ide` directories.",
);

/// `ANTIGRAVITY_CONVERSATION_ID`: the calling Antigravity session.
pub const ANTIGRAVITY_CONVERSATION_ID: EnvVar = EnvVar::global(
    "ANTIGRAVITY_CONVERSATION_ID",
    "The Antigravity conversation a command runs in, which `group` names as the caller.",
);

/// `COMPUTERNAME`: the host name on Windows, which records carry as their host
/// label. Elsewhere the host name comes from the system.
pub const COMPUTERNAME: EnvVar = EnvVar::global(
    "COMPUTERNAME",
    "The host name on Windows, which records carry as their host label.",
);

/// `SCRIBE_RELEASE_PUBLIC_KEY_FILE`: path to a PEM public key file replacing
/// the compiled release-signing key for `scribe update`, matching `install.sh`.
/// Honored only when `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1`.
pub const RELEASE_PUBLIC_KEY_FILE: EnvVar = EnvVar::app(
    "RELEASE_PUBLIC_KEY_FILE",
    "Path to a PEM public key file replacing the compiled release-signing key for `scribe update` (requires `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1`).",
);

/// `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE`: explicit opt-in
/// (`1`) required before `SCRIBE_RELEASE_PUBLIC_KEY_FILE` is honored.
pub const RELEASE_PUBLIC_KEY_FILE_ACK: EnvVar = EnvVar::app(
    "RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE",
    "Set to `1` to acknowledge trusting the key named by `SCRIBE_RELEASE_PUBLIC_KEY_FILE`.",
);

/// `SCRIBE_WORKER_RUN`: set by Scribe on the provider it starts for its own
/// runs. Every `scribe hook` exits at once when it is set, so Scribe never
/// records its own runs (docs/design/worker/2_design.md §5).
pub const WORKER_RUN: EnvVar = EnvVar::app(
    "WORKER_RUN",
    "Set by Scribe on the provider it starts for its own summaries. Every `scribe hook` exits at once when it is set, so Scribe's own runs are never recorded.",
);

/// `SCRIBE_SERVICE_MANAGER`: a stand-in for `launchctl` or `systemctl`,
/// for tests. Only a scribe that still sits in the folder that built it
/// runs it, and such a scribe needs it: it never runs the real program.
/// An installed scribe that finds it set manages no job at all
/// (docs/design/worker/2_design.md §2).
pub const SERVICE_MANAGER: EnvVar = EnvVar::app(
    "SERVICE_MANAGER",
    "A stand-in for `launchctl` or `systemctl`, as an absolute path, for tests of the timer job. Only a scribe that still sits in the build folder that built it runs it; an installed scribe manages no timer job while it is set.",
);

/// Every variable scribe reads, in the order the usage table lists them. The
/// kit's declarations supply the rows for the root, color, width and home
/// variables.
pub const ENV_VARS: &[EnvVar] = &[
    SCRIBE_ROOT,
    FORMAT,
    LOG,
    NO_COLOR,
    CLICOLOR_FORCE,
    TERM,
    COLUMNS,
    HOME,
    CLAUDE_CONFIG_DIR,
    CODEX_HOME,
    CLAUDE_CODE_ENTRYPOINT,
    CLAUDE_CODE_SESSION_ID,
    CODEX_THREAD_ID,
    ANTIGRAVITY_APP_DATA_DIR,
    ANTIGRAVITY_CONVERSATION_ID,
    PATH,
    CLAUDE_CODE_OAUTH_TOKEN,
    ANTHROPIC_API_KEY,
    OPENAI_API_KEY,
    COMPUTERNAME,
    RELEASE_PUBLIC_KEY_FILE,
    RELEASE_PUBLIC_KEY_FILE_ACK,
    WORKER_RUN,
    SERVICE_MANAGER,
];

/// The host label used when the host name cannot be read or is not a label.
const UNKNOWN_HOST: &str = "unknown-host";

/// Directory under `$HOME` used when nothing else names one.
const DEFAULT_DIR: &str = ".scribe";

/// The name Scribe's own sign-in is masked as: the variable Claude Code
/// reads the token of `claude setup-token` from.
pub(crate) const OWN_SIGN_IN: &str = "CLAUDE_CODE_OAUTH_TOKEN";

/// Selected configuration and log values, plus the process snapshot the
/// binary's terminal decision reads. The snapshot is a separate full-process
/// capture and can include values read individually for the other fields.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// `SCRIBE_ROOT`.
    pub root: Option<OsString>,
    /// `HOME`.
    pub home: Option<OsString>,
    /// `CLAUDE_CONFIG_DIR`: where Claude Code keeps its state instead of
    /// `~/.claude`, and so its transcripts.
    pub claude_config_dir: Option<OsString>,
    /// Optional Codex state directory.
    pub codex_home: Option<OsString>,
    /// Optional Antigravity application data directory.
    pub antigravity_app_data_dir: Option<OsString>,
    /// `CLAUDE_CODE_ENTRYPOINT`: `cli` in an interactive Claude Code
    /// session, `sdk-cli` for every `claude -p` run (2_design.md §12.5).
    pub claude_entrypoint: Option<OsString>,
    /// `CLAUDE_CODE_SESSION_ID`: the calling Claude Code session.
    pub claude_code_session_id: Option<OsString>,
    /// `CODEX_THREAD_ID`: the calling Codex session.
    pub codex_thread_id: Option<OsString>,
    /// `ANTIGRAVITY_CONVERSATION_ID`: the calling Antigravity session.
    pub antigravity_conversation_id: Option<OsString>,
    /// `SCRIBE_LOG`, the log filter the binary's tracing reads, as set.
    pub log: Option<OsString>,
    /// `SCRIBE_RELEASE_PUBLIC_KEY_FILE`, optional PEM public key path for
    /// `scribe update` when explicitly acknowledged.
    pub release_public_key_file: Option<OsString>,
    /// `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE`.
    pub release_public_key_file_ack: Option<OsString>,
    /// `SCRIBE_SERVICE_MANAGER`.
    pub service_manager: Option<OsString>,
    /// The whole process environment, for the binary's one terminal decision
    /// (color, width and format, `cw-cli`). A snapshot the binary passes to
    /// its output layer; the core never consults it.
    pub terminal: cw_app::Env,
}

impl Env {
    /// Read the selected configuration and log variables, then capture the
    /// full process environment once for the terminal decision. The snapshot
    /// can read those selected variables again.
    #[must_use]
    pub fn from_process() -> Self {
        Self {
            root: read(&SCRIBE_ROOT),
            home: read(&HOME),
            claude_config_dir: read(&CLAUDE_CONFIG_DIR),
            codex_home: read(&CODEX_HOME),
            antigravity_app_data_dir: read(&ANTIGRAVITY_APP_DATA_DIR),
            claude_entrypoint: read(&CLAUDE_CODE_ENTRYPOINT),
            claude_code_session_id: read(&CLAUDE_CODE_SESSION_ID),
            codex_thread_id: read(&CODEX_THREAD_ID),
            antigravity_conversation_id: read(&ANTIGRAVITY_CONVERSATION_ID),
            log: read(&LOG),
            release_public_key_file: read(&RELEASE_PUBLIC_KEY_FILE),
            release_public_key_file_ack: read(&RELEASE_PUBLIC_KEY_FILE_ACK),
            service_manager: read(&SERVICE_MANAGER),
            terminal: capture_process(),
        }
    }
}

/// The calling session environment values captured by composition, in provider
/// resolution order. Empty values count as unset; an invalid selected ID does
/// not fall through to another provider.
#[derive(Clone, Debug, Default)]
struct CallerSessions {
    claude_code: Option<OsString>,
    codex: Option<OsString>,
    antigravity: Option<OsString>,
}

impl CallerSessions {
    fn from_env(env: &Env) -> Self {
        Self {
            claude_code: env.claude_code_session_id.clone(),
            codex: env.codex_thread_id.clone(),
            antigravity: env.antigravity_conversation_id.clone(),
        }
    }

    fn session_id(value: &Option<OsString>) -> Option<SessionId> {
        value.as_deref()?.to_str()?.parse().ok()
    }

    fn resolve(&self, explicit_provider: Option<Provider>) -> (Provider, Option<SessionId>) {
        let provider = explicit_provider.unwrap_or_else(|| {
            if self.claude_code.as_ref().is_some_and(|id| !id.is_empty()) {
                Provider::ClaudeCode
            } else if self.codex.as_ref().is_some_and(|id| !id.is_empty()) {
                Provider::Codex
            } else if self.antigravity.as_ref().is_some_and(|id| !id.is_empty()) {
                Provider::Antigravity
            } else {
                Provider::ClaudeCode
            }
        });
        let session = match provider {
            Provider::ClaudeCode => Self::session_id(&self.claude_code),
            Provider::Codex => Self::session_id(&self.codex),
            Provider::Antigravity => Self::session_id(&self.antigravity),
        };
        (provider, session)
    }
}

/// The sign-in a context's redactors mask too, and the variable's name it
/// is masked as; `None` inside once the file was looked at and gave none.
/// It is a secret: its `Debug` says only whether one is set.
#[derive(Clone, Default)]
struct OwnSignIn(std::sync::OnceLock<Option<(&'static str, SignIn)>>);

impl std::fmt::Debug for OwnSignIn {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(if matches!(self.0.get(), Some(Some(_))) {
            "OwnSignIn(set)"
        } else {
            "OwnSignIn(none)"
        })
    }
}

/// Everything a command needs, resolved.
#[derive(Clone, Debug)]
pub struct Context {
    store: Store,
    /// Whether `--root` named the data directory.
    root_flagged: bool,
    surface: cw_app::Surface,
    transcripts: Option<PathBuf>,
    codex_transcripts: Option<PathBuf>,
    codex_archived: Option<PathBuf>,
    antigravity_roots: Vec<PathBuf>,
    provider: Provider,
    caller_sessions: CallerSessions,
    caller_provider: Provider,
    caller_session: Option<SessionId>,
    /// Whether this process runs under an interactive Claude Code session
    /// (`cli` or `claude-desktop`): only then does `SessionStart` inject
    /// the memory page (2_design.md §13.6).
    interactive: bool,
    /// Optional release-signing key override path captured from the environment.
    release_public_key_file: Option<PathBuf>,
    /// Whether the trust-change acknowledgement was explicitly set to `"1"`.
    release_public_key_file_ack: bool,
    /// The stand-in named for the service manager, when one is.
    service_manager: Option<PathBuf>,
    /// The home folder, when `HOME` named one by a full path.
    home: Option<PathBuf>,
    /// A sign-in of Scribe's own that every redactor of this context masks
    /// too, under the name of the variable a run receives it in. The first
    /// redactor reads it ([`Context::redactor`]); a worker sets the one it
    /// calls with when it begins ([`Context::mask_also`]).
    own_sign_in: OwnSignIn,
}

impl Context {
    /// Resolve the context. Data directory precedence: `--root` >
    /// `SCRIBE_ROOT` > `$HOME/.scribe`.
    ///
    /// # Errors
    ///
    /// [`CommandError::NoDataDir`] when nothing names a data directory.
    pub fn resolve(root_flag: Option<&Path>, env: &Env) -> Result<Self, CommandError> {
        let root = resolve_root(root_flag, env)?;
        let caller_sessions = CallerSessions::from_env(env);
        let (caller_provider, caller_session) = caller_sessions.resolve(None);
        let codex_home = codex_home_dir(env);
        tracing::debug!(root = %root.display(), "resolved data directory");
        Ok(Self {
            store: Store::open(root),
            root_flagged: root_flag.is_some(),
            surface: cw_app::Surface::CLI,
            transcripts: transcripts_dir(env),
            codex_transcripts: codex_home.clone().map(|dir| dir.join("sessions")),
            codex_archived: codex_home.map(|dir| dir.join("archived_sessions")),
            antigravity_roots: antigravity_roots(env),
            provider: Provider::ClaudeCode,
            caller_sessions,
            caller_provider,
            caller_session,
            interactive: env
                .claude_entrypoint
                .as_deref()
                .and_then(|env| env.to_str())
                .is_some_and(|env| crate::config::INTERACTIVE_ENTRYPOINTS.contains(&env)),
            release_public_key_file: env
                .release_public_key_file
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
            release_public_key_file_ack: env
                .release_public_key_file_ack
                .as_deref()
                .is_some_and(|value| value == "1"),
            service_manager: env
                .service_manager
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
            home: env
                .home
                .as_deref()
                .map(PathBuf::from)
                .filter(|home| home.is_absolute()),
            own_sign_in: OwnSignIn::default(),
        })
    }

    /// A context for the store at `root` and the transcripts under
    /// `transcripts`, as the plugin's settings name them (`plugin call`
    /// never reads `SCRIBE_ROOT` or `HOME`).
    #[must_use]
    pub fn at(root: PathBuf, transcripts: Option<PathBuf>) -> Self {
        Self {
            store: Store::open(root),
            root_flagged: false,
            surface: cw_app::Surface::CLI,
            transcripts,
            codex_transcripts: None,
            codex_archived: None,
            antigravity_roots: Vec::new(),
            provider: Provider::ClaudeCode,
            caller_sessions: CallerSessions::default(),
            caller_provider: Provider::ClaudeCode,
            caller_session: None,
            interactive: false,
            release_public_key_file: None,
            release_public_key_file_ack: false,
            service_manager: None,
            home: None,
            own_sign_in: OwnSignIn::default(),
        }
    }

    /// Resolve the caller provider from an explicit selection or the captured
    /// host session IDs. An explicit provider never falls back to another
    /// provider's ID.
    #[must_use]
    pub fn with_caller_provider(&self, explicit_provider: Option<Provider>) -> Self {
        let (caller_provider, caller_session) = self.caller_sessions.resolve(explicit_provider);
        Self {
            caller_provider,
            caller_session,
            ..self.clone()
        }
    }

    /// A provider-scoped view sharing the same store.
    #[must_use]
    pub fn with_provider(&self, provider: Provider) -> Self {
        let (caller_provider, caller_session) = self.caller_sessions.resolve(Some(provider));
        Self {
            provider,
            caller_provider,
            caller_session,
            ..self.clone()
        }
    }

    /// Explicit Codex state root for sandboxed plugin callers; no env fallback.
    #[must_use]
    pub fn with_codex_home(mut self, root: Option<PathBuf>) -> Self {
        self.codex_transcripts = root.as_ref().map(|path| path.join("sessions"));
        self.codex_archived = root.map(|path| path.join("archived_sessions"));
        self
    }

    /// Explicit Antigravity application data root for plugin callers. `None`
    /// clears the roots and never falls back to process environment values.
    #[must_use]
    pub fn with_antigravity_home(mut self, root: Option<PathBuf>) -> Self {
        self.antigravity_roots = root.into_iter().collect();
        self
    }

    pub(crate) fn surface(&self) -> cw_app::Surface {
        self.surface
    }

    /// The calling session resolved for group commands, or `None` when its
    /// provider's session ID is unavailable or invalid.
    #[must_use]
    pub fn caller(&self) -> Option<SessionId> {
        self.caller_session.clone()
    }

    /// The caller identity used by group commands.
    #[must_use]
    pub fn caller_identity(&self) -> (Provider, Option<SessionId>) {
        (self.caller_provider, self.caller_session.clone())
    }

    /// The Claude Code session this process runs under
    /// (`CLAUDE_CODE_SESSION_ID`), which `entry add` reads for a quote-less
    /// refresh.
    #[must_use]
    pub fn claude_session(&self) -> Option<String> {
        env_var(CLAUDE_CODE_SESSION_ID.name_for(APP))
    }

    /// The project of the working directory, or `None` when it cannot be
    /// read: what `brief` lists first when no `--project` is given.
    #[must_use]
    pub fn cwd_project(&self) -> Option<crate::Project> {
        working_dir().map(|cwd| scribe_tools::project::of(&cwd))
    }

    /// The data directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.store.root()
    }

    /// Whether `--root` named the data directory, so a command printed for
    /// the caller to run next must name it too.
    #[must_use]
    pub fn root_flagged(&self) -> bool {
        self.root_flagged
    }

    /// All permitted transcript roots for this provider, including archives.
    pub(crate) fn transcript_roots(&self) -> Vec<&Path> {
        match self.provider {
            Provider::ClaudeCode => self.transcripts.iter().map(PathBuf::as_path).collect(),
            Provider::Codex => self
                .codex_transcripts
                .iter()
                .chain(&self.codex_archived)
                .map(PathBuf::as_path)
                .collect(),
            Provider::Antigravity => self
                .antigravity_roots
                .iter()
                .map(PathBuf::as_path)
                .collect(),
        }
    }

    /// Whether this runs under an interactive Claude Code session.
    #[must_use]
    pub(crate) fn interactive(&self) -> bool {
        self.interactive
    }

    /// The active transcript provider.
    #[must_use]
    pub fn provider(&self) -> Provider {
        self.provider
    }

    state_accessor! {
        /// Refuse scaffolding when the selected runtime is not executable on PATH.
        ///
        /// # Errors
        ///
        /// [`CommandError::Usage`] when it is not.
        fn require_runtime(&self, provider: Provider) -> Result<(), CommandError> {
            let program = match provider {
                Provider::Codex => "codex",
                Provider::ClaudeCode => "claude",
                Provider::Antigravity => {
                    return Err(CommandError::Usage(
                        crate::config::ANTIGRAVITY_INIT_UNSUPPORTED.to_owned(),
                    ));
                }
            };
            if find_on_path(program).is_none() {
                return Err(CommandError::Usage(format!(
                    "{program} is not executable on PATH; install the selected runtime and rerun scribe init"
                )));
            }
            Ok(())
        }
    }

    state_accessor! {
        /// The scribe store.
        fn store(&self) -> &Store {
            &self.store
        }
    }

    state_accessor! {
        /// The selected provider's primary transcript root, when configured.
        fn transcripts(&self) -> Option<&Path> {
            match self.provider {
                Provider::ClaudeCode => self.transcripts.as_deref(),
                Provider::Codex => self.codex_transcripts.as_deref(),
                Provider::Antigravity => self.antigravity_roots.first().map(PathBuf::as_path),
            }
        }
    }

    /// Have every redactor this context builds from now on mask `sign_in`
    /// too, as `[redacted:<name>]`: Scribe's own sign-in, which no request
    /// and no record of a worker may carry
    /// (docs/design/worker/2_design.md §4). The first call counts; a worker
    /// reads one sign-in.
    pub(crate) fn mask_also(&self, name: &'static str, sign_in: &SignIn) {
        self.own_sign_in
            .0
            .get_or_init(|| Some((name, sign_in.clone())));
    }

    /// Scribe's own sign-in for this context's redactors, read once, by the
    /// store's one reader with all its checks. A file that is missing or
    /// that the reader refuses gives none, and the writer goes on with the
    /// masks it has: saving a prompt must not wait for a repair of this
    /// file. `scribe status` names such a file. Nothing of the file or of
    /// the refusal is logged here.
    fn own_sign_in(&self) -> Option<&(&'static str, SignIn)> {
        self.own_sign_in
            .0
            .get_or_init(|| match self.store.claude_sign_in() {
                Ok(SignInFile::Ready(sign_in)) => Some((OWN_SIGN_IN, sign_in)),
                Ok(_) | Err(_) => None,
            })
            .as_ref()
    }

    /// The stand-in named for the service manager, when one is
    /// (`SCRIBE_SERVICE_MANAGER`).
    #[must_use]
    pub(crate) fn service_manager_stand_in(&self) -> Option<&Path> {
        self.service_manager.as_deref()
    }

    /// The first executable file named `program` in a `PATH` directory, or
    /// `None` when there is none: what `update` runs `curl` and `npm` from.
    #[must_use]
    pub(crate) fn find_program(&self, program: &str) -> Option<PathBuf> {
        find_on_path(program)
    }

    /// The provider program named `program` on `PATH`, with every link
    /// resolved: a launcher such as `~/.local/bin/claude` points at a file
    /// that moves with each update, and a confinement names the file itself.
    #[must_use]
    pub(crate) fn provider_program(&self, program: &str) -> Option<PathBuf> {
        find_on_path(program).and_then(|found| physical_path(&found))
    }

    /// `path` with every link resolved, when it exists.
    #[must_use]
    pub(crate) fn physical(&self, path: &Path) -> Option<PathBuf> {
        physical_path(path)
    }

    /// The home folder this context was resolved with: `None` when `HOME`
    /// was unset, empty or relative, and for a context made for one store
    /// alone ([`Context::at`]). The timer's job is written under it, so it
    /// is never read from the process a second time: a context that was
    /// given no home writes no job anywhere.
    #[must_use]
    pub(crate) fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    /// What one of Scribe's own runs must never see: the home folder, the
    /// store and every transcripts folder, each by its physical path as far
    /// as it exists. A folder that is not there yet is named through its
    /// longest existing ancestor, so a link above it cannot hide where it
    /// will be.
    ///
    /// `None` when `HOME` is unset, empty or relative: the home folder is
    /// then not known, and it is not guessed. A relative one would name a
    /// folder under wherever the worker happened to start.
    #[must_use]
    pub(crate) fn hidden_from_runs(&self) -> Option<Vec<PathBuf>> {
        let home = read(&HOME)
            .map(PathBuf::from)
            .filter(|home| home.is_absolute())?;
        let hidden = [
            Some(self.store.root().to_path_buf()),
            Some(home),
            self.transcripts.clone(),
            self.codex_transcripts.clone(),
            self.codex_archived.clone(),
        ]
        .into_iter()
        .flatten()
        .chain(self.antigravity_roots.iter().cloned())
        .map(|path| physical_as_far_as_it_exists(&path))
        .collect();
        Some(hidden)
    }

    /// Whether this process runs inside one of Scribe's own provider runs
    /// ([`WORKER_RUN`]), where every hook exits at once.
    #[must_use]
    pub fn worker_run(&self) -> bool {
        read(&WORKER_RUN).is_some_and(|value| !value.is_empty())
    }

    /// The working directory, when it can be read: the project `update`
    /// converges when no `--target` is given.
    #[must_use]
    pub(crate) fn cwd(&self) -> Option<PathBuf> {
        working_dir()
    }

    /// The acknowledged release-signing public key override for `update`, or
    /// `None` to trust the compiled release key.
    ///
    /// # Errors
    ///
    /// [`CommandError::Update`] when `SCRIBE_RELEASE_PUBLIC_KEY_FILE` is set
    /// without `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1`, or
    /// when the override file cannot be read safely as UTF-8 PEM within 64 KiB.
    pub(crate) fn release_signing_pub(&self) -> Result<Option<String>, CommandError> {
        const MAX_PEM_BYTES: u64 = 64 * 1024;
        let Some(path) = self.release_public_key_file.as_deref() else {
            return Ok(None);
        };
        if !self.release_public_key_file_ack {
            return Err(CommandError::Update {
                code: "update_failed",
                message: String::from(
                    "SCRIBE_RELEASE_PUBLIC_KEY_FILE requires SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1 to trust it",
                ),
            });
        }
        let bytes = scribe_tools::fs::read_no_follow(path, MAX_PEM_BYTES).map_err(|source| {
            CommandError::Update {
                code: "update_failed",
                message: format!(
                    "could not read SCRIBE_RELEASE_PUBLIC_KEY_FILE {}: {source}",
                    path.display()
                ),
            }
        })?;
        let pem = String::from_utf8(bytes).map_err(|_| CommandError::Update {
            code: "update_failed",
            message: format!(
                "SCRIBE_RELEASE_PUBLIC_KEY_FILE {} is not valid UTF-8 PEM",
                path.display()
            ),
        })?;
        Ok(Some(pem))
    }

    /// The values of the variables in `names` that are set, for a child's
    /// environment built from an explicit allowlist (STD-05 R10). The child
    /// gets these and nothing else.
    #[must_use]
    pub(crate) fn child_env(&self, names: &[&str]) -> Vec<(OsString, OsString)> {
        names
            .iter()
            .filter_map(|name| env_var_os(name).map(|value| (OsString::from(name), value)))
            .collect()
    }

    /// This host's name as a record label, for the records it stamps.
    pub fn host(&self) -> Label {
        Label::sanitized(host_name().as_deref().unwrap_or_default(), UNKNOWN_HOST)
    }

    state_accessor! {
        /// The redactor for `config`: the live values of the variables it names,
        /// read from this process's environment. Fails closed when a
        /// `[redact] env` name has no value here (a plugin routine whose
        /// `env_pass` does not carry it, for instance): persisting text then
        /// would store the very value the operator configured scribe to mask,
        /// unmasked and without warning (STD-05 R13). Default masks apply
        /// when their variables are present. Scribe's own sign-in is masked
        /// too wherever its file gives one, in every writer
        /// (docs/design/worker/2_design.md §4).
        ///
        /// # Errors
        ///
        /// [`CommandError::RedactEnvUnset`] when a name has no value.
        fn redactor(&self, config: &Config) -> Result<Redactor, CommandError> {
            let missing = unresolved_redact_env(config, |name| env_var(name));
            if !missing.is_empty() {
                // Below the default filter: the returned error is the one report
                // a reader sees (STD-01 R19, STD-08 R10).
                tracing::debug!(
                    names = %missing.join(","),
                    "refusing to write: a configured [redact] env name has no value in this environment"
                );
                return Err(CommandError::RedactEnvUnset(missing));
            }
            let redactor = config.redactor(|name| {
                env_var(name)
            });
            Ok(match self.own_sign_in() {
                Some((name, sign_in)) => redactor.also(name, sign_in.expose()),
                None => redactor,
            })
        }
    }

    state_accessor! {
        /// The current time, whole seconds, for records created by this invocation.
        fn now(&self) -> OffsetDateTime {
            let now = OffsetDateTime::now_utc();
            now.replace_nanosecond(0).unwrap_or(now)
        }
    }

    /// Mark requests dispatched through the Orbit plugin.
    pub fn for_plugin(mut self) -> Self {
        self.surface = cw_app::Surface::new("orbit");
        self
    }
}

/// Confirm `path` is an existing directory this process can list, and not a
/// symbolic link. Plugin settings use this for an opted-in transcript root
/// before they attach it to a [`Context`].
///
/// Only the final component is checked, matching `O_NOFOLLOW` on the
/// configured root. Ancestors may be links, which is how temporary directories
/// and ordinary home layouts stay usable. A trailing separator or `.` component
/// is dropped before that check: on Unix, `lstat` of `link/` or `link/.` follows
/// a symlink to a directory and would report the target, not the link.
///
/// # Errors
///
/// [`std::io::Error`] with [`std::io::ErrorKind::NotFound`] when `path` is
/// missing, [`std::io::ErrorKind::InvalidInput`] when it is a symbolic link or
/// not a directory, and the directory listing's error when it cannot be read.
pub fn readable_directory(path: &Path) -> std::io::Result<()> {
    let checked = path_for_symlink_check(path);
    let meta = scribe_tools::fs::symlink_metadata(checked.as_ref())?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the path is a symbolic link or not a directory",
        ));
    }
    scribe_tools::fs::read_dir(checked.as_ref()).map(|_| ())
}

/// `path` with a trailing separator or `.` component removed, so
/// [`readable_directory`] stats the final component itself.
///
/// On Unix a trailing separator is an empty final component, and `lstat`
/// follows a symlink in the component before it. A trailing `.` resolves
/// through the same symlink. [`Path::components`] drops both, so the rebuilt
/// path names the link. The root path is unchanged.
fn path_for_symlink_check(path: &Path) -> Cow<'_, Path> {
    if !ends_in_separator_or_dot(path) {
        return Cow::Borrowed(path);
    }
    let trimmed: PathBuf = path.components().collect();
    if trimmed.as_os_str().is_empty() {
        Cow::Borrowed(path)
    } else {
        Cow::Owned(trimmed)
    }
}

/// Whether the final component of `path` is empty (a trailing platform
/// separator, `/` or on Windows `\`) or `.`.
fn ends_in_separator_or_dot(path: &Path) -> bool {
    let text = path.as_os_str().to_string_lossy();
    matches!(text.rsplit(std::path::is_separator).next(), Some("" | "."))
}

/// The variable a provider sets to the calling session's id: what `group`
/// reads to know who calls.
pub(crate) const fn caller_env(provider: Provider) -> EnvVar {
    match provider {
        Provider::ClaudeCode => CLAUDE_CODE_SESSION_ID,
        Provider::Codex => CODEX_THREAD_ID,
        Provider::Antigravity => ANTIGRAVITY_CONVERSATION_ID,
    }
}

/// The running scribe executable, which `init`'s hooks point at.
///
/// # Errors
///
/// [`CommandError::Read`] when it cannot be resolved, and
/// [`CommandError::Usage`] when its path is not UTF-8.
pub(crate) fn current_exe() -> Result<PathBuf, CommandError> {
    let binary = std::env::current_exe().map_err(|source| CommandError::Read {
        what: String::from("installed scribe executable"),
        source,
    })?;
    if binary.to_str().is_none() {
        return Err(CommandError::Usage(String::from(
            "scribe executable path is not UTF-8; install it at a UTF-8 path before initializing hooks",
        )));
    }
    Ok(binary)
}

// Each variable scribe names is declared once as an `EnvVar` (its name,
// meaning, default and the flag it overrides): here, in config for default
// redaction, or in `cw_app::env` for shared variables. Reads go through `read` or
// `EnvVar::name_for`, and [`ENV_VARS`] is the usage table's source.

/// The usage table of [`ENV_VARS`] as Markdown: a header, then one row per
/// variable with its name, meaning, default and overriding flag (`—` when
/// there is none). A `|` in a cell is escaped. `docs/guide/settings.md` carries this
/// table, and `make goldens` fails when the two differ.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn env_table() -> String {
    let header = "| Variable | Meaning | Default | Flag |\n|---|---|---|---|";
    let rows = ENV_VARS.iter().map(|var| {
        format!(
            "| `{}` | {} | {} | {} |",
            var.name_for(APP),
            cell(var.meaning()),
            var.default().map_or_else(|| "—".to_owned(), cell),
            var.flag()
                .map_or_else(|| "—".to_owned(), |flag| format!("`{}`", cell(flag))),
        )
    });
    std::iter::once(header.to_owned())
        .chain(rows)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` safe inside a table cell: a `|` escaped.
#[cfg(any(test, feature = "test-support"))]
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

/// The value of `var` in the process environment, as set. An empty value is
/// returned as set: each reader decides what empty means.
fn read(var: &EnvVar) -> Option<OsString> {
    env_var_os(var.name_for(APP))
}

/// The process environment, captured once for the terminal decision.
#[expect(
    clippy::disallowed_methods,
    reason = "composition captures the process snapshot the output layer decides from (STD-02 R3)"
)]
fn capture_process() -> cw_app::Env {
    cw_app::Env::capture()
}

/// The value of the variable `name` when it is set to valid Unicode.
#[expect(
    clippy::disallowed_methods,
    reason = "composition reads the variables it hands down as values (STD-02 R3)"
)]
fn env_var(name: impl AsRef<std::ffi::OsStr>) -> Option<String> {
    std::env::var(name).ok()
}

/// The value of the variable `name` as set, without requiring Unicode.
#[expect(
    clippy::disallowed_methods,
    reason = "composition reads the variables it hands down as values (STD-02 R3)"
)]
fn env_var_os(name: impl AsRef<std::ffi::OsStr>) -> Option<OsString> {
    std::env::var_os(name)
}

/// The process's working directory, when it can be read.
#[expect(
    clippy::disallowed_methods,
    reason = "composition resolves the working directory (STD-02 R3)"
)]
fn working_dir() -> Option<PathBuf> {
    std::env::current_dir().ok()
}

/// The first executable regular file named `program` in a `PATH` directory.
fn find_on_path(program: &str) -> Option<PathBuf> {
    let path = read(&PATH)?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| {
            path_metadata(candidate).is_ok_and(|metadata| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
                }
                #[cfg(not(unix))]
                {
                    metadata.is_file()
                }
            })
        })
}

/// `path` with every link resolved, when it exists.
#[expect(
    clippy::disallowed_methods,
    reason = "composition resolves the provider's launcher to the program it names"
)]
fn physical_path(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

/// `path` with every link resolved in the longest part of it that exists,
/// and the rest as written.
fn physical_as_far_as_it_exists(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        if let Some(found) = physical_path(at) {
            return missing
                .iter()
                .rev()
                .fold(found, |whole, name| whole.join(name));
        }
        let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else {
            return path.to_path_buf();
        };
        missing.push(name);
        at = parent;
    }
}

/// Metadata for `path`, for checking that an executable is on `PATH`.
#[expect(
    clippy::disallowed_methods,
    reason = "composition checks executable metadata on PATH"
)]
fn path_metadata(path: &Path) -> std::io::Result<std::fs::Metadata> {
    std::fs::metadata(path)
}

/// The transcripts directory precedence, separated so tests can check it.
#[must_use]
pub fn transcripts_dir(env: &Env) -> Option<PathBuf> {
    let non_empty = |value: &Option<OsString>| value.clone().filter(|text| !text.is_empty());
    non_empty(&env.claude_config_dir)
        .map(PathBuf::from)
        .or_else(|| non_empty(&env.home).map(|home| PathBuf::from(home).join(".claude")))
        .map(|dir| dir.join("projects"))
}

/// The Codex state directory precedence (`CODEX_HOME` else `$HOME/.codex`),
/// separated so tests can check it. Empty values count as unset, matching
/// [`transcripts_dir`] and [`resolve_root`].
#[must_use]
pub fn codex_home_dir(env: &Env) -> Option<PathBuf> {
    let non_empty = |value: &Option<OsString>| value.clone().filter(|text| !text.is_empty());
    non_empty(&env.codex_home)
        .map(PathBuf::from)
        .or_else(|| non_empty(&env.home).map(|home| PathBuf::from(home).join(".codex")))
}

fn antigravity_roots(env: &Env) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(root) = env
        .antigravity_app_data_dir
        .as_ref()
        .filter(|dir| !dir.is_empty())
    {
        roots.push(PathBuf::from(root));
    }
    if let Some(home) = env.home.as_ref().filter(|home| !home.is_empty()) {
        let gemini = Path::new(home).join(".gemini");
        for name in ["antigravity-cli", "antigravity", "antigravity-ide"] {
            let root = gemini.join(name);
            if !roots.contains(&root) && scribe_tools::fs::symlink_metadata(&root).is_ok() {
                roots.push(root);
            }
        }
    }
    roots
}

#[cfg(unix)]
fn host_name() -> Option<String> {
    scribe_tools::host::name()
}

#[cfg(not(unix))]
fn host_name() -> Option<String> {
    env_var(COMPUTERNAME.name_for(APP)).filter(|name| !name.is_empty())
}

/// The data-directory precedence, separated so tests can check it directly.
///
/// # Errors
///
/// [`CommandError::NoDataDir`] when nothing names one.
pub fn resolve_root(root_flag: Option<&Path>, env: &Env) -> Result<PathBuf, CommandError> {
    let non_empty = |value: &Option<OsString>| value.clone().filter(|text| !text.is_empty());
    if let Some(flag) = root_flag {
        return Ok(flag.to_path_buf());
    }
    if let Some(root) = non_empty(&env.root) {
        return Ok(PathBuf::from(root));
    }
    non_empty(&env.home)
        .map(|home| PathBuf::from(home).join(DEFAULT_DIR))
        .ok_or(CommandError::NoDataDir)
}
