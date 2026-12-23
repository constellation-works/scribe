//! The `tag` app: configured and store tags (`scribe tag`).
//!
//! `list` and `show` read only; `add` and `update` write an agent's store
//! tag without changing config.toml.

mod add;
mod config;
mod list;
pub(crate) mod rule;
mod show;
#[cfg(test)]
mod tests;
mod update;
mod verb;

use crate::composition::{Context, execute};
use crate::runtime::audit::{AuditMeta, AuditSubject, Audited, Line};
use crate::runtime::error::CommandError;
use crate::runtime::error::WriteError;
use crate::runtime::{Ctx, PortError};
use crate::{AuthorName, StoreTag, TagName, TagPatch};

pub use add::TagAddInput;
pub use config::ConfigReads;
pub(crate) use config::{config_and_redactor, redactor};
pub use list::{TagList, list_tags};
pub use rule::check_agent_author;
pub(crate) use rule::patch;
pub use show::Shown;

#[cfg(any(test, feature = "test-support"))]
pub use verb::TagVerbs;

/// A `tag` command.
pub enum Command {
    /// `tag list`.
    List,
    /// `tag show <tag>`.
    Show(String),
    /// `tag add`.
    Add(TagAddInput),
    /// `tag update`.
    Update {
        /// The store tag.
        name: TagName,
        /// What changes.
        patch: TagPatch,
        /// The agent updating it.
        author: AuthorName,
    },
}

impl Command {
    /// What the audit log records for this command, or `None` when it is
    /// not audited: a read writes nothing, not even an audit line (STD-01
    /// R31). Exhaustive, so a new command cannot compile without deciding
    /// (STD-02 R27).
    #[must_use]
    pub fn audit(&self) -> Option<AuditMeta> {
        match self {
            Self::List | Self::Show(_) => None,
            Self::Add(_) => Some(AuditMeta {
                command: "entry tag add",
                mode: crate::runtime::audit::Mode::Single,
            }),
            Self::Update { .. } => Some(AuditMeta {
                command: "entry tag update",
                mode: crate::runtime::audit::Mode::Items,
            }),
        }
    }

    /// The canonical tag when it exists and the author making the change.
    #[must_use]
    pub fn subject(&self, ctx: &Context) -> AuditSubject {
        let (name, author) = match self {
            Self::List | Self::Show(_) => return AuditSubject::default(),
            Self::Add(input) => (&input.name, &input.author),
            Self::Update { name, author, .. } => (name, author),
        };
        AuditSubject {
            target: show::show(&ctx.core(), name.as_str())
                .ok()
                .map(|shown| shown.def.name.to_string()),
            author: Some(author.as_str().to_owned()),
        }
    }
}

/// What a `tag` command returns.
pub enum Outcome {
    /// The tags.
    List(TagList),
    /// One tag.
    Show(Box<Shown>),
    /// The tag added.
    Added(Box<StoreTag>),
    /// The tag, and whether this changed it.
    Updated(Box<StoreTag>, bool),
}

/// A write names its tag when it changed it, and writes no line when it did
/// not.
impl Audited for Outcome {
    fn lines(&self) -> Vec<Line> {
        match self {
            Self::Added(tag) => vec![Line::success(Some(tag.name.to_string()))],
            Self::Updated(tag, changed) => Line::written(Some(tag.name.to_string()), *changed),
            // Reads: never audited (STD-01 R31).
            Self::List(_) | Self::Show(_) => vec![Line::success(None)],
        }
    }
}

/// Why a `tag` command did not run.
pub type Error<E> = WriteError<E>;

/// Say that `scribe tag` moved. The old spelling still works for one release
/// (STD-01 R35).
pub fn warn_moved() {
    tracing::warn!("'scribe tag' is deprecated since 0.9.0; use 'scribe entry tag'");
}

/// Dispatch the command through the kit with its declared audit policy.
///
/// # Errors
///
/// [`Error`]: a refusal, the redactor, or a store error.
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError> {
    let audit = crate::composition::declare_audit(ctx, command.audit(), || command.subject(ctx))?;
    execute(ctx, audit, |_handle| Ok(run(&ctx.core(), command)?))
}

/// Run `command` against `ctx`: dispatch only.
pub(crate) fn run<E: PortError>(ctx: &Ctx<'_, E>, command: Command) -> Result<Outcome, Error<E>> {
    Ok(match command {
        Command::List => Outcome::List(list::list(ctx)?),
        Command::Show(word) => Outcome::Show(Box::new(show::show(ctx, &word)?)),
        Command::Add(input) => Outcome::Added(Box::new(add::add(ctx, input)?)),
        Command::Update {
            name,
            patch,
            author,
        } => {
            let (tag, changed) = update::update(ctx, &name, patch, author)?;
            Outcome::Updated(Box::new(tag), changed)
        }
    })
}
