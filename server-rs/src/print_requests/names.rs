//! The names of uploaded files: what is kept of one, and how a download is given it.

use std::sync::LazyLock;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

/// The longest name of a file, in characters.
pub const LONGEST_NAME: usize = 255;

/// The name that a file is kept under in the database: without folders, and with only letters,
/// numbers and a few signs, which mean nothing to any program. `fallback` if nothing is left.
pub fn clean_name(name: &str, fallback: &str) -> String {
    /// What nobody can see, and spaces of other widths.
    static UNSEEN: LazyLock<Regex> = LazyLock::new(|| pattern(r"[[\p{C}\p{Z}]--\x20]"));
    static UNSAFE: LazyLock<Regex> = LazyLock::new(|| pattern(r"[^\p{L}\p{N}_ .()+,=@-]"));

    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    // A letter with an accent is one character, however it was typed.
    let name: String = name.nfc().collect();
    let name = UNSEEN.replace_all(&name, "");
    let name = UNSAFE.replace_all(&name, "_");
    let name = name.trim_matches([' ', '.']);
    let name: String = name.chars().take(LONGEST_NAME).collect();
    if name.is_empty() {
        fallback.to_owned()
    } else {
        name
    }
}

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the tests use this pattern")
}

/// The `Content-Disposition` header of a file. `kind` is `attachment` for one to save, and
/// `inline` for one to show. A client that doesn't know the second form of the name takes the
/// first, which has only ASCII.
pub fn content_disposition(name: &str, kind: &str) -> String {
    const PLAIN: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'_')
        .remove(b'.')
        .remove(b'-')
        .remove(b'~');
    let is_safe = |c: char| c.is_ascii() && c != '"' && c != '\\';
    let ascii: String = name
        .chars()
        .map(|c| if is_safe(c) { c } else { '_' })
        .collect();
    let encoded = utf8_percent_encode(name, PLAIN);
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}
