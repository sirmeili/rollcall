//! The names that uploaded files had: made safe to keep, and given back with a download.

use std::sync::LazyLock;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

pub const LONGEST_NAME: usize = 255;

/// The name without the folders it was in, or characters that aren't safe in one. `otherwise` when
/// nothing is left.
pub fn clean(name: &str, otherwise: &str) -> String {
    // What Python doesn't print: control characters, and every space but the plain one.
    static UNSEEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{C}\p{Z}--\x20]").expect("it is always the same"));
    static UNSAFE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}_ .()+,=@-]").expect("it is always the same"));
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let base: String = base.nfc().collect();
    let seen = UNSEEN.replace_all(&base, "");
    let safe = UNSAFE.replace_all(&seen, "_");
    let kept: String = safe
        .trim_matches([' ', '.'])
        .chars()
        .take(LONGEST_NAME)
        .collect();
    if kept.is_empty() {
        otherwise.to_owned()
    } else {
        kept
    }
}

/// What a `Content-Disposition` header says of a file that a browser shows by itself, with a
/// simpler name for programs that only know ASCII.
pub fn shown_as(name: &str) -> String {
    const CODED: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'_')
        .remove(b'.')
        .remove(b'-')
        .remove(b'~');
    let simple: String = name
        .chars()
        .map(|character| match character {
            '"' | '\\' => '_',
            _ if character.is_ascii() => character,
            _ => '_',
        })
        .collect();
    let coded = utf8_percent_encode(name, CODED);
    format!("inline; filename=\"{simple}\"; filename*=UTF-8''{coded}")
}
