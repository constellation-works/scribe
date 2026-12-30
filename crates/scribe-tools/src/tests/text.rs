use crate::text::{folded_words, has_phrase, has_token_phrase, shell_word};

#[test]
fn whole_word_phrases_match_consecutive_tokens_and_literal_phrase_parts() {
    for (text, phrase, expected) in [
        ("go ahead", "go ahead", true),
        ("Please GO, AHEAD!", "go ahead", true),
        ("go right ahead", "go ahead", false),
        ("go aheadish", "go ahead", false),
        ("go ahead", "go  ahead", false),
        ("go ahead", " go ahead", false),
        ("go ahead", "go ahead ", false),
        ("go ahead", "go\tahead", false),
        ("go ahead", "go, ahead", false),
        ("go ahead", "GO AHEAD", false),
        ("go ahead", "", false),
        ("", "go ahead", false),
        ("", "", false),
        ("İGO ahead", "go ahead", true),
    ] {
        assert_eq!(has_phrase(text, phrase), expected, "{text:?}, {phrase:?}");
    }
    assert_eq!(folded_words("İGO ahead"), ["i", "go", "ahead"]);

    // A caller that splits before lowercasing can keep the combining dot.
    let prepared = ["i\u{307}go".to_owned(), "ahead".to_owned()];
    assert!(has_token_phrase(&prepared, "i\u{307}go ahead"));
    assert!(!has_token_phrase(&prepared, "go ahead"));
}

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
