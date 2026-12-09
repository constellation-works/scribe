//! Memory files and the path checks shared by reads and journal replay.

use std::path::{Path, PathBuf};

use super::{FileOp, MILESTONES_DIR, MemoryFiles, NOW_DIR, PROFILE_FILE};
use crate::codec;
use crate::driver::files;
use crate::driver::sqlite::DB_FILE;
use crate::{Error, MEMORY_DIR, NowItem, RECORD_EXT, Result, Skipped, Stem};

pub(super) struct Files<'r> {
    root: &'r Path,
}

impl<'r> Files<'r> {
    pub(super) fn new(root: &'r Path) -> Self {
        Self { root }
    }

    pub(super) fn prepare(&self) -> Result<()> {
        prepare_subdir(&self.dir())
    }

    pub(super) fn dir(&self) -> PathBuf {
        self.root.join(MEMORY_DIR)
    }

    /// A journal path, checked: `profile.md`, `now/<stem>.md`,
    /// `milestones/<stem>.md` or a format-24 `m-<n>.md`.
    pub(super) fn op_path(&self, rel: &str) -> Result<PathBuf> {
        let bad = || {
            Error::corrupt(
                self.root.join(DB_FILE),
                format!("the memory journal names a path outside memory/: {rel}"),
            )
        };
        let valid = rel == PROFILE_FILE
            || rel
                .strip_suffix(RECORD_EXT)
                .and_then(|stem| {
                    stem.strip_prefix("now/")
                        .or_else(|| stem.strip_prefix("milestones/"))
                })
                .is_some_and(|stem| stem.parse::<Stem>().is_ok())
            || rel
                .strip_suffix(RECORD_EXT)
                .and_then(|stem| stem.strip_prefix("m-"))
                .is_some_and(|n| {
                    !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())
                });
        if valid {
            Ok(self.dir().join(rel))
        } else {
            Err(bad())
        }
    }

    /// Apply a journal's operations in order; each leaves the same file
    /// when applied again. Returns the sha256 of `profile.md` when one
    /// wrote it.
    pub(super) fn apply_ops(&self, ops: &[FileOp]) -> Result<Option<String>> {
        let mut profile_sha = None;
        for op in ops {
            let path = self.op_path(&op.path)?;
            match &op.content {
                Some(content) => {
                    if let Some(parent) = path.parent() {
                        prepare_subdir(parent)?;
                    }
                    cw_fs::write_atomic(&path, content.as_bytes())?;
                    if op.path == PROFILE_FILE {
                        profile_sha = Some(sha256(content));
                    }
                }
                None => files::remove(self.root, &path)?,
            }
        }
        Ok(profile_sha)
    }

    /// Replay every open journal: apply its operations, then close it.
    /// Every item file under `memory/<sub>/`, in stem order, and the files
    /// that did not parse. Reads only.
    pub(super) fn read_items<T>(
        &self,
        sub: &str,
        decode: fn(&Path, &[u8], &str) -> Result<T>,
    ) -> Result<(Vec<T>, Vec<Skipped>)> {
        let mut items = Vec::new();
        let mut skipped = Vec::new();
        let dir = self.dir().join(sub);
        if !cw_fs::inspect_dir(&self.dir())? || !cw_fs::inspect_dir(&dir)? {
            return Ok((items, skipped));
        }
        let mut names: Vec<String> = crate::visible(cw_fs::list(&dir)?).collect();
        names.sort();
        for name in names {
            let Some(stem) = name.strip_suffix(RECORD_EXT) else {
                continue;
            };
            let path = dir.join(&name);
            if !cw_fs::inspect_file(&path)? {
                continue;
            }
            match decode(&path, &files::read(&path)?, stem) {
                Ok(item) => items.push(item),
                Err(error @ Error::Corrupt { .. }) => skipped.push(Skipped { path, error }),
                Err(other) => return Err(other),
            }
        }
        Ok((items, skipped))
    }

    /// How many format-24 `memory/m-<n>.md` items the next store write
    /// archives. Reads only.
    pub(super) fn legacy_count(&self) -> Result<usize> {
        let dir = self.dir();
        if !cw_fs::inspect_dir(&dir)? {
            return Ok(0);
        }
        Ok(crate::visible(cw_fs::list(&dir)?)
            .filter(|name| {
                name.strip_suffix(RECORD_EXT)
                    .is_some_and(|stem| stem.starts_with("m-"))
            })
            .count())
    }

    pub(super) fn now_for_write(&self) -> Result<Vec<NowItem>> {
        let (items, skipped) = self.read_items(NOW_DIR, codec::decode_now)?;
        if let Some(bad) = skipped.into_iter().next() {
            return Err(bad.error);
        }
        Ok(items)
    }

    pub(super) fn profile_text(&self) -> Result<Option<String>> {
        let path = self.dir().join(PROFILE_FILE);
        if !cw_fs::inspect_dir(&self.dir())? || !cw_fs::inspect_file(&path)? {
            return Ok(None);
        }
        String::from_utf8(files::read(&path)?)
            .map(Some)
            .map_err(|e| Error::corrupt(&path, e))
    }

    /// Every memory file a write needs, refusing one that does not parse:
    /// without every item, an update could open a second file for one event.
    pub(super) fn files_for_write(&self) -> Result<MemoryFiles> {
        let now = self.now_for_write()?;
        let (milestones, skipped) = self.read_items(MILESTONES_DIR, codec::decode_milestone)?;
        if let Some(bad) = skipped.into_iter().next() {
            return Err(bad.error);
        }
        Ok(MemoryFiles {
            now,
            milestones,
            profile: self.profile_text()?,
        })
    }

    /// Lay one journal operation over `files`, as applying it would.
    pub(super) fn overlay(&self, files: &mut MemoryFiles, op: &FileOp) -> Result<()> {
        let path = self.op_path(&op.path)?;
        if op.path == PROFILE_FILE {
            files.profile.clone_from(&op.content);
            return Ok(());
        }
        let stem = op.path.strip_suffix(RECORD_EXT).unwrap_or(&op.path);
        if let Some(stem) = stem.strip_prefix("now/") {
            files.now.retain(|n| n.stem.as_str() != stem);
            if let Some(content) = &op.content {
                files
                    .now
                    .push(codec::decode_now(&path, content.as_bytes(), stem)?);
                files
                    .now
                    .sort_by(|a, b| a.stem.as_str().cmp(b.stem.as_str()));
            }
        } else if let Some(stem) = stem.strip_prefix("milestones/") {
            files.milestones.retain(|m| m.stem.as_str() != stem);
            if let Some(content) = &op.content {
                files
                    .milestones
                    .push(codec::decode_milestone(&path, content.as_bytes(), stem)?);
                files
                    .milestones
                    .sort_by(|a, b| a.stem.as_str().cmp(b.stem.as_str()));
            }
        }
        // A format-24 `m-<n>.md` operation a journal from before phase 8
        // left is applied but not read: the next store write archives the file.
        Ok(())
    }
}

pub(crate) fn prepare_subdir(dir: &Path) -> Result<()> {
    if !cw_fs::inspect_dir(dir)? {
        cw_fs::create_private_dir(dir)?;
    }
    Ok(())
}

pub(super) fn sha256(text: &str) -> String {
    crate::digest::prompt_sha256(text)
}
