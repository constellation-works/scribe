//! `scribe memory show` (2_design.md §15.4). Read-only: no lock, no audit,
//! no write.

use time::Date;

use crate::WriteRefusal;
use crate::runtime::Ctx;
use crate::store::refusal;
use crate::{MemoryShown, MemoryView, ProfileRevision, Result};

/// The id `memory show` takes for `memory/portrait.md`.
pub const PORTRAIT: &str = "portrait";

/// What `memory show` reads.
pub enum Shown {
    /// A profile revision.
    Revision(ProfileRevision),
    /// One item, or the profile.
    Item(MemoryShown),
    /// The memory block, and the day it is read on.
    Block(MemoryView, Date),
    /// `memory/portrait.md`'s text (docs/design/portrait/2_design.md §4).
    Portrait(String),
}

/// Profile revision `revision` when given, else the item `id` when given
/// (`portrait` is `memory/portrait.md`), else the memory block.
///
/// # Errors
///
/// A missing revision or item (`memory_not_found` when no portrait has been
/// written yet), or a store error.
pub fn show<E>(ctx: &Ctx<'_, E>, revision: Option<i64>, id: Option<&str>) -> Result<Shown> {
    if let Some(count) = revision {
        return Ok(Shown::Revision(
            ctx.store.read().memory().profile_revision(count)?,
        ));
    }
    if let Some(id) = id {
        if id.trim() == PORTRAIT {
            return match ctx.store.read().memory().portrait()? {
                Some(text) => Ok(Shown::Portrait(text)),
                None => Err(refusal(
                    WriteRefusal::MemoryNotFound,
                    "there is no portrait yet: memory/portrait.md is written by `orbit run job scribe-portrait`",
                )),
            };
        }
        return Ok(Shown::Item(ctx.store.read().memory().file(id)?));
    }
    Ok(Shown::Block(
        ctx.store.read().memory().view()?,
        ctx.clock.now().date(),
    ))
}
