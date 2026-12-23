use crate::text::shell_word;

#[test]
fn shell_safe_words_stay_unquoted() {
    assert_eq!(
        shell_word("foo_bar-1.0/a:b=c,d@e%f+g"),
        "foo_bar-1.0/a:b=c,d@e%f+g"
    );
    assert_eq!(shell_word("plain"), "plain");
}

#[test]
fn unsafe_words_are_single_quoted() {
    assert_eq!(shell_word(""), "''");
    assert_eq!(shell_word("a b"), "'a b'");
    assert_eq!(shell_word("a'b"), "'a'\\''b'");
    assert_eq!(shell_word("$HOME"), "'$HOME'");
}
