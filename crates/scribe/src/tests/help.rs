use clap::error::ErrorKind;
use clap::{CommandFactory, ValueEnum};
use cw_cli::Format;
use std::collections::BTreeSet;
use std::ffi::OsString;

use crate::cli::{Cli, one_of};
use crate::help::{self, ENTRY_GROUPS, Group, ROOT_GROUPS};

/// Every declared root command is in one group, and every grouped name is a
/// command. Clap adds its `help` subcommand only while building. The shipped
/// root includes the shared `completions` command, so check the mounted one.
#[test]
fn grouped_commands_belong_to_exactly_one_group() {
    let mut root = Cli::root_command(None);
    root.build();
    assert_grouped_once(&root, ROOT_GROUPS);
    assert_grouped_once(root.find_subcommand("entry").unwrap(), ENTRY_GROUPS);
}

fn assert_grouped_once(cmd: &clap::Command, groups: &[Group]) {
    let declared: BTreeSet<&str> = cmd
        .get_subcommands()
        .filter(|sub| !sub.is_hide_set())
        .map(|sub| sub.get_name())
        .collect();

    let mut seen = BTreeSet::new();
    for group in groups {
        assert!(!group.heading.is_empty(), "a group needs a heading");
        assert!(
            (2..=10).contains(
                &group
                    .commands
                    .iter()
                    .filter(|&&name| name != "help")
                    .count()
            ),
            "{} must have two to ten commands before generated help",
            group.heading
        );
        for name in group.commands {
            assert!(seen.insert(*name), "`{name}` is in more than one group");
            assert!(
                cmd.find_subcommand(name).is_some(),
                "`{name}` is grouped but is not a command"
            );
        }
    }

    let missing: Vec<&str> = declared.difference(&seen).copied().collect();
    assert!(missing.is_empty(), "in no group: {missing:?}");
    let extra: Vec<&str> = seen.difference(&declared).copied().collect();
    assert!(extra.is_empty(), "not a command: {extra:?}");
}

#[test]
fn piped_root_help_uses_one_column_and_the_declaration() {
    let mut source = Cli::root_command(None);
    source.build();
    let mut bare = Cli::command();
    // The shipped root page uses the short flag layout for both `-h` and `--help`.
    let bare_help = bare.render_help().to_string();
    let mut grouped = Cli::root_command(None);
    let help = grouped.render_long_help().to_string();
    let short = grouped.render_help().to_string();
    assert_eq!(short, help, "-h and --help diverged");

    let bare_head = bare_help.split("\nCommands:\n").next().unwrap();
    let grouped_head = help.split("\nSetup:\n").next().unwrap();
    assert_eq!(grouped_head, bare_head, "about and usage changed");

    let bare_options = bare_help.split("\nOptions:\n").nth(1).unwrap();
    let grouped_options = help.split("\nOptions:\n").nth(1).unwrap();
    assert_eq!(grouped_options, bare_options, "options or examples changed");

    assert!(!help.contains("\nCommands:\n"));

    let mut column = None;
    let mut seen = 0usize;
    for group in ROOT_GROUPS {
        let heading = format!("\n{}:\n", group.heading);
        assert!(help.contains(&heading), "missing {}", group.heading);
        for name in group.commands {
            let needle = format!("\n  {name} ");
            assert_eq!(help.matches(&needle).count(), 1, "`{name}` listed once");
            let about = source
                .find_subcommand(name)
                .and_then(|sub| sub.get_about())
                .map(|text| text.to_string())
                .unwrap();
            let line = help
                .lines()
                .find(|line| line.starts_with(&format!("  {name} ")))
                .unwrap();
            let summary = line.trim_start().strip_prefix(name).unwrap().trim_start();
            assert_eq!(summary, about, "`{name}` summary is not its declaration");
            let at = line.find(about.as_str()).unwrap();
            match column {
                None => column = Some(at),
                Some(column) => assert_eq!(at, column, "`{name}` leaves the description column"),
            }
            seen += 1;
        }
    }
    assert_eq!(
        seen,
        source
            .get_subcommands()
            .filter(|sub| !sub.is_hide_set())
            .count()
    );
    assert!(column.is_some());
}

#[test]
fn narrow_terminal_wraps_under_the_shared_column() {
    let source = Cli::command();
    let about = source
        .find_subcommand("transcript")
        .and_then(|sub| sub.get_about())
        .map(|text| text.to_string())
        .unwrap();
    let mut grouped = help::install_root_help(Cli::command(), Some(40));
    let help = grouped.render_long_help().to_string();
    assert!(
        !help.lines().any(|line| line.contains(&about)),
        "a 40-column terminal should wrap the transcript summary"
    );

    let start = help.find("\n  transcript ").unwrap();
    let mut lines = help[start + 1..].lines();
    let first = lines.next().unwrap();
    // The row ends at the next command. A continuation is indented to the
    // description column, which is deeper than the two-space command indent.
    let lines = lines.take_while(|line| line.starts_with("   "));
    let block = std::iter::once(first)
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n");
    let mut lines = block.lines();
    let first = lines.next().unwrap();
    let column = first
        .find(about.split_whitespace().next().unwrap())
        .unwrap();
    let mut words = about.split_whitespace();
    for word in first[column..].split_whitespace() {
        assert_eq!(words.next(), Some(word), "first line drifted: {block}");
    }
    for line in lines {
        let Some(text) = line.strip_prefix(&" ".repeat(column)) else {
            panic!("continuation left column {column}: {line:?}");
        };
        assert!(
            text.starts_with(|ch: char| !ch.is_whitespace()),
            "continuation is blank: {line:?}"
        );
        for word in text.split_whitespace() {
            assert_eq!(words.next(), Some(word), "wrapped words drifted: {block}");
        }
    }
    assert_eq!(
        words.next(),
        None,
        "the wrapped summary dropped words: {block}"
    );
}

#[test]
fn builtin_help_subcommand_still_runs() {
    let args: Vec<OsString> = ["scribe", "help", "entry"]
        .into_iter()
        .map(OsString::from)
        .collect();
    let err = Cli::parse_args(&args, None).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::DisplayHelp);
    assert_eq!(err.exit_code(), 0);
}

/// A page without headings stays short enough to read as one list.
#[test]
fn an_ungrouped_page_lists_at_most_seven_commands() {
    fn walk(cmd: &clap::Command, path: &str) {
        for sub in cmd.get_subcommands().filter(|sub| !sub.is_hide_set()) {
            let path = format!("{path} {}", sub.get_name());
            let shown = sub.get_subcommands().filter(|sub| !sub.is_hide_set());
            assert!(path == "scribe entry" || shown.count() <= 7, "{path}");
            walk(sub, &path);
        }
    }
    walk(&Cli::root_command(None), "scribe");
}

#[test]
fn hidden_steps_keep_their_own_help() {
    for step in [
        ["session", "pass-prepare"],
        ["session", "pass-apply"],
        ["memory", "prepare"],
        ["memory", "apply"],
    ] {
        let page = Cli::parse_args(&["scribe".into(), step[0].into(), "--help".into()], None);
        let page = page.unwrap_err().to_string();
        assert!(!page.contains(&format!("\n  {} ", step[1])), "{page}");
        let args = ["scribe", step[0], step[1], "--help"].map(OsString::from);
        let own = Cli::parse_args(&args, None).unwrap_err();
        assert_eq!(own.kind(), ErrorKind::DisplayHelp);
    }
}

#[test]
fn global_options_take_one_line_of_100_columns_each() {
    let page = Cli::root_command(None).render_help().to_string();
    let block = page.split_once("\nGlobal options:\n").unwrap().1;
    let block = block.split("\n\n").next().unwrap();
    assert_eq!(block.lines().count(), 4, "{block}");
    // The page hides the parser's own list, so its line must name them all.
    let formats: Vec<String> = Format::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|value| value.get_name().to_owned())
        .collect();
    assert!(
        block.contains(&format!("  {} [", one_of(&formats))),
        "{block}"
    );
    assert!(
        block.lines().all(|line| line.chars().count() <= 100),
        "{block}"
    );
}
