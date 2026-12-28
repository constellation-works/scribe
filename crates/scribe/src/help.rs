//! Grouped help for the root page and for `entry`, in the shape of Orbit's
//! root page.
//!
//! Each group names commands. The name and the summary printed beside it come
//! from that command's one clap declaration (the doc comment on the noun),
//! never from a second copy of the summary (STD-01 R25). Every group shares
//! one description column, taken from the longest name. A pipe keeps one line
//! per command so the root golden does not depend on the machine (STD-01 R17,
//! R24). A terminal wraps a long summary under that column, to `COLUMNS` or,
//! when that is unset, the terminal's own width.

use clap::Command;

/// Spaces before a command name.
const INDENT: usize = 2;

/// Spaces between the longest name and its summary.
const GAP: usize = 2;

/// Root commands under what a reader comes to do, in the order
/// `scribe --help` shows them. Setup leads, with the commands every
/// Constellation CLI shares in their one shared order.
pub(crate) const ROOT_GROUPS: &[Group] = &[
    Group {
        heading: "Setup",
        commands: &["init", "update", "completions", "help"],
    },
    Group {
        heading: "Find",
        commands: &["brief", "search", "message", "transcript"],
    },
    Group {
        heading: "Records",
        commands: &["entry", "session", "memory"],
    },
    Group {
        heading: "Shared",
        commands: &["group", "proposal"],
    },
    Group {
        heading: "Upkeep",
        commands: &["status", "summaries", "work", "mark", "export", "store"],
    },
    Group {
        heading: "Integration",
        commands: &["hook", "plugin"],
    },
];

/// `scribe entry --help`, the one noun with more verbs than a reader can
/// take in as one list.
pub(crate) const ENTRY_GROUPS: &[Group] = &[
    Group {
        heading: "Read",
        commands: &["list", "show"],
    },
    Group {
        heading: "Write",
        commands: &["add", "update", "supersede", "retire", "forget"],
    },
    Group {
        heading: "Review",
        commands: &["answer", "close", "pickup"],
    },
    Group {
        heading: "Labels",
        commands: &["tag"],
    },
];

/// One heading and the commands that belong under it, in display order.
pub(crate) struct Group {
    /// Heading printed above the commands, without the trailing colon.
    pub(crate) heading: &'static str,
    /// Command names, each exactly the clap subcommand name.
    pub(crate) commands: &'static [&'static str],
}

/// Install the grouped root template, the grouped one of `entry`, and
/// single-line option and argument layout on every subcommand (STD-01 R22).
///
/// `width` is the sink width: `None` (or `0`) keeps every command on one
/// line. Flag text and the examples footer stay clap's own rendering, read
/// back from the same command, so they are not written out again here.
pub(crate) fn install_root_help(cmd: Command, width: Option<usize>) -> Command {
    // Global flags and their headings reach a subcommand only once built.
    let mut built = cmd.clone();
    built.build();
    let entry = built.find_subcommand("entry").map(options_block);
    let options = options_block(&cmd);
    let cmd = install_single_line(cmd, &built, true);
    let cmd = match entry {
        Some(options) => cmd.mut_subcommand("entry", |entry| {
            install_groups(entry, ENTRY_GROUPS, &options, width)
        }),
        None => cmd,
    };
    install_groups(cmd, ROOT_GROUPS, &options, width)
}

/// Give every non-grouped subcommand a help template whose `Commands:`,
/// `Arguments:`, `Options:` and `Global options:` come from clap's own
/// short-help renderer (`render_help`), so `--help` keeps each command's
/// `long_about` without pushing option text onto the next line (STD-01 R22).
fn install_single_line(cmd: Command, built: &Command, is_root: bool) -> Command {
    cmd.mut_subcommands(|sub| {
        let name = sub.get_name().to_owned();
        let Some(built_sub) = built.find_subcommand(&name) else {
            return sub;
        };
        let sub = install_single_line(sub, built_sub, false);
        if is_root && name == "entry" {
            return sub;
        }
        let Some(body) = short_body(built_sub) else {
            return sub;
        };
        let mut template =
            String::from("{before-help}{about-with-newline}\n{usage-heading} {usage}\n\n");
        template.push_str(&template_literal(&body));
        template.push_str("{after-help}");
        sub.help_template(template)
    })
}

/// The body between `Usage:` and `{after-help}` rendered with clap's short
/// single-line layout. Built-in `-h, --help` drops the `(see more with
/// '--help')` suffix because the same block serves both `-h` and `--help`.
fn short_body(cmd: &Command) -> Option<String> {
    let mut bare = cmd
        .clone()
        .before_help(None::<&str>)
        .before_long_help(None::<&str>)
        .about(None::<&str>)
        .long_about(None::<&str>)
        .after_help(None::<&str>)
        .after_long_help(None::<&str>);
    if bare.get_arguments().any(|arg| arg.get_id() == "help") {
        bare = bare.mut_arg("help", |arg| arg.help("Print help").long_help(None::<&str>));
    }
    let rendered = bare.render_help().to_string();
    let (_, body) = rendered.split_once("\n\n")?;
    Some(body.trim_end_matches('\n').to_owned())
}

fn install_groups(cmd: Command, groups: &[Group], options: &str, width: Option<usize>) -> Command {
    // Clap declares its own `help` subcommand only while building.
    let mut built = cmd.clone();
    built.build();
    let groups = render_groups(&built, groups, width);
    let mut template =
        String::from("{before-help}{about-with-newline}\n{usage-heading} {usage}\n\n");
    template.push_str(&template_literal(&groups));
    template.push_str("\n\n");
    template.push_str(&template_literal(options));
    template.push_str("{after-help}");
    cmd.help_template(template)
}

/// The options and global-options sections, without the command list or the
/// examples footer. Taken from clap's own help for this command.
fn options_block(cmd: &Command) -> String {
    let mut bare = cmd
        .clone()
        .disable_help_subcommand(true)
        .mut_subcommands(|sub| sub.hide(true))
        .after_help(None::<&str>)
        .after_long_help(None::<&str>);
    // `scribe --help` and `scribe -h` render the same short flag lines. Long
    // help would put each flag's text on the next line, which this page does not.
    let rendered = bare.render_help().to_string();
    let Some((_, rest)) = rendered.split_once("Options:\n") else {
        return String::from("Options:");
    };
    let mut block = String::from("Options:\n");
    block.push_str(rest);
    // Clap's flag list does not end in a newline; `{after-help}` supplies the
    // blank line before the examples.
    block.truncate(block.trim_end_matches('\n').len());
    block
}

fn render_groups(cmd: &Command, groups: &[Group], width: Option<usize>) -> String {
    let rows: Vec<(&str, Vec<(&str, String)>)> = groups
        .iter()
        .map(|group| {
            let commands = group
                .commands
                .iter()
                .map(|name| (*name, command_about(cmd, name)))
                .collect();
            (group.heading, commands)
        })
        .collect();
    let longest = rows
        .iter()
        .flat_map(|(_, commands)| commands.iter().map(|(name, _)| name_width(name)))
        .max()
        .unwrap_or(0);
    let column = INDENT + longest + GAP;
    let term = match width {
        Some(0) | None => None,
        Some(width) => Some(width),
    };
    rows.iter()
        .map(|(heading, commands)| {
            let mut section = String::from(*heading);
            section.push_str(":\n");
            let lines: Vec<String> = commands
                .iter()
                .flat_map(|(name, about)| render_row(name, about, longest, column, term))
                .collect();
            section.push_str(&lines.join("\n"));
            section
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn command_about(cmd: &Command, name: &str) -> String {
    cmd.find_subcommand(name)
        .and_then(|sub| sub.get_about().or_else(|| sub.get_long_about()))
        .map(ToString::to_string)
        .unwrap_or_default()
}

fn name_width(name: &str) -> usize {
    name.chars().count()
}

fn render_row(
    name: &str,
    about: &str,
    longest: usize,
    column: usize,
    width: Option<usize>,
) -> Vec<String> {
    let mut prefix = " ".repeat(INDENT);
    prefix.push_str(name);
    let pad = longest.saturating_sub(name_width(name)) + GAP;
    prefix.push_str(&" ".repeat(pad));
    match width {
        None => vec![format!("{prefix}{about}")],
        Some(width) if prefix.chars().count() + about.chars().count() <= width => {
            vec![format!("{prefix}{about}")]
        }
        Some(width)
            if width <= column
                || about
                    .split_whitespace()
                    .next()
                    .is_some_and(|word| word.chars().count() > width.saturating_sub(column)) =>
        {
            stack_row(name, about, width)
        }
        Some(width) => wrap_row(&prefix, about, column, width),
    }
}

/// The name on its own line and the summary beneath it, when the column
/// leaves no room for the first word.
fn stack_row(name: &str, about: &str, width: usize) -> Vec<String> {
    let name_indent = INDENT.min(width.saturating_sub(name_width(name)));
    let indent = INDENT.min(width.saturating_sub(1));
    let mut out = vec![format!("{}{name}", " ".repeat(name_indent))];
    let room = width.saturating_sub(indent);
    for part in wrap_text(about, room.max(1)) {
        out.push(format!("{}{part}", " ".repeat(indent)));
    }
    out
}

fn wrap_row(prefix: &str, about: &str, column: usize, width: usize) -> Vec<String> {
    let available = width.saturating_sub(column).max(1);
    let mut out = Vec::new();
    for (index, part) in wrap_text(about, available).into_iter().enumerate() {
        if index == 0 {
            out.push(format!("{prefix}{part}"));
        } else {
            out.push(format!("{}{part}", " ".repeat(column)));
        }
    }
    out
}

fn wrap_text(text: &str, available: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split(' ') {
        let word_len = word.chars().count();
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word_len <= available {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Clap treats `{tag}` in a help template as a placeholder and drops a `{`
/// that has no `}`. Inserted text is literal: a brace pair is an unknown tag
/// that clap prints back, with a word joiner so it cannot match a real tag.
fn template_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start + '{'.len_utf8()..];
        match rest.find('}') {
            Some(end) => {
                out.push('{');
                out.push('\u{2060}');
                out.push_str(&rest[..end]);
                out.push('}');
                rest = &rest[end + '}'.len_utf8()..];
            }
            None => out.push('\u{FF5B}'),
        }
    }
    out.push_str(rest);
    out
}

/// `a, b or c`.
pub(crate) fn one_of<S: AsRef<str>>(names: &[S]) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}
