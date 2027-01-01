//! How a header is read.

use axum::http::HeaderValue;

/// A header's value as text. HTTP doesn't say how to read bytes that aren't ASCII; the Python
/// server takes each as the Latin-1 character with that number.
pub fn latin1(value: &HeaderValue) -> String {
    value
        .as_bytes()
        .iter()
        .map(|byte| char::from(*byte))
        .collect()
}
