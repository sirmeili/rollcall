//! The values in a slicer's files. Each may be missing, or not what it should be: then it is None.

use std::sync::LazyLock;

use regex::Regex;

use crate::spaces::without_spaces;

/// More grams or seconds than any print takes. Up to here, a file's numbers can be added and
/// multiplied without a thought for how large they get.
const LARGEST: f64 = 1e9;

/// A number of grams or seconds, written as Python reads one.
pub fn number(value: &str) -> Option<f64> {
    let value = without_spaces(value);
    let number: f64 = without_underscores(value)?.parse().ok()?;
    // This refuses "nan" and "inf" too.
    (0.0..=LARGEST).contains(&number).then_some(number)
}

/// `1_000` is 1000, but only with a digit on both sides.
fn without_underscores(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let is_digit = |at: Option<usize>| {
        let byte = at.and_then(|at| bytes.get(at));
        byte.is_some_and(u8::is_ascii_digit)
    };
    let mut underscores = value.match_indices('_');
    let is_right = underscores.all(|(at, _)| is_digit(at.checked_sub(1)) && is_digit(Some(at + 1)));
    is_right.then(|| value.replace('_', ""))
}

pub fn grams(value: &str) -> Option<i64> {
    number(value).map(|grams| whole_part(grams.ceil()))
}

pub fn seconds(value: &str) -> Option<i64> {
    number(value).map(|seconds| whole_part(seconds.round_ties_even()))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "it is a whole number, and at most LARGEST"
)]
fn whole_part(number: f64) -> i64 {
    number as i64
}

/// A whole number from 1: how plates and filaments are numbered.
pub fn whole(value: &str) -> Option<i64> {
    let digits = without_spaces(value);
    let is_number = value.len() <= 9 && digits.bytes().all(|byte| byte.is_ascii_digit());
    let number = digits.parse().ok().filter(|_| is_number)?;
    (number >= 1).then_some(number)
}

/// RRGGBB, of `#RRGGBB` or `#RRGGBBAA`.
pub fn color(value: &str) -> Option<String> {
    static HEX: LazyLock<Regex> = LazyLock::new(|| {
        let hex = "^#?([0-9a-fA-F]{6})(?:[0-9a-fA-F]{2})?$";
        Regex::new(hex).expect("the tests use this pattern")
    });
    let found = HEX.captures(without_spaces(value))?;
    Some(found[1].to_uppercase())
}

/// A text without the spaces around it. None if nothing is left.
pub fn text(value: &str) -> Option<String> {
    let text = without_spaces(value);
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// What Python 3.12's `float` makes of the same text.
    #[rstest]
    #[case("1.5", Some(1.5))]
    #[case(" +1_0.2_5e-1\n", Some(1.025))]
    #[case(".5", Some(0.5))]
    #[case("5.", Some(5.0))]
    #[case("0", Some(0.0))]
    #[case("-1", None)]
    #[case("nan", None)]
    #[case("Infinity", None)]
    #[case("1e999", None)]
    #[case("1e10", None)]
    #[case("_1", None)]
    #[case("1_", None)]
    #[case("1__0", None)]
    #[case("1_.0", None)]
    #[case("0x10", None)]
    #[case("1,5", None)]
    #[case("", None)]
    fn a_number_is_read_or_unknown(#[case] value: &str, #[case] expected: Option<f64>) {
        assert_eq!(number(value), expected);
    }

    #[test]
    fn grams_are_rounded_up_and_seconds_to_the_nearest() {
        assert_eq!(
            [grams("1.01"), grams("2"), grams("-0")],
            [Some(2), Some(2), Some(0)]
        );
        assert_eq!(
            [seconds("1.5"), seconds("2.5"), seconds("x")],
            [Some(2), Some(2), None]
        );
    }

    #[rstest]
    #[case("7", Some(7))]
    #[case(" 007 ", Some(7))]
    #[case("999999999", Some(999_999_999))]
    #[case("1000000000", None)]
    #[case("0", None)]
    #[case("+1", None)]
    #[case("1.0", None)]
    #[case(" ", None)]
    fn plates_and_filaments_count_from_one(#[case] value: &str, #[case] expected: Option<i64>) {
        assert_eq!(whole(value), expected);
    }

    #[rstest]
    #[case("#ff8800", Some("FF8800"))]
    #[case(" FF880012 ", Some("FF8800"))]
    #[case("#ff88001", None)]
    #[case("red", None)]
    #[case("", None)]
    fn a_color_has_six_digits(#[case] value: &str, #[case] expected: Option<&str>) {
        assert_eq!(color(value).as_deref(), expected);
    }
}
