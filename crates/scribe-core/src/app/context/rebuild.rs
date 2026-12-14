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
