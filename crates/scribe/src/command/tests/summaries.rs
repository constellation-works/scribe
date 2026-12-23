//! The answer to `summaries on`'s question. The question is asked only on a
//! terminal, which the built binary under test does not have, so the
//! reading of the answer is tested here (STD-04 R23).

use crate::command::summaries::is_yes;

#[test]
fn only_a_y_or_a_yes_is_a_yes() {
    for answer in ["y\n", "Y\n", "yes\n", "YES\r\n", "  yes  \n"] {
        assert!(is_yes(answer), "{answer:?}");
    }
    for answer in ["\n", "", "n\n", "no\n", "yep\n", "y es\n", "ok\n", "1\n"] {
        assert!(!is_yes(answer), "{answer:?}");
    }
}
