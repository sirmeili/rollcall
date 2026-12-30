//! Reading the values in a URL's query, and saying what is wrong with them.
//!
//! Every value is checked before the request is refused, so the answer names all the mistakes.
//! It never repeats a value, which may be a secret sent by accident.

use serde::Serialize;

use crate::numbers::whole_number;

/// One mistake, in the form the Python server's FastAPI gives it.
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

    /// A text of at most `longest` characters.
    pub fn text(&mut self, name: &'static str, longest: usize) -> Option<String> {
        let text = self.last(name)?;
        if text.chars().count() > longest {
            let message = format!("String should have at most {longest} characters");
            self.problem(name, "string_too_long", message);
        }
        Some(text)
    }

    pub fn number(&mut self, name: &'static str) -> Option<i64> {
        let number = whole_number(&self.last(name)?);
        if number.is_none() {
            let message =
                "Input should be a valid integer, unable to parse string as an integer".to_owned();
            self.problem(name, "int_parsing", message);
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

    /// The mistakes found, in the order the values were asked for.
    pub fn problems(self) -> Vec<Problem> {
        self.problems
    }

    /// When a name is given more than once, its last value counts.
    fn last(&self, name: &str) -> Option<String> {
        let (_, value) = self.values.iter().rfind(|(key, _)| key == name)?;
        Some(value.clone())
    }

    fn problem(&mut self, name: &'static str, kind: &'static str, message: String) {
        self.problems.push(Problem {
            kind,
            place: vec![Place::Name("query"), Place::Name(name)],
            message,
        });
    }
}
