//! Whole numbers written as text, in a setting or a query.

/// The number, in each of the ways Python's Pydantic reads one: with spaces around it, a sign,
/// single underscores between digits (`1_000`) or only zeros after a point (`5.0`). None if it
/// isn't a whole number. One too large for the type is the largest there is.
pub fn whole_number(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits = match digits.split_once('.') {
        Some((digits, zeros)) if !zeros.is_empty() && zeros.bytes().all(|zero| zero == b'0') => {
            digits
        }
        Some(_) => return None,
        None => digits,
    };
    let mut number: i64 = 0;
    for part in digits.split('_') {
        if part.is_empty() || !part.bytes().all(|digit| digit.is_ascii_digit()) {
            return None;
        }
        for digit in part.bytes() {
            let digit = i64::from(digit - b'0');
            number = number.saturating_mul(10).saturating_add(digit);
        }
    }
    Some(if negative { -number } else { number })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_can_be_written_in_several_ways() {
        for (text, number) in [
            ("7", 7),
            (" 007\n", 7),
            ("+7", 7),
            ("-7", -7),
            ("1_000", 1000),
            ("7.000", 7),
            ("9223372036854775807", i64::MAX),
            ("99999999999999999999", i64::MAX),
        ] {
            assert_eq!(whole_number(text), Some(number), "{text:?}");
        }
    }

    #[test]
    fn anything_else_is_not_a_number() {
        for text in [
            "", " ", "-", "+", "+-7", "--7", "- 7", "1 000", "1__000", "_1", "1_", "7.5", "7.",
            ".0", "0x7", "1e3", "٧", "seven", "7.0.0",
        ] {
            assert_eq!(whole_number(text), None, "{text:?}");
        }
    }
}
