//! A report's JSON, read as Python's `json.loads` read it. That also takes NaN, Infinity and
//! -Infinity, and numbers too large for a float. No field that is read takes a float, or a number
//! that large, so they are read as null. A whole number of more than 4300 digits is refused, as
//! Python refuses it.

use serde_json::Value;

/// The most digits Python reads in a whole number.
const MOST_DIGITS: usize = 4300;

pub fn decode(text: &str) -> Option<Value> {
    serde_json::from_str(&as_python_reads_it(text)?).ok()
}

/// The text with each NaN, Infinity, -Infinity and infinite number outside a string as null, and
/// -0 as 0: serde_json reads -0 as a float, Python as the whole number 0.
fn as_python_reads_it(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let not_a_number = ["NaN", "Infinity", "-Infinity"]
            .into_iter()
            .find(|word| rest.starts_with(word));
        let (length, instead) = if let Some(word) = not_a_number {
            (word.len(), Some("null"))
        } else if rest.starts_with('"') {
            (string_length(rest), None)
        } else if let Some(length) = number_length(rest) {
            let number = &rest[..length];
            let digits = number.trim_start_matches('-');
            if digits.len() > MOST_DIGITS && digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let instead = if number == "-0" {
                Some("0")
            } else {
                number
                    .parse::<f64>()
                    .is_ok_and(f64::is_infinite)
                    .then_some("null")
            };
            (length, instead)
        } else {
            (rest.chars().next().map_or(1, char::len_utf8), None)
        };
        if let Some(instead) = instead {
            out.push_str(&text[copied..at]);
            out.push_str(instead);
            copied = at + length;
        }
        at += length;
    }
    out.push_str(&text[copied..]);
    Some(out)
}

/// The length of the string this starts with, to after its closing quote or to the end of the text.
fn string_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut at = 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The length of the JSON number this starts with: `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][-+]?[0-9]+)?`.
fn number_length(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let digits_from = |from: usize| {
        let count = bytes[from.min(bytes.len())..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        from + count
    };
    let mut at = usize::from(bytes.first() == Some(&b'-'));
    match bytes.get(at) {
        Some(b'0') => at += 1,
        Some(b'1'..=b'9') => at = digits_from(at),
        _ => return None,
    }
    if bytes.get(at) == Some(&b'.') && digits_from(at + 1) > at + 1 {
        at = digits_from(at + 1);
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(at + 1), Some(b'-' | b'+')));
        let exponent = at + 1 + sign;
        if digits_from(exponent) > exponent {
            at = digits_from(exponent);
        }
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_python_reads_as_floats_is_null() {
        let text = r#"{"a": NaN, "b": Infinity, "c": -Infinity, "d": [1e400, -1E+400, 1.5e999]}"#;

        assert_eq!(
            decode(text),
            Some(json!({"a": null, "b": null, "c": null, "d": [null, null, null]}))
        );
    }

    #[test]
    fn other_numbers_are_read_as_they_are() {
        let text = r#"[0, -1, 12, 1.5, 2e3, 1e-400, 1.7976931348623157e308, 0.5E-3]"#;

        assert_eq!(decode(text), serde_json::from_str(text).ok());
        assert_eq!(decode("[-0, -0.0, -0e0]"), Some(json!([0, -0.0, -0.0])));
    }

    #[test]
    fn a_whole_number_too_large_for_a_float_is_null() {
        let large = "9".repeat(400);
        assert_eq!(
            decode(&format!("[{large}, -{large}]")),
            Some(json!([null, null]))
        );
        assert_eq!(decode(&format!("[{large}.0]")), Some(json!([null])));
    }

    #[test]
    fn a_whole_number_of_more_than_4300_digits_is_refused() {
        let most = "1".repeat(MOST_DIGITS);
        assert_eq!(decode(&format!("[{most}]")), Some(json!([null])));
        assert_eq!(decode(&format!("[-{most}]")), Some(json!([null])));

        let too_many = "1".repeat(MOST_DIGITS + 1);
        assert_eq!(decode(&format!("[{too_many}]")), None);
        assert_eq!(decode(&format!("[{too_many}.5]")), Some(json!([null])));
        assert_eq!(decode(&format!("[{too_many}e0]")), Some(json!([null])));
    }

    #[test]
    fn strings_are_left_as_they_are() {
        assert_eq!(decode(r#"["é NaN", "\\"]"#), Some(json!(["é NaN", "\\"])));
        let text = r#"{"NaN": "NaN Infinity -Infinity 1e400 \" NaN \\", "k\"": "1e400"}"#;

        assert_eq!(
            decode(text),
            Some(json!({"NaN": "NaN Infinity -Infinity 1e400 \" NaN \\", "k\"": "1e400"}))
        );
    }

    #[test]
    fn what_python_refuses_is_refused() {
        for text in [
            "-NaN",
            "NaNx",
            "[Infinityy]",
            "[1e400x]",
            "[01]",
            "[1.]",
            "[.5]",
            "[1e]",
            "[+1]",
            "[é]",
            "[1é]",
            "[nan]",
            "[inf]",
            "{NaN: 1}",
            r#"{"a": "unclosed}"#,
            "",
        ] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
