//! Reading a `Range` header, which asks for parts of a file, such as `bytes=0-99,200-`.

use axum::http::HeaderMap;
use axum::http::header::{HeaderName, IF_RANGE, RANGE};

use crate::numbers::whole_number;

/// A request for more parts than this gets the whole file.
const MOST: usize = 100;

#[derive(Debug, PartialEq)]
pub enum Ranges {
    All,
    /// Where each part starts, and where it has ended. In order, and none touches the next.
    Parts(Vec<(usize, usize)>),
    OutsideTheFile,
    /// What is wrong with the header.
    Mistake(&'static str),
}

/// What a request asks for of a file of this size. With the `ETag` and the date of the file that it
/// has a part of, it gets another part only if the file is still that one.
pub fn asked_for(request: &HeaderMap, size: usize, tag: &str, last_modified: &str) -> Ranges {
    let is_same = !request.contains_key(IF_RANGE)
        || [tag, last_modified].contains(&header(request, &IF_RANGE));
    if request.contains_key(RANGE) && is_same {
        read(header(request, &RANGE), size)
    } else {
        Ranges::All
    }
}

/// A request header's value, or an empty text without one that can be read.
pub fn header<'a>(request: &'a HeaderMap, name: &HeaderName) -> &'a str {
    let value = request.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default()
}

fn read(header: &str, size: usize) -> Ranges {
    let Some((unit, ranges)) = header.split_once('=') else {
        return Ranges::Mistake("Malformed range header.");
    };
    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return Ranges::Mistake("Only support bytes range");
    }
    if ranges.split(',').count() > MOST {
        return Ranges::All;
    }
    // Whatever isn't a range is passed over.
    let mut parts: Vec<(usize, usize)> = ranges
        .split(',')
        .filter_map(|range| part(range, size))
        .collect();
    if parts.is_empty() {
        return Ranges::Mistake("Range header: range must be requested");
    }
    if parts.iter().any(|(start, _)| *start >= size) {
        return Ranges::OutsideTheFile;
    }
    if parts.iter().any(|(start, end)| start >= end) {
        return Ranges::Mistake("Range header: start must be less than end");
    }
    parts.sort_unstable();
    Ranges::Parts(joined(&parts))
}

/// One range: `5-9`, `5-` for all from there, or `-5` for the last ones.
fn part(range: &str, size: usize) -> Option<(usize, usize)> {
    let (start, end) = range.split_once('-')?;
    let (start, end) = (start.trim(), end.trim());
    let last = if end.is_empty() {
        None
    } else {
        Some(position(end)?)
    };
    if start.is_empty() {
        return Some((size.saturating_sub(last?), size));
    }
    let end = last.map_or(size, |last| last.saturating_add(1).min(size));
    Some((position(start)?, end))
}

fn position(text: &str) -> Option<usize> {
    whole_number(text).and_then(|number| usize::try_from(number).ok())
}

/// The parts, with those that touch or overlap made one.
fn joined(parts: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for &(start, end) in parts {
        match joined.last_mut() {
            Some((_, last_end)) if start <= *last_end => *last_end = end.max(*last_end),
            _ => joined.push((start, end)),
        }
    }
    joined
}
