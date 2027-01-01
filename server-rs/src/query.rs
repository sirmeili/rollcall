//! Reading the values in a URL's query, and saying what is wrong with them.
//!
//! Every value is checked before the request is refused, so the answer names all the mistakes.
//! It never repeats a value, which may be a secret sent by accident.

use axum::http::Uri;
use jiff::civil::Date;
use percent_encoding::percent_decode_str;
use serde::Serialize;
use uuid::Uuid;

use crate::answers::Failure;
use crate::dates::read_date;
use crate::fields::{Choice, Mistake, choice, flag};
use crate::json::Json;
use crate::numbers::whole_number;
use crate::values::read_uuid;

const NOT_A_NUMBER: &str = "Input should be a valid integer, unable to parse string as an integer";

/// One mistake, in the form that FastAPI gave it in release 1.4.0.
#[derive(Debug, Serialize)]
pub struct Problem {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(rename = "loc")]
    place: Vec<Place>,
    #[serde(rename = "msg")]
    message: String,
}

impl Problem {
    pub fn new(kind: &'static str, place: Vec<Place>, message: String) -> Self {
        Self {
            kind,
            place,
            message,
        }
    }
}

/// Where it is: a name, or a number for one of several values with that name.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum Place {
    Name(&'static str),
    /// A name that only the client uses.
    Sent(String),
    Number(usize),
}

pub struct Query {
    values: Vec<(String, String)>,
    problems: Vec<Problem>,
}

impl Query {
    /// Read the part of a URL after the `?`.
    pub fn parse(query: &str) -> Self {
        Self {
            values: form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect(),
            problems: Vec::new(),
        }
    }

    /// Every value with this name, each of which must be one of `allowed`.
    pub fn choices(&mut self, name: &'static str, allowed: &[&str]) -> Vec<String> {
        let given: Vec<String> = self
            .values
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .collect();
        for (number, value) in given.iter().enumerate() {
            if !allowed.contains(&value.as_str()) {
                let message = format!("String should match pattern '^({})$'", allowed.join("|"));
                let place = vec![
                    Place::Name("query"),
                    Place::Name(name),
                    Place::Number(number),
                ];
                self.problems.push(Problem {
                    kind: "string_pattern_mismatch",
                    place,
                    message,
                });
            }
        }
        given
    }

    /// One of `allowed`, or the first of them if it isn't given.
    pub fn choice(&mut self, name: &'static str, allowed: &[&'static str]) -> &'static str {
        self.optional_choice(name, allowed).unwrap_or(allowed[0])
    }

    /// One of `allowed`, which are at least two.
    pub fn optional_choice(
        &mut self,
        name: &'static str,
        allowed: &[&'static str],
    ) -> Option<&'static str> {
        let given = self.last(name)?;
        let found = allowed.iter().find(|choice| **choice == given).copied();
        if found.is_none() {
            let message = format!("Input should be {}", either(allowed));
            self.problem(name, "enum", message);
        }
        found
    }

    /// Every value with this name.
    pub fn chosen<T: Choice>(&mut self, name: &'static str) -> Vec<T> {
        let given = self.values.iter().filter(|(key, _)| key == name);
        let mut found = Vec::new();
        for (number, (_, value)) in given.enumerate() {
            match choice(Json::Text(value.clone())) {
                Ok(value) => found.push(value),
                Err((kind, message)) => {
                    let place = vec![
                        Place::Name("query"),
                        Place::Name(name),
                        Place::Number(number),
                    ];
                    self.problems.push(Problem::new(kind, place, message));
                }
            }
        }
        found
    }

    /// A value that must be given.
    pub fn required_choice<T: Choice>(&mut self, name: &'static str) -> Option<T> {
        let Some(value) = self.last(name) else {
            self.problem(name, "missing", "Field required".to_owned());
            return None;
        };
        self.read(name, value, choice)
    }

    /// Yes or no. No, if it isn't given.
    pub fn flag(&mut self, name: &'static str) -> bool {
        let value = self.last(name);
        value.is_some_and(|value| self.read(name, value, flag) == Some(true))
    }

    /// Read a value as a text in a body is read.
    fn read<T>(
        &mut self,
        name: &'static str,
        value: String,
        read: impl FnOnce(Json) -> Result<T, Mistake>,
    ) -> Option<T> {
        read(Json::Text(value))
            .map_err(|(kind, message)| self.problem(name, kind, message))
            .ok()
    }

    /// What was read from the path. Ask for it before the values.
    pub fn of_path<T>(&mut self, read: Result<T, Problem>) -> Option<T> {
        read.map_err(|problem| self.problems.push(problem)).ok()
    }

    pub fn date(&mut self, name: &'static str) -> Option<Date> {
        match read_date(&self.last(name)?) {
            Ok(date) => Some(date),
            Err(mistake) => {
                self.problem(name, mistake.kind, mistake.message);
                None
            }
        }
    }

    /// A text of at most `longest` characters.
    pub fn text(&mut self, name: &'static str, longest: usize) -> Option<String> {
        let text = self.last(name)?;
        if text.chars().count() > longest {
            let message = format!("String should have at most {longest} characters");
            self.problem(name, "string_too_long", message);
        }
        Some(text)
    }

    /// Every value with this name, at most `most` of them, each of at most `longest` characters.
    pub fn texts(&mut self, name: &'static str, longest: usize, most: usize) -> Vec<String> {
        let given: Vec<String> = self
            .values
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .collect();
        // Too many is the only problem told, as in FastAPI, which stops at the one over.
        if given.len() > most {
            let message = format!(
                "List should have at most {most} items after validation, not {}",
                given.len()
            );
            self.problem(name, "too_long", message);
            return given;
        }
        for (number, text) in given.iter().enumerate() {
            if text.chars().count() > longest {
                let message = format!("String should have at most {longest} characters");
                let place = vec![
                    Place::Name("query"),
                    Place::Name(name),
                    Place::Number(number),
                ];
                self.problems
                    .push(Problem::new("string_too_long", place, message));
            }
        }
        given
    }

    pub fn number(&mut self, name: &'static str) -> Option<i64> {
        let number = whole_number(&self.last(name)?);
        if number.is_none() {
            self.problem(name, "int_parsing", NOT_A_NUMBER.to_owned());
        }
        number
    }

    pub fn number_between(
        &mut self,
        name: &'static str,
        least: i64,
        most: i64,
        default: i64,
    ) -> i64 {
        let Some(number) = self.number(name) else {
            return default;
        };
        if number < least {
            let message = format!("Input should be greater than or equal to {least}");
            self.problem(name, "greater_than_equal", message);
        }
        if number > most {
            let message = format!("Input should be less than or equal to {most}");
            self.problem(name, "less_than_equal", message);
        }
        number
    }

    /// Refuse the request if any value was wrong. The mistakes are in the order the values were
    /// asked for.
    pub fn check(self) -> Result<(), Failure> {
        if self.problems.is_empty() {
            Ok(())
        } else {
            Err(Failure::Invalid(self.problems))
        }
    }

    /// What `build` makes of the values, unless there was something wrong with one.
    pub fn finish<T>(self, build: impl FnOnce() -> Option<T>) -> Result<T, Failure> {
        match build() {
            Some(built) if self.problems.is_empty() => Ok(built),
            _ => Err(Failure::Invalid(self.problems)),
        }
    }

    /// When a name is given more than once, its last value counts.
    fn last(&self, name: &str) -> Option<String> {
        let (_, value) = self.values.iter().rfind(|(key, _)| key == name)?;
        Some(value.clone())
    }

    /// Add a mistake that this module doesn't look for itself.
    pub fn problem(&mut self, name: &'static str, kind: &'static str, message: String) {
        self.problems.push(Problem {
            kind,
            place: vec![Place::Name("query"), Place::Name(name)],
            message,
        });
    }
}

/// The number that a path such as `/api/v1/spools/7` ends with. `name` is what the route calls it.
pub fn id_in_path(name: &'static str, uri: &Uri) -> Result<i64, Failure> {
    number_in_path(name, uri).map_err(refused)
}

/// The same, for a route that names every mistake at once.
pub fn number_in_path(name: &'static str, uri: &Uri) -> Result<i64, Problem> {
    number_of_part(name, &part_of_path(uri, 0))
}

/// The number before the last part of a path such as `/api/v1/spools/7/events`.
pub fn number_before_last(name: &'static str, uri: &Uri) -> Result<i64, Problem> {
    number_of_part(name, &part_of_path(uri, 1))
}

/// The UUID there. The database has it as `Uuid::simple` writes it.
pub fn uuid_before_last(name: &'static str, uri: &Uri) -> Result<Uuid, Problem> {
    uuid_of_part(name, &part_of_path(uri, 1))
}

/// The UUID that a path ends with.
pub fn uuid_in_path(name: &'static str, uri: &Uri) -> Result<Uuid, Problem> {
    uuid_of_part(name, &part_of_path(uri, 0))
}

fn uuid_of_part(name: &'static str, part: &str) -> Result<Uuid, Problem> {
    read_uuid(part).map_err(|(kind, message)| {
        let place = vec![Place::Name("path"), Place::Name(name)];
        Problem::new(kind, place, message)
    })
}

/// The answer when only the path can be wrong.
pub fn refused(problem: Problem) -> Failure {
    Failure::Invalid(vec![problem])
}

/// The number before the last two parts of a path such as `/api/v1/requests/7/holds/2`.
pub fn number_before_two(name: &'static str, uri: &Uri) -> Result<i64, Problem> {
    number_of_part(name, &part_of_path(uri, 2))
}

/// The number before the last three parts of `/api/v1/requests/7/choices/2/holds`.
pub fn number_before_three(name: &'static str, uri: &Uri) -> Result<i64, Problem> {
    number_of_part(name, &part_of_path(uri, 3))
}

fn number_of_part(name: &'static str, part: &str) -> Result<i64, Problem> {
    whole_number(part).ok_or_else(|| {
        let place = vec![Place::Name("path"), Place::Name(name)];
        Problem::new("int_parsing", place, NOT_A_NUMBER.to_owned())
    })
}

/// One part of a path, counted from its end: 0 is the last.
pub fn part_of_path(uri: &Uri, from_end: usize) -> String {
    let part = uri.path().rsplit('/').nth(from_end).unwrap_or_default();
    percent_decode_str(part).decode_utf8_lossy().into_owned()
}

/// Without the spaces around it, and in lower case: how a text is compared.
pub fn tidy(text: &str) -> String {
    text.trim().to_lowercase()
}

/// `'day', 'week' or 'month'`
fn either(choices: &[&str]) -> String {
    let quoted: Vec<String> = choices.iter().map(|choice| format!("'{choice}'")).collect();
    match quoted.split_last() {
        Some((last, others)) if !others.is_empty() => format!("{} or {last}", others.join(", ")),
        _ => quoted.concat(),
    }
}
