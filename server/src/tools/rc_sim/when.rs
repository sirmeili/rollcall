//! The time given with `--at`, in the forms that Python's `datetime.fromisoformat` reads: a date,
//! then any one character and a time, with or without separators, such as
//! `2026-11-01T09:00:00-05:00` or `20261101 0900Z`.

use time::{Date, Month, Weekday};

use crate::python::repr_text;

/// The time as the server is sent it, with its time zone if it has one.
pub struct When {
    pub text: String,
    pub has_zone: bool,
}

pub fn check(text: &str) -> Result<(), String> {
    let when = parse(text);
    when.map(|_| ())
        .ok_or_else(|| format!("invalid fromisoformat value: {}", repr_text(text)))
}

pub fn parse(text: &str) -> Option<When> {
    let (date, rest) = date(text)?;
    let mut separator = rest.chars();
    let time = match separator.next() {
        None => "00:00",
        Some(_) => separator.as_str(),
    };
    let zone_at = time.find(['+', '-', 'Z']);
    let (time, zone) = time.split_at(zone_at.unwrap_or(time.len()));
    let time = clock(time)?;

    let mut text = format!("{date}T{}:{:02}", time.hours_and_minutes(), time.second);
    if time.micros > 0 {
        text += &format!(".{:06}", time.micros);
    }
    if !zone.is_empty() {
        text += &offset(zone)?;
    }
    Some(When {
        text,
        has_zone: !zone.is_empty(),
    })
}

/// `2026-11-01`, `20261101`, `2026-W44-7` or `2026W447`, and what follows it.
fn date(text: &str) -> Option<(Date, &str)> {
    let year = i32::try_from(digits(text.get(..4)?)?).ok()?;
    if year == 0 {
        return None;
    }
    let rest = &text[4..];
    let (dashed, rest) = match rest.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let week = rest.strip_prefix('W');
    let rest = week.unwrap_or(rest);
    let first = u8::try_from(digits(rest.get(..2)?)?).ok()?;
    let rest = &rest[2..];
    // A week may stand without its day.
    let day_follows = if dashed {
        rest.starts_with('-')
    } else {
        rest.starts_with(|c: char| c.is_ascii_digit())
    };
    if week.is_some() && !day_follows {
        return Some((
            Date::from_iso_week_date(year, first, Weekday::Monday).ok()?,
            rest,
        ));
    }
    let rest = if dashed {
        rest.strip_prefix('-')?
    } else {
        rest
    };
    let size = if week.is_some() { 1 } else { 2 };
    let day = u8::try_from(digits(rest.get(..size)?)?).ok()?;
    let rest = &rest[size..];
    let date = if week.is_some() {
        let day = (1..=7)
            .contains(&day)
            .then(|| Weekday::Monday.nth_next(day - 1))?;
        Date::from_iso_week_date(year, first, day)
    } else {
        Date::from_calendar_date(year, Month::try_from(first).ok()?, day)
    };
    Some((date.ok()?, rest))
}

/// A time of day, or how far a time zone is from UTC.
struct Clock {
    hour: u32,
    minute: u32,
    second: u32,
    micros: u32,
}

impl Clock {
    fn hours_and_minutes(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

/// `09`, `09:00`, `09:00:30` or `09:00:30.5`, or the same without colons.
fn clock(text: &str) -> Option<Clock> {
    let (whole, fraction) = match text.split_once(['.', ',']) {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    let parts: Vec<&str> = if whole.contains(':') {
        whole.split(':').collect()
    } else {
        let pairs = whole.as_bytes().chunks(2);
        pairs.map(str::from_utf8).collect::<Result<_, _>>().ok()?
    };
    if parts.len() > 3 || parts.iter().any(|part| part.len() != 2) {
        return None;
    }
    let numbers: Vec<u32> = parts.into_iter().map(digits).collect::<Option<_>>()?;
    let part = |number: usize| numbers.get(number).copied().unwrap_or(0);
    let micros = match fraction {
        // Only seconds have a fraction. What is past the sixth digit is dropped.
        Some(fraction) if numbers.len() == 3 => {
            let all_digits = fraction.bytes().all(|byte| byte.is_ascii_digit());
            let six = format!("{fraction:0<6}");
            digits(six.get(..6)?).filter(|_| all_digits)?
        }
        Some(_) => return None,
        None => 0,
    };
    let clock = Clock {
        hour: *numbers.first()?,
        minute: part(1),
        second: part(2),
        micros,
    };
    (clock.hour < 24 && clock.minute < 60 && clock.second < 60).then_some(clock)
}

/// `Z`, or a sign and a time, as Python writes it: with no more parts than it needs.
fn offset(text: &str) -> Option<String> {
    if text == "Z" {
        return Some("+00:00".to_owned());
    }
    let clock = clock(&text[1..])?;
    let mut offset = clock.hours_and_minutes();
    if clock.second > 0 || clock.micros > 0 {
        offset += &format!(":{:02}", clock.second);
    }
    if clock.micros > 0 {
        offset += &format!(".{:06}", clock.micros);
    }
    // Text that starts with Z and goes on is no time zone.
    let sign = if offset == "00:00" { "+" } else { &text[..1] };
    (!text.starts_with('Z')).then(|| format!("{sign}{offset}"))
}

fn digits(text: &str) -> Option<u32> {
    let only_digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    only_digits.then(|| text.parse().ok()).flatten()
}
