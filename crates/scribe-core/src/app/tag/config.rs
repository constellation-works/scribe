//! The configuration as the commands read it: `config.toml` parsed
//! (`crate::config`), with the store tags merged in, config claiming names
//! and aliases first.

use super::rule::tag::MergeStore;
use crate::config::Config;
use crate::store::refusal;
use crate::store::repository::{Access, Tags};
use crate::{Result, TagDef, TagTable, WriteRefusal};

/// The config reads on the store's tags handle.
pub trait ConfigReads {
    /// The config, with the store tags merged in.
    ///
    /// # Errors
    ///
    /// The config's and the store's read errors.
    fn config(&self) -> Result<Config>;

    /// The config as `config.toml` (or the shipped defaults) holds it,
    /// without the store tags.
    ///
    /// # Errors
    ///
    /// The config's read errors.
    fn configured(&self) -> Result<Config>;

    /// The tag a word names (its name or an alias, as `#scribe` resolves
    /// it) with its effective definition, capture rules included, and where
    /// it is defined: `config` (config.toml or the shipped defaults) or
    /// `store` (`tags.json`). Read-only: no lock, no write.
    ///
    /// # Errors
    ///
    /// `tag_not_found` when no tag has that name or alias; a bad config or
    /// store file as when loading either.
    fn definition(&self, word: &str) -> Result<(TagDef, &'static str)>;
}

impl<A: Access> ConfigReads for Tags<'_, A> {
    fn config(&self) -> Result<Config> {
        let mut config = self.configured()?;
        config.tags = merge_tags(self, &config.tags)?.0;
        Ok(config)
    }

    fn configured(&self) -> Result<Config> {
        crate::config::load(self.config_text()?)
    }

    fn definition(&self, word: &str) -> Result<(TagDef, &'static str)> {
        let configured = self.configured()?.tags;
        let (table, _) = merge_tags(self, &configured)?;
        table
            .resolve(word)
            .map(|def| {
                let source = if configured.get(&def.name).is_some() {
                    "config"
                } else {
                    "store"
                };
                (def.clone(), source)
            })
            .ok_or_else(|| {
                refusal(
                    WriteRefusal::TagNotFound,
                    "no tag has that name or alias; see scribe entry tag list",
                )
            })
    }
}

impl crate::composition::Context {
    /// The store configuration.
    ///
    /// # Errors
    ///
    /// When the store or `config.toml` cannot be read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn config(&self) -> Result<Config, crate::CommandError> {
        Ok(self.store().read().tags().config()?)
    }
}

/// Merge routing definitions, letting config claim names and aliases first.
fn merge_tags<A: Access>(
    tags: &Tags<'_, A>,
    configured: &TagTable,
) -> Result<(TagTable, Vec<String>)> {
    configured
        .merge_store(&tags.all()?)
        .map_err(|error| refusal(WriteRefusal::TagConflict, error.to_string()))
}

/// The stored config and the redactor it builds. `port` is the caller's
/// error variant for a redactor that cannot be built.
pub(crate) fn config_and_redactor<P, E: From<crate::Error>>(
    ctx: &crate::runtime::Ctx<'_, P>,
    port: fn(P) -> E,
) -> Result<(Config, crate::Redactor), E> {
    let config = ctx.store.read().tags().config()?;
    let redactor = ctx.redaction.redactor(&config).map_err(port)?;
    Ok((config, redactor))
}

/// The redactor for the stored config, as the record writes build it.
pub(crate) fn redactor<E>(
    ctx: &crate::runtime::Ctx<'_, E>,
) -> Result<crate::Redactor, crate::runtime::error::WriteError<E>> {
    Ok(config_and_redactor(ctx, crate::runtime::error::WriteError::Port)?.1)
}
