//! Spaces around and in a text, as Python sees them.

/// What Python calls a space: also the four separators, which Rust doesn't count.
pub fn is_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// The text without the spaces around it.
pub fn without_spaces(text: &str) -> &str {
    text.trim_matches(is_space)
}
