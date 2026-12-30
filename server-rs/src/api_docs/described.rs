//! Which routes the API has, in either process: those that the OpenAPI document describes.
//!
//! A path is compared as the Python server does: `{name}` stands for anything but a slash, and
//! where several routes match a path, the first with the right method counts.

use std::fmt;
use std::marker::PhantomData;
use std::sync::LazyLock;

use axum::http::Method;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, de::DeserializeOwned};

struct Route {
    path: String,
    /// In capitals.
    methods: Vec<String>,
}

static ROUTES: LazyLock<Vec<Route>> = LazyLock::new(|| {
    read(super::DOCUMENT).expect("openapi.json is part of the program, and the tests read it")
});

/// Whether the API has a route for this.
pub fn is_described(method: &Method, path: &str) -> bool {
    at(path).any(|route| route.methods.iter().any(|one| one == method.as_str()))
}

/// The first method that a path has, if it has any.
pub fn first_method(path: &str) -> Option<&'static str> {
    at(path)
        .flat_map(|route| &route.methods)
        .next()
        .map(String::as_str)
}

fn at(path: &str) -> impl Iterator<Item = &'static Route> {
    ROUTES
        .iter()
        .filter(move |route| matches(&route.path, path))
}

fn matches(template: &str, path: &str) -> bool {
    let mut parts = path.split('/');
    let same = template.split('/').all(|expected| {
        parts.next().is_some_and(|part| {
            if expected.starts_with('{') {
                !part.is_empty()
            } else {
                part == expected
            }
        })
    });
    same && parts.next().is_none()
}

fn read(document: &str) -> Result<Vec<Route>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Document {
        paths: InOrder<InOrder<IgnoredAny>>,
    }
    let document: Document = serde_json::from_str(document)?;
    let route = |(path, methods): (String, InOrder<IgnoredAny>)| Route {
        path,
        methods: methods
            .0
            .iter()
            .map(|(name, _)| name.to_uppercase())
            .collect(),
    };
    Ok(document.paths.0.into_iter().map(route).collect())
}

/// A JSON object's names and values in the order they are written, which serde_json's own type
/// for an object doesn't keep.
struct InOrder<T>(Vec<(String, T)>);

impl<'de, T: DeserializeOwned> Deserialize<'de> for InOrder<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object<T>(PhantomData<T>);

        impl<'de, T: DeserializeOwned> Visitor<'de> for Object<T> {
            type Value = InOrder<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(InOrder(entries))
            }
        }

        deserializer.deserialize_map(Object(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_in_a_path_stands_for_one_part() {
        for (template, path, same) in [
            ("/a", "/a", true),
            ("/a", "/a/", false),
            ("/a", "/A", false),
            ("/a/{id}", "/a/b", true),
            ("/a/{id}", "/a/", false),
            ("/a/{id}", "/a", false),
            ("/a/{id}", "/a/b/c", false),
            ("/a/{id}/c", "/a/b/c", true),
            ("/a/{id}/c", "/a/b/d", false),
        ] {
            assert_eq!(matches(template, path), same, "{template} {path}");
        }
    }

    #[test]
    fn methods_stay_in_the_document_s_order() {
        let document = r#"{"paths": {"/b": {"post": {}, "get": {"x": [1]}}, "/a": {}}, "z": 1}"#;

        let routes = read(document).unwrap();

        assert_eq!(routes[0].path, "/b");
        assert_eq!(routes[0].methods, ["POST", "GET"]);
        assert_eq!(routes[1].path, "/a");
        assert!(read(r#"{"paths": []}"#).is_err());
    }
}
