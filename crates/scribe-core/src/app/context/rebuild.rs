//! Rebuild from retained bytes only. The complete stage survives interrupted publication.

use scribe_store::catalog::CatalogPassage;
use scribe_tools::anchor;
use std::path::PathBuf;

use super::Outcome;
use crate::app::tag::ConfigReads;
use crate::{CommandError, Store};

pub(super) fn rebuild(store: &Store, path: Option<PathBuf>) -> Result<Outcome, CommandError> {
    let path = path.or(store.read().tags().configured()?.anchor_manifest);
    let manifest = path
        .as_deref()
        .map(anchor::read_manifest)
        .transpose()
        .map_err(|error| CommandError::Usage(error.to_string()))?;
    let (inventory, staged) = store.write(|tx| tx.catalog().prepare_rebuild(manifest.as_ref()))?;
    #[cfg(test)]
    checkpoint(Checkpoint::Prepared);
    let stale = || crate::Error::CatalogInput("sources changed during rebuild; retry");
    let generation = if let Some(generation) = staged {
        generation
    } else {
        let passages: Vec<_> = inventory
            .sources
            .iter()
            .map(|source| {
                let mut anchors = anchor::scan(&source.text, &source.scope);
                if let Some(named) = &manifest {
                    anchors.extend(anchor::scan_declared(&source.text, &source.scope, named));
                }
                CatalogPassage {
                    source: source.clone(),
                    window_id: source.revision.clone(),
                    anchors,
                }
            })
            .collect();
        store
            .write(|tx| tx.catalog().stage(&inventory, &passages))?
            .ok_or_else(stale)?
    };
    #[cfg(test)]
    checkpoint(Checkpoint::Staged);
    if !store.write(|tx| tx.catalog().publish(generation))? {
        return Err(stale().into());
    }
    Ok(Outcome::Rebuilt {
        layer: "anchors",
        generation,
        sources: inventory.sources.len(),
        resumed: staged.is_some(),
    })
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Checkpoint {
    Prepared,
    Staged,
}

#[cfg(test)]
type CheckpointAction = Option<(Checkpoint, Box<dyn FnOnce()>)>;

#[cfg(test)]
thread_local! {
    static CHECKPOINT: std::cell::RefCell<CheckpointAction> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(super) fn on_checkpoint(point: Checkpoint, action: impl FnOnce() + 'static) {
    CHECKPOINT.with_borrow_mut(|slot| {
        *slot = Some((point, Box::new(action)));
    });
}

#[cfg(test)]
fn checkpoint(point: Checkpoint) {
    let action = CHECKPOINT.with_borrow_mut(|slot| {
        if slot
            .as_ref()
            .is_some_and(|(expected, _)| *expected == point)
        {
            slot.take().map(|(_, action)| action)
        } else {
            None
        }
    });
    if let Some(action) = action {
        action();
    }
}
