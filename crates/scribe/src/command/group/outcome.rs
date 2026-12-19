use scribe_core::app::group::Outcome;

use crate::command::{ListNotice, list_output};
use crate::output::{Output, Record, Records};

/// A `group` outcome as its output.
pub(super) fn output(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Written(written) => {
            let written = *written;
            Output::Written {
                record: Record::Group(Box::new(written.group)),
                changed: written.changed,
                notices: written.notices,
            }
        }
        Outcome::Evidence(value) => Output::GroupEvidence(value),
        Outcome::Shown(group) => Output::Show {
            record: Record::Group(group),
        },
        Outcome::Listed(groups) => {
            let total = groups.len();
            list_output(
                Records::Groups(groups),
                total,
                &[],
                &ListNotice {
                    noun: "groups",
                    criteria: Vec::new(),
                    empty: "no session groups in the store",
                },
            )
        }
    }
}
