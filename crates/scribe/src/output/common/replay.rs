//! Commands scribe prints for the reader to run next. Every stored value in
//! one is a single literal argument in a POSIX shell, or the command is not
//! printed (STD-05 R28).

use scribe_core::shell_word;

/// `<program> <noun> show` for one record: options first, then the id, behind
/// `--` when it would read as an option. `None` when the id holds a control
/// character, which a terminal cannot show for pasting.
pub(crate) fn show_command(
    program: &str,
    noun: &str,
    session: Option<&str>,
    around: u32,
    id: &str,
) -> Option<String> {
    if id.chars().any(char::is_control) {
        return None;
    }
    let mut words = vec![format!("{program} {noun} show")];
    if let Some(session) = session {
        words.push(flag_words("--session", session));
    }
    if around > 0 {
        words.push(format!("--around {around}"));
    }
    if id.starts_with('-') {
        words.push(String::from("--"));
    }
    words.push(shell_word(id));
    Some(words.join(" "))
}

/// `--flag value` as shell words for a value that may hold any label
/// character. A value that starts with a dash is attached with `=`, since
/// clap reads a dash-leading word after `--flag` as another option.
pub(crate) fn flag_words(flag: &str, value: &str) -> String {
    if value.starts_with('-') {
        format!("{flag}={}", shell_word(value))
    } else {
        format!("{flag} {}", shell_word(value))
    }
}
