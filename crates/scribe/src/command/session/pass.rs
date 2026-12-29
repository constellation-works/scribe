//! Arguments and JSON I/O for the session app's deterministic pass commands.

use clap::Args;
use scribe_core::app::session::{
    ActivityAnswer, ApplyInput, Basis, CatalogBeginInput, Command, FailInput, Outcome,
    PrepareInput, SessionPassInput, exec,
};
use scribe_core::composition::Context;
use scribe_core::{Provider, SessionId};
use serde_json::Value;

use super::passed;
use crate::command::{StdinError, read_stdin_bounded};
use crate::error::CliError;
use crate::output::Output;

/// Redact, flatten and bound a failure reason, as a pass report has it.
#[cfg(test)]
pub(super) use scribe_core::app::session::short_reason;

/// The most bytes a session-pass step reads from stdin.
const MAX_STEP_INPUT: u64 = 1024 * 1024;

pub(super) const PASS_EXAMPLES: &str =
    "While a provider's summaries were never turned on or off, Orbit's plugin
writes its windows. The scribe-session-pass Orbit routine ships disabled; once
enabled on a configured host it runs every five minutes, and the job can be
run by hand. It takes up to five due sessions per run and checkpoints each
window before reading the next. Once summaries are on, `scribe summary run`
writes them instead. Named sessions bypass retry backoff.

Examples:
  scribe session pass
  scribe session pass --session <id> --json
  orbit run job scribe-session-pass
  orbit run job scribe-session-pass --input 'sessions=[\"<id>\"]'";

/// Arguments to session pass.
#[derive(Debug, Args)]
pub(crate) struct PassArgs {
    /// Settle this session (bypasses backoff); prefix accepted, repeatable
    #[arg(long = "session", value_name = "ID")]
    pub(crate) sessions: Vec<SessionId>,
}

/// Parsed by both the CLI and the plugin backend before accessing a store:
/// the session-pass and session-catalog job steps.
pub(in crate::command) enum Step {
    Prepare(PrepareInput),
    Apply(Box<ApplyInput>),
    Fail(Box<FailInput>),
    CatalogBegin(CatalogBeginInput),
}

impl Step {
    pub(in crate::command) fn parse(name: &str, input: Value) -> Result<Self, CliError> {
        let invalid = |err| CliError::Usage(format!("{name} input: {err}"));
        match name {
            "session-pass-prepare" => Ok(Self::Prepare(
                serde_json::from_value(input).map_err(invalid)?,
            )),
            "session-pass-apply" => Ok(Self::Apply(Box::new(
                serde_json::from_value(input).map_err(invalid)?,
            ))),
            "session-pass-fail" => Ok(Self::Fail(Box::new(
                serde_json::from_value(input).map_err(invalid)?,
            ))),
            "session-catalog-begin" => Ok(Self::CatalogBegin(
                serde_json::from_value(input).map_err(invalid)?,
            )),
            _ => Err(CliError::Usage(format!("unknown session step {name}"))),
        }
    }

    /// The routing an apply step claims: the sealed basis's transcript
    /// provider and the crews the job says it ran. `None` for any other step.
    pub(in crate::command) fn apply_routing(&self) -> Option<ApplyRouting<'_>> {
        let Self::Apply(input) = self else {
            return None;
        };
        Some(ApplyRouting {
            provider: input.basis.as_ref().map(Basis::provider),
            bound: input.basis.as_ref().is_some_and(Basis::provider_bound),
            crews: [
                input.crew.as_deref(),
                input.header_crew.as_deref(),
                input.alternate_crew.as_deref(),
            ],
            alternate_answer: input
                .alternate_answer
                .as_ref()
                .is_some_and(ActivityAnswer::is_answered),
        })
    }

    /// Bind a pass prepare to `providers` (`session_provider_only`): its
    /// automatic selection skips other providers' sessions and its window's
    /// exclusions keep the window's own provider's records. Other steps are
    /// unchanged.
    pub(in crate::command) fn bind_providers(&mut self, providers: Vec<Provider>) {
        if let Self::Prepare(input) = self {
            input.selection.bound_providers = Some(providers);
        }
    }

    /// Run the step: its JSON output, and for a prepare step the transcript
    /// provider of the window it prepared (`None` when it prepared none).
    pub(in crate::command) fn run(
        self,
        ctx: &Context,
    ) -> Result<(Value, Option<Provider>), CliError> {
        let host = ctx.host();
        let command = match self {
            Self::Prepare(input) => Command::PassPrepare(input, host),
            Self::Apply(input) => Command::PassApply(input, host),
            Self::Fail(input) => Command::PassFail(input, host),
            Self::CatalogBegin(input) => Command::CatalogBegin(input, ctx.provider()),
        };
        let outcome = exec(ctx, command)?;
        let provider = match &outcome {
            Outcome::PassPrepared(prepared) => prepared.basis.as_ref().map(Basis::provider),
            Outcome::PassApplied(_)
            | Outcome::PassFailed(_)
            | Outcome::CatalogBegun(_)
            | Outcome::Listed(_)
            | Outcome::Health(_)
            | Outcome::Shown(_)
            | Outcome::Passed(_)
            | Outcome::Activity(_)
            | Outcome::CaughtUp(_) => None,
        };
        let value = match outcome {
            Outcome::PassPrepared(prepared) => serde_json::to_value(prepared),
            Outcome::PassApplied(applied) => serde_json::to_value(applied),
            Outcome::PassFailed(report) => Ok(serde_json::json!(report)),
            Outcome::CatalogBegun(begun) => serde_json::to_value(begun),
            Outcome::Listed(_)
            | Outcome::Health(_)
            | Outcome::Shown(_)
            | Outcome::Passed(_)
            | Outcome::Activity(_)
            | Outcome::CaughtUp(_) => {
                unreachable!("a job step returns its corresponding outcome")
            }
        };
        value
            .map(|value| (value, provider))
            .map_err(|err| CliError::Output(err.into()))
    }
}

/// What [`Step::apply_routing`] reports.
pub(in crate::command) struct ApplyRouting<'a> {
    /// The sealed basis's transcript provider; `None` for a model-free step.
    pub(in crate::command) provider: Option<Provider>,
    /// Whether the basis was prepared bound to its provider.
    pub(in crate::command) bound: bool,
    /// The first, header and alternate crews, as the job passed them.
    pub(in crate::command) crews: [Option<&'a str>; 3],
    /// Whether the job passed an alternate model's answer (a skipped
    /// alternate worker is none).
    pub(in crate::command) alternate_answer: bool,
}

pub(super) fn run(args: PassArgs, ctx: &Context) -> Result<Output, CliError> {
    let input = SessionPassInput {
        sessions: args.sessions,
        resolve: true,
        ..Default::default()
    };
    Ok(passed(exec(ctx, Command::Pass(input, ctx.host()))?, ctx))
}

pub(super) fn step_stdin(name: &str, ctx: &Context) -> Result<Output, CliError> {
    let raw = read_stdin_bounded(MAX_STEP_INPUT).map_err(|err| match err {
        StdinError::Overrun => {
            scribe_core::CommandError::Usage("pass input exceeds 1 MiB".into()).into()
        }
        StdinError::Read(source) => CliError::Read {
            what: "stdin".into(),
            source,
        },
    })?;
    let input = if raw.is_empty() && name == "session-pass-prepare" {
        serde_json::json!({})
    } else {
        serde_json::from_slice(&raw)
            .map_err(|err| scribe_core::CommandError::Usage(format!("{name} input: {err}")))?
    };
    Step::parse(name, input)?
        .run(ctx)
        .map(|(value, _)| Output::PassStep(value))
}
