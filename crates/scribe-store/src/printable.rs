//! Which characters printed text cannot hold as themselves. The output sink
//! (`cw_cli::escape`) writes them as visible escapes, so a shell word holding
//! one raw would paste as another value (STD-05 R28).

/// Whether the output sink writes `ch` as a visible escape: a control
/// character, a line or paragraph separator, or a bidirectional formatting
/// character.
#[must_use]
pub fn output_escapes(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{061c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}'
        )
}
