//! The built web app (`web/build`), served at `/` (ADR-0005).
//!
//! It is a single-page app: a path that isn't a file in the build is answered with `index.html`,
//! and the app shows the right page in the browser.
//!
//! The whole build, about a megabyte, is read when the server starts. So a request only finds
//! what was in that folder, whatever its path looks like.

mod file;
mod policy;
mod ranges;

use std::collections::HashMap;
use std::io;
use std::path::Path;

use axum::body::Bytes;
use axum::http::Method;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderMap, HeaderValue,
};
use axum::response::{IntoResponse, Response};

use crate::answers::{Failure, wrong_method};
pub use file::File;

/// The folder with the built scripts, styles and fonts.
const ASSETS: &str = "/_app/";
/// Files in this folder of it have a hash in their names, so they never change.
const IMMUTABLE: &str = "immutable/";
const FOREVER: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");

#[derive(Default)]
pub struct WebApp {
    /// By their paths from the build's folder, such as `_app/version.json`. Empty if there is no
    /// `index.html`.
    files: HashMap<String, File>,
    index: Option<Index>,
    has_assets: bool,
}

/// `index.html` as it is sent for a page.
struct Index {
    html: Bytes,
    policy: HeaderValue,
}

impl WebApp {
    /// Read the build in `folder`. If it has no `index.html`, there is no web app.
    pub fn read(folder: &Path) -> io::Result<Self> {
        if !folder.join("index.html").is_file() {
            eprintln!(
                "rollcall: web app not found at {}; serving the API only",
                folder.display()
            );
            return Ok(Self::default());
        }
        let mut files = HashMap::new();
        read_folder(folder, "", &mut files)?;
        let index = files.get("index.html").map(|file| Index {
            html: file.content.clone(),
            policy: policy::for_page(&String::from_utf8_lossy(&file.content)),
        });
        Ok(Self {
            files,
            index,
            has_assets: folder.join("_app").is_dir(),
        })
    }

    pub fn is_there(&self) -> bool {
        self.index.is_some()
    }

    /// What is at a path under `/_app/`. None: the path is another, or there is no such folder.
    pub fn asset(&self, path: &str) -> Option<Asset<'_>> {
        let path = path.strip_prefix(ASSETS).filter(|_| self.has_assets)?;
        let path = inside(path).unwrap_or_default();
        Some(Asset {
            file: self.files.get(&format!("_app/{path}")),
            is_immutable: path.starts_with(IMMUTABLE),
        })
    }

    /// The answer to a GET of any other path that isn't the API's.
    pub fn page(&self, path: &str, request: &HeaderMap) -> Response {
        let Some(index) = &self.index else {
            return Failure::NotFound("Not Found").into_response();
        };
        let path = path.strip_prefix('/').unwrap_or(path);
        // With a second slash it isn't a path in the build.
        let file = (!path.starts_with('/'))
            .then(|| inside(path))
            .flatten()
            .and_then(|path| self.files.get(&path));
        match file {
            Some(file) => file.answer(request),
            None => index.answer(),
        }
    }
}

impl Index {
    fn answer(&self) -> Response {
        let headers = [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (CONTENT_SECURITY_POLICY, self.policy.clone()),
            (CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ];
        (headers, self.html.clone()).into_response()
    }
}

/// What a path under `/_app/` leads to: a file, or nothing.
pub struct Asset<'a> {
    file: Option<&'a File>,
    is_immutable: bool,
}

impl Asset<'_> {
    pub fn answer(&self, method: &Method, request: &HeaderMap) -> Response {
        if method != Method::GET && method != Method::HEAD {
            return wrong_method("GET, HEAD");
        }
        let Some(file) = self.file else {
            return Failure::NotFound("Not Found").into_response();
        };
        if file.is_unchanged(request) {
            return file.not_modified();
        }
        let mut answer = file.answer(request);
        if self.is_immutable && answer.status().is_success() {
            answer.headers_mut().insert(CACHE_CONTROL, FOREVER);
        }
        answer
    }
}

/// Read every file in `folder`. `path` is where the folder is in the build, ending in a slash.
fn read_folder(folder: &Path, path: &str, files: &mut HashMap<String, File>) -> io::Result<()> {
    for entry in folder.read_dir()? {
        let entry = entry?;
        // A name that isn't text is one that no request can ask for.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // A link is neither, so none leads out of the build.
        let kind = entry.file_type()?;
        if kind.is_dir() {
            read_folder(&entry.path(), &format!("{path}{name}/"), files)?;
        } else if kind.is_file() {
            files.insert(format!("{path}{name}"), File::read(&entry.path())?);
        }
    }
    Ok(())
}

/// A path without its `.`, `..` and empty parts. None if it leads out of the folder it starts in.
fn inside(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}
