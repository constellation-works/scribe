use scribe_core::app::entry::{self, Outcome};
use scribe_core::composition::Context;
use scribe_core::{EntryFilter, Project, Related};

use crate::command::{DateArgs, ListNotice, list_output};
use crate::output::{EntryPayload, Output, Record, Records};

/// The `entry list` flags echoed as empty-list criteria and window display.
pub(super) struct ListDisplay<'a> {
    pub(super) related: &'a [Related],
    pub(super) dates: &'a DateArgs,
    pub(super) after: Option<time::OffsetDateTime>,
    pub(super) review_project: Option<&'a Project>,
    pub(super) window: bool,
}

struct Actions(entry::Actions);

impl Actions {
    /// `entry` as output, with its action state when its tag is an action
    /// tag and its window when `window`.
    fn payload(&self, entry: &scribe_core::Entry, window: bool) -> EntryPayload {
        let state = self.0.state(entry);
        let payload = EntryPayload::from(entry).with_action(state.as_ref());
        if window {
            payload.with_window(entry)
        } else {
            payload
        }
    }
}

/// The output of `outcome`: `window` is `show --window`, and a list
/// echoes `args` as criteria.
pub(super) fn output(
    outcome: Outcome,
    window: bool,
    args: Option<ListDisplay<'_>>,
    ctx: &Context,
) -> Output {
    match outcome {
        Outcome::Written(written) => written_output(*written),
        Outcome::Shown(shown) => {
            let shown = *shown;
            let actions = Actions(shown.actions);
            let project = ctx.cwd_project();
            Output::Show {
                record: Record::Entry(Box::new(
                    actions
                        .payload(&shown.entry, window)
                        .with_admitted(shown.admitted)
                        .with_review(&shown.entry, project.as_ref(), &shown.open_proposals),
                )),
            }
        }
        Outcome::Listed(listed) => list(*listed, args.as_ref(), ctx),
    }
}

/// `entry list`'s output, echoing `args` as criteria.
fn list(listed: entry::Listed, args: Option<&ListDisplay<'_>>, ctx: &Context) -> Output {
    let (filter, group, found) = (listed.filter, listed.group, listed.found);
    let empty = format!(
        "no entries in {}; they are recorded by a #scribe line in a Claude Code session",
        ctx.root().display()
    );
    let mut criteria =
        criteria_with_related(&filter, args.map_or(&filter.related, |args| args.related));
    if let Some(group) = group {
        criteria.push(format!("--group {}", group.id));
    }
    if let Some(args) = args {
        criteria.extend(args.dates.criteria());
    }
    if let Some(after) = args.and_then(|args| args.after)
        && let Ok(text) = after.format(&time::format_description::well_known::Rfc3339)
    {
        criteria.push(format!("--after {text}"));
    }
    let notice = ListNotice {
        noun: "entries",
        criteria,
        empty: &empty,
    };
    let actions = Actions(listed.actions);
    // An open question's review cue is for the selected project:
    // `--review-project`, else the `--project` filter, else the current
    // directory's, as `brief` selects it.
    let project = args
        .and_then(|args| args.review_project.cloned())
        .or(listed.cue_project);
    let records = Records::Entries(
        found
            .listing
            .items
            .iter()
            .map(|entry| {
                actions
                    .payload(entry, args.is_some_and(|args| args.window))
                    .with_review(entry, project.as_ref(), &listed.open_proposals)
            })
            .collect(),
    );
    list_output(records, found.listing.total, &found.skipped, &notice)
}

/// The filters applied, as the flags that set them (the dates aside, which
/// the caller adds from its flags).
#[cfg(test)]
pub(in crate::command) fn criteria(filter: &EntryFilter) -> Vec<String> {
    criteria_with_related(filter, &filter.related)
}

fn criteria_with_related(filter: &EntryFilter, related: &[scribe_core::Related]) -> Vec<String> {
    let mut criteria = Vec::new();
    if let Some(tag) = &filter.tag {
        criteria.push(format!("--tag {tag}"));
    }
    if let Some(status) = filter.status {
        criteria.push(format!("--status {status}"));
    }
    if let Some(project) = &filter.project {
        criteria.push(format!("--project {project}"));
    }
    for topic in &filter.topics {
        criteria.push(format!("--topic {topic}"));
    }
    for related in related {
        criteria.push(format!("--related {related}"));
    }
    if let Some(author) = &filter.author {
        criteria.push(format!("--author {author}"));
    }
    if let Some(kind) = filter.author_kind {
        criteria.push(format!("--author-kind {}", kind.as_str()));
    }
    if filter.user_backed {
        criteria.push(String::from("--user-backed"));
    }
    for state in &filter.states {
        criteria.push(format!("--state {state}"));
    }
    criteria
}

pub(super) fn written(written: entry::EntryWritten) -> Output {
    written_output(written)
}

fn written_output(written: entry::EntryWritten) -> Output {
    let payload = EntryPayload::from(&written.entry).with_action(written.action.as_ref());
    let mut output = Output::written(Record::Entry(Box::new(payload)), written.changed);
    if let Output::Written { notices, .. } = &mut output {
        notices.extend(written.notices);
    }
    output
}
