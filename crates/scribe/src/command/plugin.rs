//! The `plugin` noun: `call`, the Orbit exec backend
//! (`plugin/.orbit-plugin/bin/scribe-plugin` execs it; 2_design.md §1).
//!
//! It reads Orbit's envelope on stdin —
//! `{"schema_version": 1, "tool": "scribe.<verb>", "input": {...},
//! "context": {"config": {"root": ...}, ...}}` — runs the tool, and prints
//! exactly one envelope line, `{"ok": true, "output": ...}` or
//! `{"ok": false, "error": {"code", "message", "retryable"}}`, exiting 0
//! either way (a non-zero exit is an execution error to the host).
//!
//! The session-pass, memory-refresh, portrait and group-close tools prepare
//! and apply Orbit activities. The consistency scan runs deterministically.
//!
//! The store root comes from `[plugins.scribe] root`, and the transcripts
//! directory from `[plugins.scribe] transcripts`, never from `SCRIBE_ROOT`
//! or `HOME`: the plugin's sandbox grants access to those paths.
//! The routine tools write,
//! and are audited inside the call (each app's exec runs the core's audit
//! guard with the routine's audit declared here), under the same command names as
//! the CLI verbs (`session pass`, `consistency scan`) and in the store they
//! change — `plugin call` itself has no audit entry, because which store a
//! call writes is known only once the envelope is read (4_decisions.md).

use clap::{Args, Subcommand};
use scribe_core::app::session::{CrewDraw, CrewPool, FailoverInput, failover};
use scribe_core::composition::{self, Context};
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

use super::{StdinError, consistency, read_stdin_bounded, session};
use crate::error::CliError;
use crate::output::{Output, PluginError, PluginReply};

pub(super) const PLUGIN_EXAMPLES: &str = "\
The Orbit plugin's backend runs this; it is not meant to be typed.

Examples:
  printf '%s' \"$envelope\" | scribe plugin call";

const CALL_EXAMPLES: &str = "\
Reads one Orbit exec envelope on stdin and prints one reply envelope on
stdout, exiting 0 whenever a reply was printed. The store is the plugin's
[plugins.scribe] root setting, an absolute path.

Examples:
  printf '%s' '{\"schema_version\":1,\"tool\":\"scribe.session-pass-prepare\",\"input\":{},\
\"context\":{\"config\":{\"root\":\"/home/me/.scribe\"}}}' | scribe plugin call";

/// The namespace the plugin's tools live in.
const NAMESPACE: &str = "scribe";

/// The most envelope bytes read from stdin.
const MAX_ENVELOPE: u64 = 1024 * 1024;

/// The verbs `call` serves, in the manifest's order. Keep it in step with the
/// `match` in [`call`]; a test calls each one and the plugin tests compare it
/// with `plugin.yaml` and every job's tool names.
const SERVED_VERBS: [&str; 15] = [
    "session-pass-prepare",
    "session-pass-apply",
    "session-pass-fail",
    "session-pass-failover",
    "session-catalog-begin",
    "session-rebuild-prepare",
    "session-rebuild-apply",
    "session-rebuild-finish",
    "consistency-scan",
    "memory-refresh-prepare",
    "memory-refresh-apply",
    "portrait-prepare",
    "portrait-apply",
    "group-close-prepare",
    "group-close-apply",
];

/// The envelope version this backend speaks.
const SCHEMA_VERSION: u64 = 1;

/// The `root` default in `plugin.yaml`, which means unset. Orbit grants
/// writes only to a directory that exists outside the install tree (it
/// resolves an empty or relative path against that tree), so the default
/// is a directory every host has, and no store is ever opened there.
const ROOT_UNSET: &str = "/var/tmp";

/// The `transcripts` default: empty (a read grant may name the install
/// tree).
const TRANSCRIPTS_UNSET: &str = "";

/// The prepare tools whose model request mixes several sessions' text:
/// refused while transcripts are bound to their provider.
const MIXED_SOURCE_PREPARES: [&str; 3] = [
    "group-close-prepare",
    "memory-refresh-prepare",
    "portrait-prepare",
];

/// Verbs on the `plugin` noun.
#[derive(Debug, Subcommand)]
pub(crate) enum PluginCommand {
    /// Run one Orbit plugin tool call from stdin
    ///
    /// Reads an exec envelope on stdin and writes one reply envelope on stdout.
    #[command(after_help = CALL_EXAMPLES)]
    Call(CallArgs),
}

/// Arguments to `plugin call`: none (the envelope is on stdin).
#[derive(Debug, Args)]
pub(crate) struct CallArgs {}

/// The envelope Orbit writes on stdin.
#[derive(Deserialize)]
struct Envelope {
    schema_version: u64,
    tool: String,
    #[serde(default)]
    input: Value,
    #[serde(default)]
    context: EnvelopeContext,
}

#[derive(Default, Deserialize)]
struct EnvelopeContext {
    #[serde(default)]
    config: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupCloseRequest {
    group: String,
    session: scribe_core::SessionId,
    provider: scribe_core::Provider,
    #[serde(default)]
    quote: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    evidence_sha256: Option<String>,
}

/// The input of a routine tool: an empty object
/// (`schemas/empty.input.json`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutineInput {}

/// Which transcripts a routine's [`Context`] reads.
enum Transcripts {
    /// This directory, or none.
    Fixed(Option<PathBuf>),
    /// The `transcripts` setting, which `codex_home` or `antigravity_home`
    /// may leave empty: the context then reads that provider's transcripts
    /// only. When both homes are set, Codex stays the default provider.
    CodexFallback,
}

/// Transcript-provider binding (`session_provider_only`): each session
/// window's model calls go to the crew configured for the provider that
/// wrote the transcript, as the store records it.
#[derive(Debug)]
struct ProviderBinding {
    claude_code: String,
    codex: String,
    antigravity: String,
}

impl ProviderBinding {
    /// The binding the settings turn on, `None` when `session_provider_only`
    /// is absent or false, or the reply refusing malformed settings: a
    /// non-boolean switch, a non-string crew, or one crew named for two
    /// providers (it cannot run as both).
    fn from_config(config: &Value) -> Result<Option<Self>, PluginReply> {
        match config.get("session_provider_only") {
            None | Some(Value::Bool(false)) => return Ok(None),
            Some(Value::Bool(true)) => {}
            Some(_) => {
                return Err(failure(
                    "not_configured",
                    "set [plugins.scribe] session_provider_only to true or false",
                    false,
                ));
            }
        }
        let crew = |provider: scribe_core::Provider| -> Result<String, PluginReply> {
            let key = Self::key(provider);
            match config.get(key) {
                None | Some(Value::Null) => Ok(String::new()),
                Some(Value::String(crew)) => Ok(crew.trim().to_owned()),
                Some(_) => Err(failure(
                    "not_configured",
                    format!("set [plugins.scribe] {key} to an Orbit crew name"),
                    false,
                )),
            }
        };
        let binding = Self {
            claude_code: crew(scribe_core::Provider::ClaudeCode)?,
            codex: crew(scribe_core::Provider::Codex)?,
            antigravity: crew(scribe_core::Provider::Antigravity)?,
        };
        let named = [&binding.claude_code, &binding.codex, &binding.antigravity];
        for (index, crew) in named.iter().enumerate() {
            if !crew.is_empty() && named[index + 1..].contains(crew) {
                return Err(failure(
                    "not_configured",
                    format!(
                        "[plugins.scribe] names crew {crew} for two transcript providers; \
                         session_provider_only needs a separate crew for each"
                    ),
                    false,
                ));
            }
        }
        Ok(Some(binding))
    }

    /// The setting naming `provider`'s crew.
    fn key(provider: scribe_core::Provider) -> &'static str {
        match provider {
            scribe_core::Provider::ClaudeCode => "session_claude_code_crew",
            scribe_core::Provider::Codex => "session_codex_crew",
            scribe_core::Provider::Antigravity => "session_antigravity_crew",
        }
    }

    /// The crew for `provider`'s windows, or the reply refusing a window
    /// whose provider has no crew.
    fn crew(&self, provider: scribe_core::Provider) -> Result<&str, PluginReply> {
        let crew = match provider {
            scribe_core::Provider::ClaudeCode => &self.claude_code,
            scribe_core::Provider::Codex => &self.codex,
            scribe_core::Provider::Antigravity => &self.antigravity,
        };
        if crew.is_empty() {
            return Err(failure(
                "not_configured",
                format!(
                    "set [plugins.scribe] {} to the Orbit crew for {provider} transcripts",
                    Self::key(provider)
                ),
                false,
            ));
        }
        Ok(crew)
    }

    /// The providers that have a crew: the only ones whose sessions an
    /// automatic pass selects.
    fn providers(&self) -> Vec<scribe_core::Provider> {
        scribe_core::Provider::ALL
            .into_iter()
            .filter(|provider| self.crew(*provider).is_ok())
            .collect()
    }

    /// Refuse an apply step whose crews are not its window provider's crew:
    /// the correction and header calls go to the crew the answer names, so a
    /// crew from another provider, or a blank one that Orbit would replace
    /// with the run's crew, would carry the window elsewhere. A window
    /// prepared unbound is refused too. A model-free step names no crew.
    fn check_apply(&self, routing: &session::pass::ApplyRouting<'_>) -> Result<(), PluginReply> {
        let refuse = |reason: &str| {
            Err(failure(
                "invalid_input",
                format!("session-pass-apply: {reason}"),
                false,
            ))
        };
        let [first, header, alternate] = routing.crews;
        if routing.alternate_answer || alternate.is_some_and(|crew| !crew.is_empty()) {
            return refuse("session_provider_only allows no alternate crew");
        }
        let Some(provider) = routing.provider else {
            return if [first, header].into_iter().flatten().all(str::is_empty) {
                Ok(())
            } else {
                refuse("a model-free step names no crew")
            };
        };
        if !routing.bound {
            return refuse(
                "the window was prepared without session_provider_only; prepare it again",
            );
        }
        let bound = self.crew(provider)?;
        if first != Some(bound) || header.is_some_and(|crew| crew != bound) {
            return refuse("the crew is not the one bound to this window's transcript provider");
        }
        Ok(())
    }
}

/// Run one `plugin` verb.
pub(super) fn run(command: PluginCommand) -> Result<Output, CliError> {
    match command {
        PluginCommand::Call(CallArgs {}) => {
            let reply = match read_stdin_bounded(MAX_ENVELOPE) {
                Ok(raw) => call(&raw),
                Err(StdinError::Overrun) => failure(
                    "invalid_envelope",
                    format!("stdin is larger than {} MiB", MAX_ENVELOPE / 1024 / 1024),
                    false,
                ),
                Err(StdinError::Read(source)) => {
                    return Err(CliError::Read {
                        what: String::from("stdin"),
                        source,
                    });
                }
            };
            Ok(Output::Plugin(reply))
        }
    }
}

fn failure(code: &'static str, message: impl Into<String>, retryable: bool) -> PluginReply {
    PluginReply::Error(PluginError {
        code,
        message: message.into(),
        retryable,
    })
}

/// Run the call `raw` holds; every outcome is a reply.
fn call(raw: &[u8]) -> PluginReply {
    let envelope: Envelope = match serde_json::from_slice(raw) {
        Ok(envelope) => envelope,
        Err(error) => {
            return failure(
                "invalid_envelope",
                format!("stdin is not an Orbit exec envelope: {error}"),
                false,
            );
        }
    };
    if envelope.schema_version != SCHEMA_VERSION {
        return failure(
            "invalid_envelope",
            format!(
                "envelope schema_version {} is not {SCHEMA_VERSION}",
                envelope.schema_version
            ),
            false,
        );
    }
    let verb = envelope
        .tool
        .strip_prefix(NAMESPACE)
        .and_then(|rest| rest.strip_prefix('.'))
        .unwrap_or_default();
    let binding = match ProviderBinding::from_config(&envelope.context.config) {
        Ok(binding) => binding,
        Err(reply) => return reply,
    };
    if binding.is_some() && MIXED_SOURCE_PREPARES.contains(&verb) {
        // A malformed input is still answered as one.
        let checked = if verb == "group-close-prepare" {
            serde_json::from_value::<GroupCloseRequest>(envelope.input.clone())
                .map(drop)
                .map_err(|err| failure("invalid_input", format!("group close input: {err}"), false))
        } else {
            routine_input(&envelope.tool, &envelope.input)
        };
        if let Err(reply) = checked {
            return reply;
        }
        return failure(
            "not_configured",
            format!(
                "scribe.{verb} sends several sessions' text to one model; \
                 [plugins.scribe] session_provider_only is true, which refuses it"
            ),
            false,
        );
    }
    match verb {
        "group-close-prepare" => group_close(&envelope.input, &envelope.context.config, false),
        "group-close-apply" => group_close(&envelope.input, &envelope.context.config, true),
        "session-pass-prepare"
        | "session-pass-apply"
        | "session-pass-fail"
        | "session-catalog-begin"
        | "session-rebuild-prepare"
        | "session-rebuild-apply"
        | "session-rebuild-finish" => session_pass(
            verb,
            envelope.input,
            &envelope.context.config,
            binding.as_ref(),
        ),
        "session-pass-failover" => session_pass_failover(envelope.input, binding.is_some()),
        "consistency-scan" => consistency_scan(&envelope.input, &envelope.context.config),
        "memory-refresh-prepare" => {
            memory_refresh_prepare(&envelope.input, &envelope.context.config)
        }
        "memory-refresh-apply" => memory_refresh_apply(&envelope.input, &envelope.context.config),
        "portrait-prepare" => portrait_prepare(&envelope.input, &envelope.context.config),
        "portrait-apply" => portrait_apply(&envelope.input, &envelope.context.config),
        _ => failure("unknown_tool", unknown_tool_message(&envelope.tool), false),
    }
}

/// What an `unknown_tool` reply says: the tool, the tools this binary serves
/// and the fix. A name that is not served usually means the installed Orbit
/// plugin predates this binary, since the binary updates apart from the
/// plugin.
fn unknown_tool_message(tool: &str) -> String {
    let served = SERVED_VERBS
        .iter()
        .map(|verb| format!("{NAMESPACE}.{verb}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{tool} is not a scribe tool; this scribe {version} serves: {served}. \
         The installed Orbit plugin is probably older than this binary: upgrade it \
         from the workspace that owns the scribe routines, with a copy of the \
         checkout's plugin made outside every repository (Orbit refuses a source \
         inside the repository it resolves, and reads only a directory named \
         `.orbit-plugin`; the command ignores TMPDIR, which may point into a \
         checkout, and stops if the new directory is inside a repository): \
         `PLUGIN_TMP=\"$(TMPDIR=/tmp mktemp -d)\"; \
         if git -C \"$PLUGIN_TMP\" rev-parse --git-dir >/dev/null 2>&1; \
         then echo \"$PLUGIN_TMP is inside a repository\" >&2; \
         else PLUGIN_SRC=\"$PLUGIN_TMP/.orbit-plugin\"; \
         cp -R <scribe checkout>/plugin/.orbit-plugin \"$PLUGIN_SRC\" && \
         orbit plugin upgrade scribe \"$PLUGIN_SRC\" --grant fs; fi`, \
         then reset the routine breakers",
        version = env!("CARGO_PKG_VERSION"),
    )
}

/// The absolute path the setting `key` names, unless it is empty, relative
/// or its `unset` default.
fn setting_path(
    config: &Value,
    key: &str,
    unset: &str,
    help: &str,
) -> Result<PathBuf, PluginReply> {
    let value = config.get(key).and_then(Value::as_str).unwrap_or_default();
    let path = PathBuf::from(value);
    if value.is_empty() || value == unset || !path.is_absolute() {
        return Err(failure(
            "not_configured",
            format!("set [plugins.scribe] {key} to {help}"),
            false,
        ));
    }
    Ok(path)
}

/// The store the plugin's `root` setting names.
fn store_root(config: &Value) -> Result<PathBuf, PluginReply> {
    setting_path(
        config,
        "root",
        ROOT_UNSET,
        "the scribe data directory, an absolute path such as /home/<user>/.scribe",
    )
}

/// Check a routine tool's `input`: `{}` (or absent).
fn routine_input(tool: &str, input: &Value) -> Result<(), PluginReply> {
    if input.is_null() {
        return Ok(());
    }
    serde_json::from_value::<RoutineInput>(input.clone())
        .map(|RoutineInput {}| ())
        .map_err(|error| failure("invalid_input", format!("{tool} input: {error}"), false))
}

/// The transcripts directory the plugin's `transcripts` setting names.
fn transcripts_dir(config: &Value) -> Result<PathBuf, PluginReply> {
    setting_path(
        config,
        "transcripts",
        TRANSCRIPTS_UNSET,
        "Claude Code's projects directory, an absolute path such as /home/<user>/.claude/projects",
    )
}

/// The reply for a routine command's result.
fn routine_reply(command: &'static str, result: Result<Output, CliError>) -> PluginReply {
    match result {
        Ok(Output::Scan(report)) => PluginReply::Scan(report),
        Ok(_) => failure(
            "internal_error",
            format!("{command} returned no report"),
            false,
        ),
        Err(err) => routine_error(&err),
    }
}

/// The routine's [`Context`] over the plugin's `root`, `codex_home` and
/// `antigravity_home` settings, or the reply that refuses them.
fn routine_context(config: &Value, transcripts: Transcripts) -> Result<Context, PluginReply> {
    let root = store_root(config)?;
    let codex_home = codex_home(config)?;
    let antigravity_home = antigravity_home(config)?;
    let transcripts_empty = config
        .get("transcripts")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .is_empty();
    let (transcripts, only) = match transcripts {
        Transcripts::Fixed(dir) => (dir, None),
        Transcripts::CodexFallback => match transcripts_dir(config) {
            Ok(dir) => (Some(dir), None),
            Err(_) if transcripts_empty && codex_home.is_some() => {
                (None, Some(scribe_core::Provider::Codex))
            }
            Err(_) if transcripts_empty && antigravity_home.is_some() => {
                (None, Some(scribe_core::Provider::Antigravity))
            }
            Err(reply) => return Err(reply),
        },
    };
    let routine = Context::at(root, transcripts)
        .for_plugin()
        .with_codex_home(codex_home)
        .with_antigravity_home(antigravity_home);
    Ok(match only {
        Some(provider) => routine.with_provider(provider),
        None => routine,
    })
}

/// The failure reply for `err`; `retryable` is the caller's retry rule.
fn error_reply(err: &CliError, retryable: bool) -> PluginReply {
    failure(err.code(), message_of(err), retryable)
}

/// The failure reply for a routine's `err`: retryable only when the store
/// itself was locked.
fn routine_error(err: &CliError) -> PluginReply {
    error_reply(
        err,
        matches!(err.core_error(), Some(scribe_core::Error::Locked { .. })),
    )
}

/// The crew the setting `key` names, `haiku` when it is unset or blank.
fn crew_setting<'a>(config: &'a Value, key: &str) -> &'a str {
    crew_or(config, key, "haiku")
}

/// The crew the setting `key` names, `default` when it is unset or blank.
fn crew_or<'a>(config: &'a Value, key: &str, default: &'a str) -> &'a str {
    config
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or(default)
}

/// The `session_distill_crews` pool, or `None` when it is unset or empty
/// and the single `session_distill_crew` distills every window.
fn distill_pool(config: &Value) -> Result<Option<CrewPool>, PluginReply> {
    let refuse = |reason: &str| {
        failure(
            "not_configured",
            format!(
                "set [plugins.scribe] session_distill_crews to [] or a crew pool such as [\"haiku:50\", \"luna:50\"]: {reason}"
            ),
            false,
        )
    };
    let entries = match config.get("session_distill_crews") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(entries)) => entries
            .iter()
            .map(|entry| entry.as_str().map(str::to_owned))
            .collect::<Option<Vec<String>>>()
            .ok_or_else(|| refuse("each entry is a string"))?,
        Some(_) => return Err(refuse("the setting is a list of strings")),
    };
    CrewPool::parse(&entries).map_err(|reason| refuse(&reason))
}

/// Whether a window whose first attempt failed retries once on the
/// alternate crew: a pure decision, no store access. A bound window never
/// does: its only crew is its own provider's.
fn session_pass_failover(input: Value, bound: bool) -> PluginReply {
    let input = if input.is_null() {
        serde_json::json!({})
    } else {
        input
    };
    match serde_json::from_value::<FailoverInput>(input) {
        Ok(mut input) => {
            if bound {
                input.crew = None;
            }
            PluginReply::Data(serde_json::json!(failover(input)))
        }
        Err(error) => failure(
            "invalid_input",
            format!("session-pass-failover input: {error}"),
            false,
        ),
    }
}

fn session_pass(
    verb: &str,
    input: Value,
    config: &Value,
    binding: Option<&ProviderBinding>,
) -> PluginReply {
    let prepare = verb == "session-pass-prepare" || verb == "session-rebuild-prepare";
    let pool = if prepare && binding.is_none() {
        match distill_pool(config) {
            Ok(pool) => pool,
            Err(reply) => return reply,
        }
    } else {
        None
    };
    let mut input = if input.is_null() {
        serde_json::json!({})
    } else {
        input
    };
    let abort = if verb == "session-pass-fail" {
        match input
            .as_object_mut()
            .and_then(|input| input.remove("abort"))
        {
            Some(Value::Bool(abort)) => abort,
            None => false,
            Some(_) => {
                return failure(
                    "invalid_input",
                    "session-pass-fail abort must be a boolean",
                    false,
                );
            }
        }
    } else {
        false
    };
    let mut step = match session::pass::Step::parse(verb, input) {
        Ok(step) => step,
        Err(err) => return failure("invalid_input", message_of(&err), false),
    };
    if let (Some(binding), Some(routing)) = (binding, step.apply_routing())
        && let Err(reply) = binding.check_apply(&routing)
    {
        return reply;
    }
    if let Some(binding) = binding {
        step.bind_providers(binding.providers());
    }
    let routine = match routine_context(config, Transcripts::CodexFallback) {
        Ok(routine) => routine,
        Err(reply) => return reply,
    };
    match step.run(&routine) {
        Ok((value, _)) if abort => {
            let message = value["pass"]["session"].as_str().map_or_else(
                || "the session distillation activity failed".to_owned(),
                |id| format!("the distillation activity failed for session {id}"),
            );
            let code = match value["pass"]["error_code"].as_str() {
                Some("model_timeout") => "model_timeout",
                Some("model_unavailable") => "model_unavailable",
                Some("model_malformed") => "model_malformed",
                _ => "model_failed",
            };
            failure(code, message, false)
        }
        Ok((mut value, provider)) => {
            if prepare && let Some(binding) = binding {
                // The window's stored provider picks its one crew; a window
                // needing a model with no provider, or one whose provider has
                // no crew, is refused before any model call. An empty crew
                // would let Orbit fall back to the run's crew, so it is
                // written only when no model runs.
                let crew = match (value["needs_model"] == true, provider) {
                    (false, _) => "",
                    (true, Some(provider)) => match binding.crew(provider) {
                        Ok(crew) => crew,
                        Err(reply) => return reply,
                    },
                    (true, None) => {
                        return failure(
                            "not_configured",
                            "the prepared window names no transcript provider",
                            false,
                        );
                    }
                };
                value["session_distill_crew"] = Value::String(crew.to_owned());
                value["session_header_crew"] = Value::String(crew.to_owned());
                if verb == "session-pass-prepare" {
                    value["session_distill_alternate_crew"] = Value::Null;
                }
            } else if prepare {
                // Each window draws from the pool on its own sealed basis, so
                // a replayed prepare draws the same crews.
                let draw = pool.as_ref().map_or_else(
                    || CrewDraw {
                        first: crew_setting(config, "session_distill_crew").to_owned(),
                        alternate: None,
                    },
                    |pool| pool.draw(&value["basis"].to_string()),
                );
                value["session_distill_crew"] = Value::String(draw.first);
                value["session_header_crew"] =
                    Value::String(crew_setting(config, "session_header_crew").to_owned());
                if verb == "session-pass-prepare" {
                    value["session_distill_alternate_crew"] = serde_json::json!(draw.alternate);
                }
            }
            PluginReply::Data(value)
        }
        Err(err) => session_pass_error(err),
    }
}

/// The failure reply for a session pass step's `err`: a usage error is
/// `invalid_input`, and any error carrying the `store_locked` code is
/// retryable, whether or not it is a [`CliError::Core`].
fn session_pass_error(err: CliError) -> PluginReply {
    if err.code() == "usage_error" {
        return failure("invalid_input", message_of(&err), false);
    }
    error_reply(&err, err.code() == "store_locked")
}

/// Optional explicit provider state root shared by every plugin model path.
fn codex_home(config: &Value) -> Result<Option<PathBuf>, PluginReply> {
    optional_root(
        config,
        "codex_home",
        "Codex's state directory, an absolute path such as /home/<user>/.codex",
        false,
    )
}

/// Optional Antigravity app-data directory. Empty disables discovery. A
/// non-empty value must be an absolute existing directory this process can
/// read, and not a symbolic link.
fn antigravity_home(config: &Value) -> Result<Option<PathBuf>, PluginReply> {
    optional_root(
        config,
        "antigravity_home",
        "an absolute Antigravity app-data directory such as /home/<user>/.gemini/antigravity-cli",
        true,
    )
}

/// The absolute path `key` names, or `None` when it is absent or empty.
/// `checked` also requires an existing readable directory that is not a link.
fn optional_root(
    config: &Value,
    key: &str,
    help: &str,
    checked: bool,
) -> Result<Option<PathBuf>, PluginReply> {
    match config
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    {
        Some(_) => {
            let path = setting_path(config, key, "", help)?;
            if checked {
                composition::readable_directory(&path).map_err(|err| {
                    failure(
                        "not_configured",
                        format!("set [plugins.scribe] {key} to a directory, not a symlink ({err})"),
                        false,
                    )
                })?;
            }
            Ok(Some(path))
        }
        None => Ok(None),
    }
}

fn consistency_scan(input: &Value, config: &Value) -> PluginReply {
    if let Err(reply) = routine_input("scribe.consistency-scan", input) {
        return reply;
    }
    let routine = match routine_context(config, Transcripts::Fixed(None)) {
        Ok(routine) => routine,
        Err(reply) => return reply,
    };
    let result = consistency::scan(&routine);
    routine_reply(consistency::COMMAND, result)
}

fn memory_refresh_prepare(input: &Value, config: &Value) -> PluginReply {
    use scribe_core::app::memory::{self, Command, Outcome};
    if let Err(reply) = routine_input("scribe.memory-refresh-prepare", input) {
        return reply;
    }
    let routine = match routine_context(config, Transcripts::Fixed(None)) {
        Ok(routine) => routine,
        Err(reply) => return reply,
    };
    match memory::exec(&routine, Command::Prepare) {
        Ok(Outcome::Prepared(prepared)) => match serde_json::to_value(prepared) {
            Ok(mut value) => {
                value["crew"] = serde_json::json!(crew_setting(config, "profile_refresh_crew"));
                PluginReply::Data(value)
            }
            Err(err) => failure(
                "internal_error",
                format!("cannot encode prepared refresh: {err}"),
                false,
            ),
        },
        Ok(_) => failure(
            "internal_error",
            "unexpected memory refresh prepare result",
            false,
        ),
        Err(err) => routine_error(&CliError::from(err)),
    }
}

fn memory_refresh_apply(input: &Value, config: &Value) -> PluginReply {
    use scribe_core::app::memory::{
        self, ApplyRefreshOutcome, ApplyRefreshRequest, Command, Outcome, masked_parse_error,
    };
    // Classify the input before refusing an unset store root, so a malformed
    // input is `invalid_input` whether or not the root is set. Masking needs
    // the routine context, so fall back to line and column only when the
    // context itself is refused.
    let parsed = serde_json::from_value::<ApplyRefreshRequest>(input.clone());
    let routine = match routine_context(config, Transcripts::Fixed(None)) {
        Ok(routine) => routine,
        Err(reply) => {
            return match parsed {
                Ok(_) => reply,
                Err(err) => failure(
                    "invalid_input",
                    format!(
                        "scribe.memory-refresh-apply input: invalid JSON at line {} column {}",
                        err.line(),
                        err.column()
                    ),
                    false,
                ),
            };
        }
    };
    let request: ApplyRefreshRequest = match parsed {
        Ok(value) => value,
        Err(err) => {
            return failure(
                "invalid_input",
                format!(
                    "scribe.memory-refresh-apply input: {}",
                    masked_parse_error(&routine, &err)
                ),
                false,
            );
        }
    };
    let command = Command::Apply {
        request: Box::new(request),
        routine: true,
    };
    match memory::exec(&routine, command) {
        Ok(Outcome::Applied(outcome)) => match *outcome {
            ApplyRefreshOutcome::Written(written) => PluginReply::Data(serde_json::json!({
                "status": "written",
                "result": "written",
                "revision": written.revision,
                "sessions": written.sessions,
                "backlog": written.backlog,
                "milestones": written.milestones,
                "removed": written.removed,
                "code": null,
                "correction": null,
            })),
            ApplyRefreshOutcome::Retry { code, correction } => {
                PluginReply::Data(serde_json::json!({
                    "status": "retry",
                    "result": null,
                    "revision": null,
                    "sessions": 0,
                    "backlog": 0,
                    "milestones": [],
                    "removed": [],
                    "code": code,
                    "correction": correction,
                }))
            }
        },
        Ok(_) => failure(
            "internal_error",
            "unexpected memory refresh apply result",
            false,
        ),
        Err(err) => routine_error(&CliError::from(err)),
    }
}

/// The portrait reader's crew: `portrait_crew`, `sonnet` when unset
/// (docs/design/portrait/2_design.md §2).
fn portrait_crew(config: &Value) -> &str {
    crew_or(config, "portrait_crew", "sonnet")
}

/// Draw the portrait's sample. It reads every provider's transcripts the
/// settings name, since a sampled turn's reply comes from its own session's
/// transcript.
fn portrait_prepare(input: &Value, config: &Value) -> PluginReply {
    use scribe_core::app::memory::{self, Command, Outcome};
    if let Err(reply) = routine_input("scribe.portrait-prepare", input) {
        return reply;
    }
    let routine = match routine_context(config, Transcripts::CodexFallback) {
        Ok(routine) => routine,
        Err(reply) => return reply,
    };
    match memory::exec(&routine, Command::PortraitPrepare) {
        Ok(Outcome::PortraitPrepared(prepared)) => {
            let mut value = crate::output::portrait_prepared(&prepared);
            value["crew"] = Value::String(portrait_crew(config).to_owned());
            PluginReply::Data(value)
        }
        Ok(_) => failure(
            "internal_error",
            "unexpected portrait prepare result",
            false,
        ),
        Err(err) => routine_error(&CliError::from(err)),
    }
}

/// Check the reader's answer and replace `memory/portrait.md`, or return the
/// first refusal's correction.
fn portrait_apply(input: &Value, config: &Value) -> PluginReply {
    use scribe_core::app::memory::{self, Command, Outcome, PortraitApplyRequest};
    let request: PortraitApplyRequest = match serde_json::from_value(input.clone()) {
        Ok(value) => value,
        Err(err) => {
            return failure(
                "invalid_input",
                format!("scribe.portrait-apply input: {err}"),
                false,
            );
        }
    };
    let routine = match routine_context(config, Transcripts::Fixed(None)) {
        Ok(routine) => routine,
        Err(reply) => return reply,
    };
    let command = Command::PortraitApply {
        request: Box::new(request),
    };
    match memory::exec(&routine, command) {
        Ok(Outcome::PortraitApplied(applied)) => {
            PluginReply::Data(crate::output::portrait_applied(&applied))
        }
        Ok(_) => failure("internal_error", "unexpected portrait apply result", false),
        Err(err) => routine_error(&CliError::from(err)),
    }
}

/// `err` with its cause chain, as `report_error` folds it.
fn message_of(err: &CliError) -> String {
    let mut message = err.to_string();
    let mut source = std::error::Error::source(err);
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

fn group_close(input: &Value, config: &Value, apply: bool) -> PluginReply {
    use scribe_core::app::group::{self, Command, GroupCloseInput, Outcome};
    let input: GroupCloseRequest = match serde_json::from_value(input.clone()) {
        Ok(value) => value,
        Err(err) => return failure("invalid_input", format!("group close input: {err}"), false),
    };
    if apply && (input.summary.is_none() || input.evidence_sha256.is_none()) {
        return failure(
            "invalid_input",
            "summary and evidence_sha256 are required for apply",
            false,
        );
    }
    let routine = match routine_context(config, Transcripts::Fixed(transcripts_dir(config).ok())) {
        Ok(routine) => routine.with_provider(input.provider),
        Err(reply) => return reply,
    };
    let command = if apply {
        Command::Close(GroupCloseInput {
            session: Some(input.session),
            id: input.group,
            quote: input.quote,
            provider: input.provider,
            summary: input.summary,
            if_evidence: input.evidence_sha256,
        })
    } else {
        Command::Evidence {
            session: Some(input.session),
            id: input.group,
            quote: input.quote,
            provider: input.provider,
        }
    };
    match group::exec(&routine, command) {
        Ok(Outcome::Evidence(mut value)) => {
            value["crew"] = serde_json::json!(crew_setting(config, "group_summary_crew"));
            PluginReply::Data(value)
        }
        Ok(Outcome::Written(value)) => {
            PluginReply::Data(serde_json::json!({"group": value.group, "changed": value.changed}))
        }
        Ok(_) => failure("internal_error", "unexpected group close result", false),
        Err(err) => error_reply(&CliError::from(err), false),
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "unit tests stage host directories for the antigravity_home checks"
    )]

    use serde_json::json;

    use super::*;

    struct RestoreMode<'a>(&'a std::path::Path, std::fs::Permissions);

    impl Drop for RestoreMode<'_> {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(self.0, self.1.clone());
        }
    }

    fn locked() -> scribe_core::Error {
        scribe_core::Error::Locked {
            path: PathBuf::from("/store/scribe.db"),
            holder: String::from("another scribe"),
            waited_ms: 5,
        }
    }

    fn retryable(reply: PluginReply) -> bool {
        let PluginReply::Error(error) = reply else {
            panic!("expected an error reply");
        };
        error.retryable
    }

    fn step_locked() -> CliError {
        CliError::from(scribe_core::CommandError::SessionPassStep {
            code: "store_locked",
            message: String::from("store locked"),
        })
    }

    fn error_code_of(reply: PluginReply) -> String {
        let PluginReply::Error(error) = reply else {
            panic!("expected an error reply");
        };
        error.code.to_string()
    }

    fn envelope_for(tool: &str) -> Vec<u8> {
        json!({
            "schema_version": 1, "tool": tool, "input": {},
            "context": {"config": {}}
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn every_served_verb_reaches_a_handler_and_nothing_else_does() {
        for verb in SERVED_VERBS {
            let reply = call(&envelope_for(&format!("{NAMESPACE}.{verb}")));
            if let PluginReply::Error(error) = reply {
                assert_ne!(
                    error.code, "unknown_tool",
                    "{verb} is listed but not served"
                );
            }
        }
        let unknown = call(&envelope_for("scribe.session-pass"));
        assert_eq!(error_code_of(unknown), "unknown_tool");
    }

    /// The upgrade command installs from a copy Orbit accepts: named
    /// `.orbit-plugin`, made outside the repository, never the checkout path
    /// itself.
    fn assert_upgrade_source_is_outside_the_repository(message: &str) {
        assert!(message.contains("mktemp -d"), "{message}");
        assert!(
            message.contains("cp -R <scribe checkout>/plugin/.orbit-plugin"),
            "{message}"
        );
        assert!(
            message.contains("orbit plugin upgrade scribe \"$PLUGIN_SRC\""),
            "{message}"
        );
        assert!(
            !message.contains("upgrade scribe <scribe checkout>"),
            "{message}"
        );
        assert!(
            message.contains("workspace that owns the scribe routines"),
            "{message}"
        );
    }

    #[test]
    fn the_unknown_tool_message_names_the_served_tools_and_the_upgrade_step() {
        let message = unknown_tool_message("scribe.session-pass");
        assert!(message.starts_with("scribe.session-pass is not a scribe tool"));
        for verb in SERVED_VERBS {
            assert!(message.contains(&format!("{NAMESPACE}.{verb}")), "{verb}");
        }
        assert!(message.contains("orbit plugin upgrade scribe"), "{message}");
        assert_upgrade_source_is_outside_the_repository(&message);
        assert!(message.contains(env!("CARGO_PKG_VERSION")), "{message}");
    }

    #[test]
    fn a_routine_error_is_retryable_only_for_a_locked_core_store() {
        assert!(retryable(routine_error(&CliError::Core(locked()))));
        assert!(!retryable(routine_error(&step_locked())));
        assert!(!retryable(routine_error(&CliError::Usage(String::from(
            "x"
        )))));
    }

    #[test]
    fn an_error_reply_carries_the_code_message_and_callers_retry_rule() {
        let err = step_locked();
        let PluginReply::Error(error) = error_reply(&err, true) else {
            panic!("expected an error reply");
        };
        assert_eq!(error.code, "store_locked");
        assert_eq!(error.message, "store locked");
        assert!(error.retryable);
        // group close passes no retry, even for a locked core store.
        assert!(!retryable(error_reply(&CliError::Core(locked()), false)));
    }

    #[test]
    fn a_session_pass_step_error_with_a_store_locked_code_is_retryable() {
        let reply = session_pass_error(step_locked());
        assert!(retryable(reply));
        let reply = session_pass_error(CliError::Core(locked()));
        assert!(retryable(reply));
        let PluginReply::Error(error) = session_pass_error(CliError::Usage(String::from("bad")))
        else {
            panic!("expected an error reply");
        };
        assert_eq!(error.code, "invalid_input");
        assert!(!error.retryable);
    }

    #[test]
    fn a_blank_or_missing_crew_setting_is_haiku() {
        let config = json!({"a": "sonnet", "b": "  ", "c": 7});
        assert_eq!(crew_setting(&config, "a"), "sonnet");
        assert_eq!(crew_setting(&config, "b"), "haiku");
        assert_eq!(crew_setting(&config, "c"), "haiku");
        assert_eq!(crew_setting(&config, "d"), "haiku");
    }

    #[test]
    fn the_routine_context_needs_a_configured_store() {
        let config = json!({"root": "/var/tmp"});
        let Err(PluginReply::Error(error)) = routine_context(&config, Transcripts::Fixed(None))
        else {
            panic!("an unset root is refused with an error reply");
        };
        assert_eq!(error.code, "not_configured");
    }

    #[test]
    fn session_pass_falls_back_to_codex_only_when_transcripts_is_empty() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let root = dir.join("root");
        let codex = dir.join("codex");
        let both = json!({"root": root, "codex_home": codex});
        let routine = routine_context(&both, Transcripts::CodexFallback).unwrap();
        assert_eq!(routine.provider(), scribe_core::Provider::Codex);
        let no_codex = json!({"root": root});
        assert!(routine_context(&no_codex, Transcripts::CodexFallback).is_err());
        let relative = json!({"root": root, "codex_home": codex, "transcripts": "rel"});
        assert!(routine_context(&relative, Transcripts::CodexFallback).is_err());
        let set = json!({"root": root, "transcripts": dir});
        let routine = routine_context(&set, Transcripts::CodexFallback).unwrap();
        assert_eq!(routine.provider(), scribe_core::Provider::ClaudeCode);
    }

    fn error_code(reply: Result<Context, PluginReply>) -> String {
        let Err(PluginReply::Error(error)) = reply else {
            panic!("expected an error reply");
        };
        assert_eq!(error.code, "not_configured");
        error.code.to_owned()
    }

    #[test]
    fn antigravity_home_alone_wires_the_context_and_empty_roots_stay_unconfigured() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let agy = temp.path().join("agy");
        std::fs::create_dir(&agy).unwrap();
        let only = json!({
            "root": root,
            "transcripts": "",
            "codex_home": "",
            "antigravity_home": agy,
        });
        let routine = routine_context(&only, Transcripts::CodexFallback).unwrap();
        assert_eq!(routine.provider(), scribe_core::Provider::Antigravity);
        assert_eq!(routine.transcripts(), Some(agy.as_path()));

        let both = json!({
            "root": root,
            "transcripts": "",
            "codex_home": temp.path().join("codex"),
            "antigravity_home": agy,
        });
        let routine = routine_context(&both, Transcripts::CodexFallback).unwrap();
        assert_eq!(routine.provider(), scribe_core::Provider::Codex);
        assert_eq!(
            routine
                .with_provider(scribe_core::Provider::Antigravity)
                .transcripts(),
            Some(agy.as_path())
        );

        for config in [
            json!({
                "root": root,
                "transcripts": "",
                "codex_home": "",
                "antigravity_home": "",
            }),
            json!({"root": root}),
        ] {
            assert_eq!(
                error_code(routine_context(&config, Transcripts::CodexFallback)),
                "not_configured"
            );
        }
    }

    #[test]
    #[cfg(unix)]
    fn antigravity_home_fails_closed_on_relative_missing_linked_and_unreadable_paths() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let refuse = |home: &std::path::Path| {
            let config = json!({"root": root, "transcripts": "", "antigravity_home": home});
            error_code(routine_context(&config, Transcripts::CodexFallback))
        };
        assert_eq!(refuse(std::path::Path::new("rel")), "not_configured");
        assert_eq!(refuse(&temp.path().join("missing")), "not_configured");

        let file = temp.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(refuse(&file), "not_configured");

        let real = temp.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = temp.path().join("link");
        symlink(&real, &link).unwrap();
        assert_eq!(refuse(&link), "not_configured");

        let closed = temp.path().join("closed");
        std::fs::create_dir(&closed).unwrap();
        let mode = std::fs::metadata(&closed).unwrap().permissions();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore = RestoreMode(&closed, mode);
        assert_eq!(refuse(&closed), "not_configured");
    }

    #[test]
    #[cfg(unix)]
    fn antigravity_home_refuses_a_trailing_component_symlink_and_accepts_a_directory() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let real = temp.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = temp.path().join("link");
        symlink(&real, &link).unwrap();

        let with_suffix = |path: &std::path::Path, suffix: &str| {
            let mut suffixed = path.as_os_str().to_owned();
            suffixed.push(suffix);
            std::path::PathBuf::from(suffixed)
        };
        let accept = |home: &std::path::Path| {
            let config = json!({"root": root, "transcripts": "", "antigravity_home": home});
            let routine = routine_context(&config, Transcripts::CodexFallback).unwrap();
            assert_eq!(routine.provider(), scribe_core::Provider::Antigravity);
            assert_eq!(routine.transcripts(), Some(home));
        };
        accept(&real);
        accept(&with_suffix(&real, "/"));
        accept(&with_suffix(&real, "/."));

        for suffix in ["/", "/.", "//"] {
            let slashed_link = with_suffix(&link, suffix);
            let config = json!({"root": root, "transcripts": "", "antigravity_home": slashed_link});
            assert_eq!(
                error_code(routine_context(&config, Transcripts::CodexFallback)),
                "not_configured",
                "a symlink written as <link>{suffix} is refused"
            );
            assert_eq!(
                composition::readable_directory(&slashed_link)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::InvalidInput,
                "readable_directory refuses <link>{suffix} as InvalidInput"
            );
        }
    }
}
