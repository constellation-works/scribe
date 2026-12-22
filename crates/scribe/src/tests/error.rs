use std::fmt;

use crate::error::format_chain;

/// An error with a message and an optional boxed cause, for chain tests.
#[derive(Debug)]
struct ChainedError {
    message: &'static str,
    cause: Option<Box<ChainedError>>,
}

impl ChainedError {
    fn leaf(message: &'static str) -> Self {
        Self {
            message,
            cause: None,
        }
    }

    fn wrap(message: &'static str, cause: ChainedError) -> Self {
        Self {
            message,
            cause: Some(Box::new(cause)),
        }
    }
}

impl fmt::Display for ChainedError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message)
    }
}

impl std::error::Error for ChainedError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}

#[test]
fn format_chain_folds_each_source_with_colon_space() {
    // STD-04 R23: combinatorial pure logic — the folding walk over chains of
    // varying depth. The public boundary (stderr text, a plugin reply, a
    // warning payload) cannot prove each depth economically: it would need a
    // staged multi-cause failure behind a store or transcript error.
    // Scribe folds each `source()` with ': ' as its existing behavior.
    // STD-01 R19 governs only how the resulting message is presented
    // (stderr, the `error: <message>` prefix, or the JSON `error`/`code`
    // object), not this folding.
    let cases = [
        (ChainedError::leaf("outer"), "outer"),
        (
            ChainedError::wrap("outer", ChainedError::leaf("inner")),
            "outer: inner",
        ),
        (
            ChainedError::wrap(
                "outer",
                ChainedError::wrap("middle", ChainedError::leaf("inner")),
            ),
            "outer: middle: inner",
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(
            format_chain(&error),
            expected,
            "format_chain joins each source with ': ' (Scribe behavior)"
        );
    }
}
