//! The format stamps an older build reads: `control.json`, `proposals.json`,
//! `tags.json`, `marks.json` and `pickups.json` are empty documents at the
//! current format, so an older build refuses a store whose records live in
//! `scribe.db` (STD-03 R10), and this build refuses a store whose stamp is
//! newer than it is.

use std::path::Path;

use super::AfterCommit;
use super::Later;
use crate::codec;
use crate::driver::files;
use crate::error::Result;
use crate::session::ControlState;
use crate::{CONTROL_FILE, MARKS_FILE, PICKUPS_FILE, PROPOSALS_FILE, TAGS_FILE};

/// Refuses a store whose `control.json` stamp is newer than this binary: the
/// stamp is all that file holds. Read as plain JSON.
pub(crate) fn check_stamp(root: &Path) -> Result<()> {
    let path = root.join(CONTROL_FILE);
    if !files::inspect_root(root)? || !cw_fs::inspect_file(&path)? {
        return Ok(());
    }
    codec::check_stamp(&path, &files::read(&path)?)
}

/// Rewrite the format stamps under `root`, or ask `after` to note it for the
/// write under way.
pub(crate) fn stamp_format(root: &Path, after: &dyn AfterCommit) -> Result<()> {
    if after.ask(Later::Stamp) {
        return Ok(());
    }
    write_stamps(root)
}

/// `control.json`, `proposals.json`, `tags.json`, `marks.json` and
/// `pickups.json` at the current format with nothing in them: what they held
/// lives in `scribe.db`, and each makes an older build that reads it refuse
/// the store (STD-03 R10).
fn write_stamps(root: &Path) -> Result<()> {
    let control = root.join(CONTROL_FILE);
    cw_fs::write_atomic(
        &control,
        &codec::encode_control(&control, &ControlState::default())?,
    )?;
    let proposals = root.join(PROPOSALS_FILE);
    cw_fs::write_atomic(&proposals, &codec::encode_proposals(&proposals, &[])?)?;
    let tags = root.join(TAGS_FILE);
    cw_fs::write_atomic(&tags, &codec::encode_tags(&tags, &[])?)?;
    let marks = root.join(MARKS_FILE);
    cw_fs::write_atomic(&marks, &codec::encode_marks(&marks, &[])?)?;
    let pickups = root.join(PICKUPS_FILE);
    cw_fs::write_atomic(&pickups, &codec::encode_pickups(&pickups, &[])?)?;
    Ok(())
}
