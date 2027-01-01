//! Checking the fields of a JSON body, and saying what is wrong with them.
//!
//! ```ignore
//! let name = fields.required("name", text(1, 100));
//! let role = fields.optional("role", choice);
//! let on = fields.or_default("on", true, flag);
//! let new = fields.finish(|| Some(New { name: name?, role, on: on? }))?;
//! ```
//!
//! Numbers, IDs and times are read by values.rs. Like the query's values (query.rs), every field is checked before the request is refused, and
//! no value is repeated. Ask for the fields in the order in which the API's documentation has
//! them: the answer names the mistakes in that order.

use std::collections::HashMap;

use axum::http::Uri;
use serde::de::DeserializeOwned;
use serde::de::IntoDeserializer;
use serde::de::value::Error;

use crate::answers::Failure;
use crate::json::Json;
use crate::query::{Place, Problem, number_in_path, refused};
use crate::values::number;

/// What is wrong with a value: the type of mistake, and a sentence.
pub type Mistake = (&'static str, String);

pub struct Fields {
    /// Those not yet asked for. None: the body isn't an object, which `problems` says.
    left: Option<Vec<(String, Json)>>,
    /// Where they are: in the body, or in one object of a list in it.
    place: Vec<Place>,
    problems: Vec<Problem>,
    /// Said last: what is wrong with the body as a whole.
    not_an_object: Option<Problem>,
}

impl Fields {
    /// The body's fields. None: there was no body.
    pub fn of_body(body: Option<Json>) -> Self {
        let place = vec![Place::Name("body")];
        match body {
            Some(value) => Self::of(value, place),
            None => {
                let missing = Problem::new("missing", place.clone(), "Field required".to_owned());
                Self::nothing(place, missing)
            }
        }
    }

    /// The arguments of an MCP tool (mcp/). They are in nothing, so a mistake is told with only
    /// the name of its field.
    pub fn of_arguments(arguments: Json) -> Self {
        Self::of(arguments, Vec::new())
    }

    fn of(value: Json, place: Vec<Place>) -> Self {
        if let Json::Object(fields) = value {
            return Self {
                left: Some(fields),
                place,
                problems: Vec::new(),
                not_an_object: None,
            };
        }
        let message = "Input should be a valid dictionary or object to extract fields from";
        let problem = Problem::new("model_attributes_type", place.clone(), message.to_owned());
        Self::nothing(place, problem)
    }

    fn nothing(place: Vec<Place>, why: Problem) -> Self {
        Self {
            left: None,
            place,
            problems: Vec::new(),
            not_an_object: Some(why),
        }
    }

    /// A field that must be there. None if there is something wrong, which `finish` will say.
    pub fn required<T>(
        &mut self,
        name: &'static str,
        read: impl FnOnce(Json) -> Result<T, Mistake>,
    ) -> Option<T> {
        self.left.as_ref()?;
        let Some(value) = self.take(name) else {
            self.problem(name, missing());
            return None;
        };
        self.read(name, value, read)
    }

    /// A field that may be left out or null, which both give None.
    pub fn optional<T>(
        &mut self,
        name: &'static str,
        read: impl FnOnce(Json) -> Result<T, Mistake>,
    ) -> Option<T> {
        match self.take(name)? {
            Json::Null => None,
            value => self.read(name, value, read),
        }
    }

    /// A field that may be left out, but not null.
    pub fn or_default<T>(
        &mut self,
        name: &'static str,
        default: T,
        read: impl FnOnce(Json) -> Result<T, Mistake>,
    ) -> Option<T> {
        match self.take(name) {
            None => Some(default),
            Some(value) => self.read(name, value, read),
        }
    }

    /// A list of at most `most` objects, whose fields `read` reads. Left out, it is empty.
    pub fn list<T>(
        &mut self,
        name: &'static str,
        most: usize,
        read: impl Fn(Fields) -> Result<T, Failure>,
    ) -> Result<Vec<T>, Failure> {
        let mut found = Vec::new();
        for (number, item) in self.items(name, most).into_iter().enumerate() {
            let mut place = self.place_of(Place::Name(name));
            place.push(Place::Number(number));
            match read(Fields::of(item, place)) {
                Ok(item) => found.push(item),
                Err(Failure::Invalid(problems)) => self.problems.extend(problems),
                Err(failure) => return Err(failure),
            }
        }
        Ok(found)
    }

    /// The same, but it can't be left out.
    pub fn required_list<T>(
        &mut self,
        name: &'static str,
        most: usize,
        read: impl Fn(Fields) -> Result<T, Failure>,
    ) -> Result<Vec<T>, Failure> {
        if self.left.is_some() && !self.has(name) {
            self.problem(name, missing());
        }
        self.list(name, most, read)
    }

    /// A list of `least` to `most` values that aren't objects.
    pub fn values<T>(
        &mut self,
        name: &'static str,
        least: usize,
        most: usize,
        read: impl Fn(Json) -> Result<T, Mistake>,
    ) -> Option<Vec<T>> {
        let items = self.required(name, |value| match value {
            Json::List(items) => within(items, least, most),
            _ => Err(("list_type", "Input should be a valid list".to_owned())),
        })?;
        Some(self.each(name, items, read))
    }

    /// The same for at most `most` of them. Left out, it is empty.
    pub fn values_if_any<T>(
        &mut self,
        name: &'static str,
        most: usize,
        read: impl Fn(Json) -> Result<T, Mistake>,
    ) -> Vec<T> {
        let items = self.items(name, most);
        self.each(name, items, read)
    }

    fn each<T>(
        &mut self,
        name: &'static str,
        items: Vec<Json>,
        read: impl Fn(Json) -> Result<T, Mistake>,
    ) -> Vec<T> {
        let mut found = Vec::new();
        for (number, item) in items.into_iter().enumerate() {
            match read(item) {
                Ok(item) => found.push(item),
                Err((kind, message)) => {
                    let mut place = self.place_of(Place::Name(name));
                    place.push(Place::Number(number));
                    self.problems.push(Problem::new(kind, place, message));
                }
            }
        }
        found
    }

    /// An object of at most `most` texts. Left out, it is empty.
    pub fn texts_by_name(&mut self, name: &'static str, most: usize) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for (key, value) in self.entries(name, most) {
            if let Some(text) = self.item(name, Place::Sent(key.clone()), value) {
                found.push((key, text));
            }
        }
        found
    }

    /// An object of at most `most` whole numbers, whose names are numbers too. Left out, it is
    /// empty.
    pub fn numbers_by_number(&mut self, name: &'static str, most: usize) -> HashMap<i64, i64> {
        let mut found = HashMap::new();
        for (key, value) in self.entries(name, most) {
            let place = [
                self.place_of(Place::Name(name)),
                vec![Place::Sent(key.clone())],
            ]
            .concat();
            let read_key = number(Json::Text(key)).map_err(|(kind, message)| {
                let place = [place.clone(), vec![Place::Name("[key]")]].concat();
                self.problems.push(Problem::new(kind, place, message));
            });
            let read_value = number(value).map_err(|(kind, message)| {
                self.problems.push(Problem::new(kind, place, message));
            });
            if let (Ok(key), Ok(value)) = (read_key, read_value) {
                found.insert(key, value);
            }
        }
        found
    }

    /// What is in an object. A mistake about the object itself is told, and then nothing is.
    fn entries(&mut self, name: &'static str, most: usize) -> Vec<(String, Json)> {
        match self.take(name) {
            None => Vec::new(),
            Some(Json::Object(items)) if items.len() <= most => items,
            Some(Json::Object(_)) => {
                let message = format!(
                    "Dictionary should have at most {most} items after validation, not more"
                );
                self.problem(name, ("too_long", message));
                Vec::new()
            }
            Some(_) => {
                let message = "Input should be a valid dictionary".to_owned();
                self.problem(name, ("dict_type", message));
                Vec::new()
            }
        }
    }

    /// A list of at most `most` texts. Left out, it is empty.
    pub fn texts(&mut self, name: &'static str, most: usize) -> Vec<String> {
        let items = self.items(name, most).into_iter().enumerate();
        items
            .filter_map(|(number, value)| self.item(name, Place::Number(number), value))
            .collect()
    }

    /// The text at `at` in the list or object with this name.
    fn item(&mut self, name: &'static str, at: Place, value: Json) -> Option<String> {
        any_text(value)
            .map_err(|(kind, message)| {
                let mut place = self.place_of(Place::Name(name));
                place.push(at);
                self.problems.push(Problem::new(kind, place, message));
            })
            .ok()
    }

    /// What is in a list. A mistake about the list itself is told, and then nothing is.
    fn items(&mut self, name: &'static str, most: usize) -> Vec<Json> {
        match self.take(name) {
            None => Vec::new(),
            Some(Json::List(items)) => within(items, 0, most).unwrap_or_else(|mistake| {
                self.problem(name, mistake);
                Vec::new()
            }),
            Some(_) => {
                let message = "Input should be a valid list".to_owned();
                self.problem(name, ("list_type", message));
                Vec::new()
            }
        }
    }

    /// Something wrong outside the body. Say it before asking for the fields.
    pub fn add(&mut self, problem: Problem) {
        self.problems.push(problem);
    }

    /// Whether the body has a field, also if it is null. Ask before reading it.
    pub fn has(&self, name: &str) -> bool {
        let mut fields = self.left.iter().flatten();
        fields.any(|(known, _)| known == name)
    }

    /// Which of several forms the body has, as the field `name` says. The other fields are then
    /// asked for as usual, and a mistake in one says in which form it is. `expected` is how a
    /// mistake lists the forms.
    pub fn form(
        &mut self,
        name: &'static str,
        forms: &[&'static str],
        expected: &str,
    ) -> Option<&'static str> {
        self.left.as_ref()?;
        let sent = match self.take(name) {
            Some(Json::Text(sent) | Json::Number(sent)) => Some(sent),
            Some(Json::Null) => Some("None".to_owned()),
            _ => None,
        };
        let known = |sent: &String| forms.iter().copied().find(|form| form == sent);
        if let Some(form) = sent.as_ref().and_then(known) {
            self.place.push(Place::Name(form));
            return Some(form);
        }
        let (kind, message) = match sent {
            Some(sent) => {
                let message = format!(
                    "Input tag '{sent}' found using '{name}' does not match any of the expected \
                     tags: {expected}"
                );
                ("union_tag_invalid", message)
            }
            None => {
                let message = format!("Unable to extract tag using discriminator '{name}'");
                ("union_tag_not_found", message)
            }
        };
        // Without the form, nothing can be said about the other fields.
        self.left = None;
        self.not_an_object = Some(Problem::new(kind, self.place.clone(), message));
        None
    }

    /// The number at the end of the path, such as 7 in `/api/v1/users/7`. Ask for it before the
    /// fields.
    pub fn number_in_path(&mut self, name: &'static str, uri: &Uri) -> Option<i64> {
        self.of_path(number_in_path(name, uri))
    }

    /// What was read from the path (query.rs). Ask for it before the fields.
    pub fn of_path<T>(&mut self, read: Result<T, Problem>) -> Option<T> {
        read.map_err(|problem| self.problems.push(problem)).ok()
    }

    /// What `build` makes of the fields, unless there was something wrong with one, or one was
    /// sent that nobody asked for.
    pub fn finish<T>(mut self, build: impl FnOnce() -> Option<T>) -> Result<T, Failure> {
        // What is wrong with the body as a whole leaves no fields.
        for (name, _) in self.left.take().into_iter().flatten() {
            let place = self.place_of(Place::Sent(name));
            let message = "Extra inputs are not permitted".to_owned();
            self.problems
                .push(Problem::new("extra_forbidden", place, message));
        }
        self.finish_with_others(build)
    }

    /// The same, but fields that nobody asked for are ignored.
    pub fn finish_with_others<T>(
        mut self,
        build: impl FnOnce() -> Option<T>,
    ) -> Result<T, Failure> {
        self.problems.extend(self.not_an_object.take());
        match build() {
            Some(built) if self.problems.is_empty() => Ok(built),
            _ => Err(Failure::Invalid(self.problems)),
        }
    }

    /// The same, with something to check once every field by itself is right: `check` gives the
    /// sentence for what is wrong with them together.
    pub fn finish_if<T>(
        self,
        build: impl FnOnce() -> Option<T>,
        check: impl FnOnce(&T) -> Result<(), &'static str>,
    ) -> Result<T, Failure> {
        let place = self.place.clone();
        let built = self.finish(build)?;
        match check(&built) {
            Ok(()) => Ok(built),
            Err(why) => {
                let message = format!("Value error, {why}");
                Err(refused(Problem::new("value_error", place, message)))
            }
        }
    }

    /// Where the fields are, for a mistake about all of them.
    pub fn place(&self) -> Vec<Place> {
        self.place.clone()
    }

    fn take(&mut self, name: &str) -> Option<Json> {
        let fields = self.left.as_mut()?;
        let at = fields.iter().position(|(known, _)| known == name)?;
        Some(fields.remove(at).1)
    }

    fn read<T>(
        &mut self,
        name: &'static str,
        value: Json,
        read: impl FnOnce(Json) -> Result<T, Mistake>,
    ) -> Option<T> {
        read(value)
            .map_err(|mistake| self.problem(name, mistake))
            .ok()
    }

    fn problem(&mut self, name: &'static str, (kind, message): Mistake) {
        let place = self.place_of(Place::Name(name));
        self.problems.push(Problem::new(kind, place, message));
    }

    fn place_of(&self, field: Place) -> Vec<Place> {
        let mut place = self.place.clone();
        place.push(field);
        place
    }
}

fn missing() -> Mistake {
    ("missing", "Field required".to_owned())
}

fn within(items: Vec<Json>, least: usize, most: usize) -> Result<Vec<Json>, Mistake> {
    let not = format!("after validation, not {}", items.len());
    if items.len() < least {
        let plural = if least == 1 { "" } else { "s" };
        let message = format!("List should have at least {least} item{plural} {not}");
        return Err(("too_short", message));
    }
    if items.len() > most {
        let message = format!("List should have at most {most} items {not}");
        return Err(("too_long", message));
    }
    Ok(items)
}

// --- What a field may hold ---------------------------------------------------------------------

/// A text of this many characters.
pub fn text(least: usize, most: usize) -> impl FnOnce(Json) -> Result<String, Mistake> {
    move |value| sized(any_text(value)?, least, most)
}

/// The same, counted and kept without the spaces around it.
pub fn trimmed_text(least: usize, most: usize) -> impl FnOnce(Json) -> Result<String, Mistake> {
    move |value| sized(any_text(value)?.trim().to_owned(), least, most)
}

pub fn any_text(value: Json) -> Result<String, Mistake> {
    let valid = "Input should be a valid string";
    match value {
        Json::Text(text) => Ok(text),
        Json::BrokenText => {
            let message = format!("{valid}, unable to parse raw data as a unicode string");
            Err(("string_unicode", message))
        }
        _ => Err(("string_type", valid.to_owned())),
    }
}

fn sized(text: String, least: usize, most: usize) -> Result<String, Mistake> {
    let characters = |number: usize| {
        let plural = if number == 1 { "" } else { "s" };
        format!("{number} character{plural}")
    };
    let length = text.chars().count();
    if length < least {
        let message = format!("String should have at least {}", characters(least));
        return Err(("string_too_short", message));
    }
    if length > most {
        let message = format!("String should have at most {}", characters(most));
        return Err(("string_too_long", message));
    }
    Ok(text)
}

/// A value that is one of a few names, such as a role.
pub trait Choice: DeserializeOwned {
    /// The names as a mistake lists them: `'viewer', 'editor' or 'admin'`.
    const NAMES: &'static str;
}

pub fn choice<T: Choice>(value: Json) -> Result<T, Mistake> {
    let chosen = match value {
        Json::Text(name) => {
            let name = IntoDeserializer::<Error>::into_deserializer(name);
            T::deserialize(name).ok()
        }
        _ => None,
    };
    chosen.ok_or_else(|| ("enum", format!("Input should be {}", T::NAMES)))
}

/// Yes or no, in each of the ways Python's Pydantic reads one.
pub fn flag(value: Json) -> Result<bool, Mistake> {
    let valid = "Input should be a valid boolean";
    let read = match &value {
        Json::Flag(flag) => Some(*flag),
        Json::Text(text) => yes_or_no(text),
        Json::Number(number) => match number.parse::<f64>() {
            Ok(1.0) => Some(true),
            Ok(0.0) => Some(false),
            Ok(whole) if whole.fract() == 0.0 => None,
            _ => return Err(("bool_type", valid.to_owned())),
        },
        _ => return Err(("bool_type", valid.to_owned())),
    };
    read.ok_or_else(|| {
        let message = format!("{valid}, unable to interpret input");
        ("bool_parsing", message)
    })
}

/// Also how a setting is read.
pub fn yes_or_no(text: &str) -> Option<bool> {
    match text.to_lowercase().as_str() {
        "1" | "on" | "t" | "true" | "y" | "yes" => Some(true),
        "0" | "off" | "f" | "false" | "n" | "no" => Some(false),
        _ => None,
    }
}
