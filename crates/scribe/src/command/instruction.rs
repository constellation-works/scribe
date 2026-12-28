//! `--session` and `--instruction`: the check that a write an agent runs on
//! the user's word is backed by a turn they typed (docs/design/0-scribe/2_design.md
//! §12.2, §12.5).
//!
//! The flags come together or not at all (a usage error, exit 2). With them,
//! the entry app's instruction check finds the session's
//! transcript on this host, reads it through the provenance check of §4.1
//! (one no-follow handle for check and read, as the action-tag quote check
//! does) and hands the bytes to the entry app's check ([`Instruction`]),
//! before the command takes the store lock. Any refusal changes nothing.

use clap::Args;
use scribe_core::SessionId;
use scribe_core::app::entry::Instruction;
use scribe_core::composition::Context;

/// The instruction a write is run on: given together or not at all.
#[derive(Debug, Args)]
pub(crate) struct InstructionArgs {
    /// Session holding the user's instruction (requires --instruction)
    #[arg(long, value_name = "ID", requires = "instruction")]
    pub(crate) session: Option<SessionId>,

    /// User's verbatim instruction from --session (requires --session)
    #[arg(long, value_name = "WORDS", requires = "session")]
    pub(crate) instruction: Option<String>,
}

impl InstructionArgs {
    /// The flags as the entry app's instruction check takes them.
    pub(crate) fn case<'a>(&'a self, ctx: &'a Context) -> Instruction<'a> {
        Instruction {
            session: self.session.as_ref(),
            quote: self.instruction.as_deref(),
            provider: ctx.provider(),
        }
    }
}
