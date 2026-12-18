//! `scribe memory forget` (2_design.md §15.5): an audited write.

use super::Error;
use super::verb::{MemoryVerbs, reject_portrait_forget};
use crate::runtime::Ctx;
use crate::{AuthorName, MemoryShown};

/// `memory forget`: forget the item `id` for good, only when `confirm`.
///
/// # Errors
///
/// [`Error::ConfirmRequired`] without `confirm` (an `id` that does
/// not exist refuses first), else a refusal or a store error.
pub fn forget<E>(
    ctx: &Ctx<'_, E>,
    id: &str,
    author: AuthorName,
    confirm: bool,
) -> Result<MemoryShown, Error<E>> {
    // Reject the reserved file before the confirmation probe so both forms
    // give the same actionable explanation without reading or changing it.
    reject_portrait_forget(id)?;
    if !confirm {
        // Names the file, or refuses one that does not exist.
        let memory = ctx.store.read().memory();
        let shown = match memory.file(id) {
            Ok(shown) => shown,
            // A retired file whose text is kept in history can still be
            // forgotten.
            Err(source) if source.code() == "memory_not_found" => match memory.archived(id)? {
                Some(row) => MemoryShown::Archived(row),
                None => return Err(source.into()),
            },
            Err(error) => return Err(error.into()),
        };
        return Err(Error::ConfirmRequired(Box::new(shown)));
    }
    Ok(ctx.store.forget_memory(id, author, ctx.clock.now())?)
}
