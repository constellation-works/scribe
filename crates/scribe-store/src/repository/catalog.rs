//! Anchor inventories and atomic replacement generations on the protected writer.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::{Access, Catalog, ReadWrite};
use crate::catalog::{
    AnchorKey, AnchorSpan, CatalogAnchor, CatalogInventory, CatalogPassage, CatalogSource,
    DeclaredAnchorRecord, DeclaredFact, DeclaredFactRecord, DeclaredManifest,
};
use crate::digest::prompt_sha256;
use crate::driver::sqlite::{Conn, SqlFailure, db_error};
use crate::{Error, Result};

impl<Mode: Access> Catalog<'_, Mode> {
    /// Visible generation and invalidation epoch, absent before V27 or first publication.
    ///
    /// # Errors
    /// Propagates database read failures.
    pub fn generation(&self) -> Result<Option<(i64, i64)>> {
        Ok(Mode::read_context(&self.context)
            .read_db(|conn, version, path| {
                if version < 27 {
                    return Ok(None);
                }
                conn.query_row(
                    "SELECT visible, epoch FROM catalog_generations",
                    [],
                    |row| {
                        let visible = row.get::<_, i64>(0)?;
                        Ok((visible != 0).then_some((visible, row.get(1)?)))
                    },
                )
                .map_err(|error| db_error("read anchor generation in", path, error))
            })?
            .flatten())
    }

    /// Inventory eligible stored sources in one read snapshot, with no writes.
    ///
    /// # Errors
    /// The store's read errors, or an unavailable anchor schema.
    pub fn inventory(&self) -> Result<CatalogInventory> {
        let read = Mode::read_context(&self.context);
        Ok(read
            .read_db(|conn, _, path| inventory(conn, path))?
            .unwrap_or_default())
    }

    /// Exact declared names and their file/revision citations.
    ///
    /// # Errors
    /// The store's read errors.
    pub fn declarations(&self) -> Result<Vec<DeclaredAnchorRecord>> {
        Mode::read_context(&self.context).read_or_empty(|conn, path| {
            let fail = |error| db_error("read declared anchors from", path, error);
            let mut statement = conn
                .prepare(
                    "SELECT manifest_path, manifest_revision, entity_id, scope, exact_name
                 FROM declared_anchors ORDER BY manifest_path, scope, entity_id,
                 exact_name",
                )
                .map_err(fail)?;
            statement
                .query_map([], |row| {
                    Ok(DeclaredAnchorRecord {
                        path: row.get(0)?,
                        revision: row.get(1)?,
                        key: AnchorKey {
                            kind: "declared".to_owned(),
                            value: row.get(2)?,
                            scope: row.get(3)?,
                        },
                        name: row.get(4)?,
                    })
                })
                .map_err(fail)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(fail)
        })
    }

    /// Declared slots, each cited to the named file and its exact revision.
    ///
    /// # Errors
    /// The store's read errors.
    pub fn declared_facts(&self) -> Result<Vec<DeclaredFactRecord>> {
        Mode::read_context(&self.context).read_or_empty(|conn, path| {
            let fail = |error| db_error("read declared facts from", path, error);
            let mut statement = conn
                .prepare(
                    "SELECT manifest_path, manifest_revision, entity_id, scope, slot,
                 value, as_of FROM declared_facts ORDER BY manifest_path, scope,
                 entity_id, slot",
                )
                .map_err(fail)?;
            statement
                .query_map([], |row| {
                    Ok(DeclaredFactRecord {
                        path: row.get(0)?,
                        revision: row.get(1)?,
                        key: AnchorKey {
                            kind: "declared".to_owned(),
                            value: row.get(2)?,
                            scope: row.get(3)?,
                        },
                        fact: DeclaredFact {
                            slot: row.get(4)?,
                            value: row.get(5)?,
                            as_of: row.get(6)?,
                        },
                    })
                })
                .map_err(fail)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(fail)
        })
    }

    /// Read the visible generation in stable source order. Equal keys are links
    /// supported by both returned passages; no separate historical link survives.
    ///
    /// # Errors
    /// The store's read errors.
    pub fn anchors(&self) -> Result<Vec<CatalogAnchor>> {
        Mode::read_context(&self.context).read_or_empty(|conn, path| {
            let fail = |error| db_error("read anchors from", path, error);
            let mut statement = conn
                .prepare(
                    "SELECT kind, normalized_value, scope, byte_start, byte_end,
                 source_kind, session, message, message_revision, window_id FROM
                 anchors WHERE generation = (SELECT visible FROM catalog_generations)
                 ORDER BY source_kind, session, message, byte_start, byte_end, kind,
                 normalized_value, scope",
                )
                .map_err(fail)?;
            statement
                .query_map([], |row| {
                    Ok(CatalogAnchor {
                        span: AnchorSpan {
                            key: AnchorKey {
                                kind: row.get(0)?,
                                value: row.get(1)?,
                                scope: row.get(2)?,
                            },
                            start: usize::try_from(row.get::<_, i64>(3)?)
                                .map_err(|_| SqlFailure::InvalidQuery)?,
                            end: usize::try_from(row.get::<_, i64>(4)?)
                                .map_err(|_| SqlFailure::InvalidQuery)?,
                        },
                        source_kind: row.get(5)?,
                        session: row.get(6)?,
                        message: row.get(7)?,
                        revision: row.get(8)?,
                        window_id: row.get(9)?,
                    })
                })
                .map_err(fail)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(fail)
        })
    }
}

impl Catalog<'_, ReadWrite> {
    /// Synchronize the single named manifest and recover a complete unpublished
    /// stage only while its source epoch and manifest bytes still match.
    ///
    /// # Errors
    /// Invalid declarations or database failures.
    pub fn prepare_rebuild(
        &self,
        manifest: Option<&DeclaredManifest>,
    ) -> Result<(CatalogInventory, Option<i64>)> {
        let same =
            self.context
                .step("check declared manifest in", |conn, path| {
                    let named = manifest.filter(|file| !file.entities.is_empty());
                    conn.query_row(
                "SELECT CASE WHEN ?1 IS NULL THEN NOT EXISTS (SELECT 1 FROM declared_anchors)
                 ELSE EXISTS (SELECT 1 FROM declared_anchors) AND NOT EXISTS
                 (SELECT 1 FROM declared_anchors WHERE manifest_path <> ?1
                  OR manifest_revision <> ?2) END",
                (named.map(|file| &file.path), named.map(|file| &file.revision)),
                |row| row.get::<_, bool>(0),
            )
            .map_err(|error| db_error("check declared manifest in", path, error))
                })?;
        if !same {
            self.replace_manifests(manifest.map_or(&[], std::slice::from_ref))?;
        }
        self.context
            .step("prepare anchor rebuild in", |conn, path| {
                let staged = conn
                    .query_row(
                        "SELECT CASE WHEN staged_epoch = epoch THEN staged END
                     FROM catalog_generations",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|error| db_error("read anchor stage in", path, error))?;
                Ok((inventory(conn, path)?, staged))
            })
    }

    /// Stage a full inventory's anchors beside the visible generation. Pass one
    /// passage for every inventoried source, including sources with no anchors.
    /// Returns None if the inventory became stale; an existing staged worker is
    /// superseded. Extraction must run before entering the write transaction.
    ///
    /// # Errors
    /// Invalid or incomplete source sets, invalid byte spans, and store errors.
    pub fn stage(
        &self,
        expected: &CatalogInventory,
        passages: &[CatalogPassage],
    ) -> Result<Option<i64>> {
        self.context.step("stage anchors in", |conn, path| {
            if inventory(conn, path)? != *expected {
                return Ok(None);
            }
            validate_passages(conn, path, expected, passages)?;
            let fail = |error| db_error("stage anchors in", path, error);
            let generation: i64 = conn
                .query_row(
                    "SELECT next_generation FROM catalog_generations",
                    [],
                    |row| row.get(0),
                )
                .map_err(fail)?;
            conn.execute(
                "DELETE FROM anchors WHERE generation <> (SELECT visible FROM
                 catalog_generations)",
                [],
            )
            .map_err(fail)?;
            conn.execute(
                "UPDATE catalog_generations SET staged = ?1, staged_epoch = epoch,
                 next_generation = next_generation + 1",
                [generation],
            )
            .map_err(fail)?;
            for passage in passages {
                for anchor in &passage.anchors {
                    let start = i64::try_from(anchor.start)
                        .map_err(|_| Error::CatalogInput("anchor offset out of range"))?;
                    let end = i64::try_from(anchor.end)
                        .map_err(|_| Error::CatalogInput("anchor offset out of range"))?;
                    conn.execute(
                        "INSERT INTO anchors VALUES
                         (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                        (
                            generation,
                            &anchor.key.kind,
                            &anchor.key.value,
                            &anchor.key.scope,
                            &passage.source.kind,
                            &passage.source.session,
                            &passage.source.id,
                            &passage.source.revision,
                            start,
                            end,
                            &passage.window_id,
                        ),
                    )
                    .map_err(fail)?;
                }
            }
            Ok(Some(generation))
        })
    }

    /// Verify revisions again and atomically publish a staged generation. On a
    /// stale attempt, discard only staged rows; transactional source invalidation
    /// already removed stale visible ranges and marked surviving progress partial.
    /// Returns false when a source changed or another worker replaced this stage.
    ///
    /// # Errors
    /// The store's write errors.
    pub fn publish(&self, generation: i64) -> Result<bool> {
        self.context.step("publish anchors in", |conn, path| {
            let fail = |error| db_error("publish anchors in", path, error);
            let (staged, valid): (Option<i64>, bool) = conn
                .query_row(
                    "SELECT staged, coalesce(staged_epoch = epoch, 0) FROM
                 catalog_generations",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(fail)?;
            if staged != Some(generation) {
                return Ok(false);
            }
            if valid {
                conn.execute("UPDATE catalog_generations SET visible = staged", [])
                    .map_err(fail)?;
                conn.execute("DELETE FROM catalog_checkpoints", [])
                    .map_err(fail)?;
                for source in inventory(conn, path)?.sources {
                    conn.execute(
                        "INSERT INTO catalog_checkpoints VALUES (?1, ?2, ?3, ?4, 'complete')",
                        (&source.kind, &source.session, &source.id, &source.revision),
                    )
                    .map_err(fail)?;
                }
            }
            conn.execute(
                "DELETE FROM anchors WHERE generation <> (SELECT visible FROM
                 catalog_generations)",
                [],
            )
            .map_err(fail)?;
            conn.execute(
                "UPDATE catalog_generations SET staged = NULL, staged_epoch = NULL",
                [],
            )
            .map_err(fail)?;
            Ok(valid)
        })
    }

    /// Replace the complete explicitly named manifest set. Omitted manifests and
    /// their facts disappear in this transaction, as do all old declared matches.
    /// A fresh source inventory is required after any declaration change.
    ///
    /// # Errors
    /// `catalog_input` for a duplicate manifest path, an entity declared in several
    /// manifests, an exact name declared twice in one scope, or a malformed
    /// declaration; the previous declarations then remain. Store write errors.
    pub fn replace_manifests(&self, manifests: &[DeclaredManifest]) -> Result<()> {
        self.context
            .step("replace declared anchors in", |conn, path| {
                let fail = |error| db_error("replace declared anchors in", path, error);
                conn.execute("DELETE FROM anchors WHERE kind = 'declared'", [])
                    .map_err(fail)?;
                conn.execute("DELETE FROM declared_facts", [])
                    .map_err(fail)?;
                conn.execute("DELETE FROM declared_anchors", [])
                    .map_err(fail)?;
                conn.execute("UPDATE catalog_checkpoints SET status = 'partial'", [])
                    .map_err(fail)?;
                conn.execute("UPDATE catalog_generations SET epoch = epoch + 1", [])
                    .map_err(fail)?;
                let mut paths = BTreeSet::new();
                let mut identities = BTreeSet::new();
                let mut names = BTreeSet::new();
                for manifest in manifests {
                    if !paths.insert(&manifest.path) {
                        return Err(Error::CatalogInput("duplicate manifest path"));
                    }
                    manifest.validate().map_err(Error::CatalogInput)?;
                    for entity in &manifest.entities {
                        if !identities.insert((&entity.scope, &entity.id)) {
                            return Err(Error::CatalogInput(
                                "entity declared in multiple manifests",
                            ));
                        }
                        for name in &entity.names {
                            if !names.insert((&entity.scope, name)) {
                                return Err(Error::CatalogInput(
                                    "exact name declared in multiple manifests",
                                ));
                            }
                            conn.execute(
                                "INSERT INTO declared_anchors VALUES (?1, ?2, ?3, ?4, ?5)",
                                (
                                    &manifest.path,
                                    &manifest.revision,
                                    &entity.id,
                                    name,
                                    &entity.scope,
                                ),
                            )
                            .map_err(fail)?;
                        }
                        for fact in &entity.facts {
                            conn.execute(
                                "INSERT INTO declared_facts VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                                (
                                    &manifest.path,
                                    &manifest.revision,
                                    &entity.id,
                                    &entity.scope,
                                    &fact.slot,
                                    &fact.value,
                                    &fact.as_of,
                                ),
                            )
                            .map_err(fail)?;
                        }
                    }
                }
                Ok(())
            })
    }

    /// Discard derived rows without changing original records or capture settings.
    /// Tombstones and the monotonically increasing epoch remain to reject workers
    /// holding pre-discard snapshots.
    ///
    /// # Errors
    /// The store's write errors.
    pub fn discard(&self) -> Result<()> {
        self.context.step("discard anchors in", |conn, path| {
            let fail = |error| db_error("discard anchors in", path, error);
            for table in [
                "anchors",
                "declared_facts",
                "declared_anchors",
                "catalog_checkpoints",
            ] {
                conn.execute(&format!("DELETE FROM {table}"), [])
                    .map_err(fail)?;
            }
            conn.execute(
                "UPDATE catalog_generations SET visible = 0, staged = NULL,
                 staged_epoch = NULL, epoch = epoch + 1",
                [],
            )
            .map_err(fail)?;
            Ok(())
        })
    }
}

fn inventory(conn: &Conn, path: &Path) -> Result<CatalogInventory> {
    let fail = |error| db_error("read anchor sources from", path, error);
    // A savepoint keeps the epoch and sources on one snapshot, also on read-only connections.
    conn.execute_batch("SAVEPOINT anchor_inventory")
        .map_err(fail)?;
    let result = (|| {
        let epoch = conn
            .query_row("SELECT epoch FROM catalog_generations", [], |row| {
                row.get(0)
            })
            .map_err(fail)?;
        let mut statement = conn
            .prepare(
                "SELECT kind, session, message, revision, scope, text FROM
                 anchor_sources source WHERE NOT EXISTS (SELECT 1 FROM
                 catalog_tombstones gone WHERE gone.source_kind = source.kind AND
                 gone.session = source.session AND gone.message = source.message) ORDER
                 BY kind, session, message",
            )
            .map_err(fail)?;
        let sources = statement
            .query_map([], |row| {
                let text: String = row.get(5)?;
                let revision: String = row.get(3)?;
                Ok(CatalogSource {
                    kind: row.get(0)?,
                    session: row.get(1)?,
                    id: row.get(2)?,
                    revision: format!("{revision}:{}", prompt_sha256(&text)),
                    scope: row.get(4)?,
                    text,
                })
            })
            .map_err(fail)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(fail)?;
        Ok(CatalogInventory { epoch, sources })
    })();
    conn.execute_batch("RELEASE anchor_inventory")
        .map_err(fail)?;
    result
}

fn validate_passages(
    conn: &Conn,
    path: &Path,
    expected: &CatalogInventory,
    passages: &[CatalogPassage],
) -> Result<()> {
    if passages.len() != expected.sources.len() {
        return Err(Error::CatalogInput(
            "anchor rebuild must cover its entire inventory",
        ));
    }
    let sources: BTreeMap<_, _> = expected
        .sources
        .iter()
        .map(|source| ((&source.kind, &source.session, &source.id), source))
        .collect();
    let mut seen = BTreeSet::new();
    for passage in passages {
        let source = &passage.source;
        let key = (&source.kind, &source.session, &source.id);
        if sources.get(&key).copied() != Some(source) || !seen.insert(key) {
            return Err(Error::CatalogInput("duplicate or unexpected anchor source"));
        }
        for anchor in &passage.anchors {
            if anchor.start >= anchor.end
                || source.text.get(anchor.start..anchor.end).is_none()
                || anchor.key.scope != source.scope
                || anchor.key.value.is_empty()
                || !matches!(
                    anchor.key.kind.as_str(),
                    "entry" | "task" | "pull_request" | "repository" | "path" | "url" | "declared"
                )
            {
                return Err(Error::CatalogInput("invalid anchor span or identity"));
            }
            if anchor.key.kind == "declared" {
                let valid: bool = conn
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM declared_anchors
                     WHERE entity_id = ?1 AND scope = ?2 AND exact_name = ?3)",
                        (
                            &anchor.key.value,
                            &anchor.key.scope,
                            &source.text[anchor.start..anchor.end],
                        ),
                        |row| row.get(0),
                    )
                    .map_err(|error| db_error("verify declared anchor in", path, error))?;
                if !valid {
                    return Err(Error::CatalogInput("declared anchor is no longer named"));
                }
            }
        }
    }
    Ok(())
}
