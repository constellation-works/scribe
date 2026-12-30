use clap::{CommandFactory, Parser};
use cw_cli::Format;
use std::ffi::OsString;

use crate::cli::Cli;
use crate::command::{Command, EntryCommand};

#[test]
fn the_command_tree_is_internally_consistent() {
    // Catches colliding long flags and other declaration errors (STD-01 R3).
    Cli::command().debug_assert();
    Cli::root_command(None).debug_assert();
}

#[test]
fn global_flags_parse_before_and_after_the_subcommand() {
    // STD-01 R4.
    let before = Cli::try_parse_from([
        "scribe", "--format", "json", "--root", "/r", "entry", "list",
    ])
    .unwrap();
    let after = Cli::try_parse_from([
        "scribe", "entry", "list", "--format", "json", "--root", "/r",
    ])
    .unwrap();
    for cli in [before, after] {
        assert_eq!(cli.global.requested_format(), Some(Format::Json));
        assert_eq!(cli.global.root.as_deref(), Some(std::path::Path::new("/r")));
        assert!(matches!(cli.command, Command::Entry(EntryCommand::List(_))));
    }
}

#[test]
fn json_is_shorthand_for_format_json_and_conflicts_with_format() {
    // STD-04 R23: this guards the shared GlobalArgs validator through one
    // representative subcommand. The completions conflict, redundant and
    // output-error cases live at the public boundary in
    // crates/scribe/tests/cli.rs
    // (completions_enforces_the_json_and_format_conflict_and_allows_redundant_json
    // and completions_output_error_respects_json_and_format_selection),
    // which additionally prove exit codes, stderr text, the JSON envelope
    // and no store.
    let cli = Cli::try_parse_from(["scribe", "entry", "list", "--json"]).unwrap();
    assert_eq!(cli.global.requested_format(), Some(Format::Json));
    for conflicting in [
        &["scribe", "--json", "entry", "list", "--format", "table"][..],
        &["scribe", "entry", "list", "--json", "--format", "auto"][..],
    ] {
        let args: Vec<OsString> = conflicting.iter().map(OsString::from).collect();
        let err = Cli::parse_args(&args, None).unwrap_err();
        assert_eq!(
            err.exit_code(),
            2,
            "{conflicting:?} should be a usage error"
        );
    }
    let redundant: Vec<OsString> = ["scribe", "--json", "entry", "list", "--format", "json"]
        .iter()
        .map(OsString::from)
        .collect();
    assert!(Cli::parse_args(&redundant, None).is_ok());
}

/// Every subcommand path in the tree, including the root.
fn all_commands(
    cmd: &clap::Command,
    path: &mut Vec<String>,
    out: &mut Vec<(String, clap::Command)>,
) {
    out.push((path.join(" "), cmd.clone()));
    for sub in cmd.get_subcommands() {
        path.push(sub.get_name().to_owned());
        all_commands(sub, path, out);
        path.pop();
    }
}

fn every_command() -> Vec<(String, clap::Command)> {
    let mut root = Cli::root_command(None);
    root.build();
    let mut out = Vec::new();
    all_commands(&root, &mut vec![String::from("scribe")], &mut out);
    out
}

#[test]
fn every_command_and_flag_has_help_text() {
    // STD-01 R22.
    for (path, cmd) in every_command() {
        if path != "scribe" {
            assert!(cmd.get_about().is_some(), "`{path}` has no help text");
        }
        for arg in cmd.get_arguments() {
            let builtin = matches!(arg.get_id().as_str(), "help" | "version");
            assert!(
                builtin || arg.get_help().is_some(),
                "`{path}` argument `{}` has no help text",
                arg.get_id()
            );
        }
    }
}

/// True when `text` contains something shaped like a tracker id: `ABC-123`
/// or `F2026-09-042`.
fn has_tracker_id(text: &str) -> Option<String> {
    text.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
        .find(|word| {
            let Some((prefix, rest)) = word.split_once('-') else {
                return false;
            };
            let prefix_ok = prefix.len() >= 2 && prefix.chars().all(|ch| ch.is_ascii_uppercase());
            let dated = prefix.len() == 5
                && prefix.starts_with('F')
                && prefix[1..].chars().all(|ch| ch.is_ascii_digit());
            let digits = |text: &str| {
                !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit() || ch == '-')
            };
            (prefix_ok || dated) && digits(rest)
        })
        .map(str::to_owned)
}

#[test]
fn help_text_carries_no_tracker_ids() {
    // STD-01 R23: placeholders like <id>, never real task or friction numbers.
    assert!(
        has_tracker_id("see ORB-123").is_some(),
        "detector must work"
    );
    assert!(
        has_tracker_id("see F2026-09-042").is_some(),
        "detector must work"
    );
    for (path, mut cmd) in every_command() {
        let help = cmd.render_long_help().to_string();
        assert_eq!(
            has_tracker_id(&help),
            None,
            "`{path} --help` mentions a tracker id"
        );
    }
}

#[test]
fn no_subcommand_argument_shares_an_id_with_a_global_one() {
    // STD-01 R26: clap merges arguments that share an id, so a subcommand
    // field named like a global flag would silently feed the global. Walk the
    // tree before `build()` propagates the globals into every subcommand.
    let root = Cli::root_command(None);
    let globals: Vec<String> = root
        .get_arguments()
        .filter(|arg| arg.is_global_set())
        .map(|arg| arg.get_id().to_string())
        .collect();
    assert!(globals.len() >= 3, "the walk must see the global flags");
    let mut unbuilt = Vec::new();
    all_commands(&root, &mut vec![String::from("scribe")], &mut unbuilt);
    for (path, cmd) in unbuilt.into_iter().skip(1) {
        for arg in cmd.get_arguments() {
            let id = arg.get_id().as_str();
            assert!(
                !globals.iter().any(|global| global == id),
                "`{path}` argument `{id}` shares its id with a global argument"
            );
        }
    }
}

/// Split one documented shell command line into words: whitespace outside
/// quotes separates, `'…'` and `"…"` group. Enough for documentation.
fn shell_words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut in_word, mut quote) = (Vec::new(), String::new(), false, None);
    for other_ch in line.chars() {
        match quote {
            Some(ch) if other_ch == ch => quote = None,
            Some(_) => word.push(other_ch),
            None if other_ch == '\'' || other_ch == '"' => {
                quote = Some(other_ch);
                in_word = true;
            }
            None if other_ch.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            None => {
                word.push(other_ch);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(word);
    }
    words
}

/// The `scribe …` part of a documented line: before a pipe or a comment,
/// with the `<id>` placeholder filled in.
fn documented_invocation(line: &str) -> Option<Vec<OsString>> {
    let line = line.trim_start();
    if !line.starts_with("scribe ") {
        return None;
    }
    let command = line.split(" | ").next().unwrap_or(line);
    // A stdin redirection is the shell's, not an argument.
    let command = command.split(" < ").next().unwrap_or(command);
    let command = command.split("  #").next().unwrap_or(command);
    let words = shell_words(
        &command
            .replace("<id>", "preferences-1")
            .replace("<name>", "test-agent"),
    );
    Some(words.into_iter().map(OsString::from).collect())
}

#[test]
fn every_documented_command_line_parses() {
    // STD-04 R14: examples in help and the user-facing docs are run through
    // the real parser, so a removed flag or value fails here.
    let mut documented: Vec<(String, String)> = Vec::new();
    for (path, mut cmd) in every_command() {
        let help = cmd.render_long_help().to_string();
        let source = format!("`{path} --help`");
        if let Some(examples) = help.split("Examples:").nth(1) {
            documented.extend(
                examples
                    .lines()
                    .map(|line| (source.clone(), line.to_owned())),
            );
        }
        documented.extend(
            help.lines()
                .filter_map(|line| line.trim_start().strip_prefix("Example:"))
                .map(|line| (source.clone(), line.to_owned())),
        );
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources: Vec<(String, std::path::PathBuf)> = vec![
        ("README.md".to_owned(), root.join("README.md")),
        ("docs/guide.md".to_owned(), root.join("docs/guide.md")),
    ];
    // Every page under docs/guide/ holds examples the old guide held.
    let mut pages: Vec<_> = std::fs::read_dir(root.join("docs/guide"))
        .expect("read docs/guide")
        .map(|entry| entry.expect("read docs/guide entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    pages.sort();
    assert!(pages.len() >= 11, "only {} guide pages found", pages.len());
    for page in pages {
        let name = page.file_name().expect("page name").to_string_lossy();
        sources.push((format!("docs/guide/{name}"), page.clone()));
    }
    for (source, path) in sources {
        let content = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("failed to read {source}: {err}"));
        documented.extend(
            content
                .lines()
                .map(|line| (source.to_owned(), line.to_owned())),
        );
    }

    let mut parsed = 0;
    for (source, line) in &documented {
        let Some(args) = documented_invocation(line) else {
            continue;
        };
        if let Err(err) = Cli::parse_args(&args, None) {
            panic!("{source}: `{}` does not parse:\n{err}", line.trim());
        }
        parsed += 1;
    }
    assert!(parsed >= 10, "only {parsed} documented command lines found");
}
