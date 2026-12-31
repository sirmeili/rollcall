//! Reading the base64 that phones send, as leniently as the Python server always has: with or
//! without padding, in either alphabet, and with other characters between, which don't count. A
//! phone that could register before still can.

use std::iter::repeat_n;

/// The bytes that a text stands for. None: it is no base64.
pub fn read_base64url(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() {
        return None;
    }
    let missing = text.len().next_multiple_of(4) - text.len();
    let mut bytes = Vec::new();
    // Four digits of 6 bits make three bytes. `digits` counts those since the last whole three.
    let (mut digits, mut padding, mut bits) = (0, 0, 0_u32);
    for character in text.bytes().chain(repeat_n(b'=', missing)) {
        if character == b'=' {
            if digits >= 2 {
                padding += 1;
                if digits + padding >= 4 {
                    // What comes after the end isn't read.
                    return Some(bytes);
                }
            }
            continue;
        }
        let Some(digit) = digit(character) else {
            continue;
        };
        padding = 0;
        bits = (bits << 6) | u32::from(digit);
        digits = (digits + 1) % 4;
        // Each digit but the first completes a byte. What is left over waits for the next.
        let left_over = match digits {
            1 => continue,
            2 => 4,
            3 => 2,
            _ => 0,
        };
        bytes.push((bits >> left_over) as u8);
    }
    (digits == 0).then_some(bytes)
}

fn digit(character: u8) -> Option<u8> {
    Some(match character {
        b'A'..=b'Z' => character - b'A',
        b'a'..=b'z' => character - b'a' + 26,
        b'0'..=b'9' => character - b'0' + 52,
        b'-' | b'+' => 62,
        b'_' | b'/' => 63,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Python's `urlsafe_b64decode` makes of each, with the padding added first.
    #[test]
    fn base64_is_read_as_python_reads_it() {
        for (text, bytes) in [
            ("", Some(vec![])),
            ("AQID", Some(vec![1, 2, 3])),
            ("AQI", Some(vec![1, 2])),
            ("AQ", Some(vec![1])),
            ("AQ==", Some(vec![1])),
            ("AQ=", Some(vec![1])),
            ("-_-_", Some(vec![251, 255, 191])),
            ("+/+/", Some(vec![251, 255, 191])),
            ("AQ==AQID", Some(vec![1])),
            ("AR", Some(vec![1])),
            ("A Q\nI!D", Some(vec![1, 2, 3])),
            ("AQ ID!!!", Some(vec![1, 2, 3])),
            ("AQ  I", Some(vec![1, 2])),
            ("====", Some(vec![])),
            ("A", None),
            ("AQIDA", None),
            ("é", None),
        ] {
            assert_eq!(read_base64url(text), bytes, "{text:?}");
        }
    }
}
