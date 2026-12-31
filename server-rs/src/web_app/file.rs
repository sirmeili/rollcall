//! One file of the web app, or a photo of a request, and the answers that hold all of it, a part of it, or only that it
//! hasn't changed.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::http::StatusCode;
use axum::http::header::{
    ACCEPT_RANGES, CONTENT_RANGE, CONTENT_TYPE, ETAG, HeaderMap, HeaderName, HeaderValue,
    IF_MODIFIED_SINCE, IF_NONE_MATCH, IF_RANGE, LAST_MODIFIED, RANGE,
};
use axum::response::{IntoResponse, Response};

use super::ranges::{self, Ranges};
use crate::hash::hash_bytes;

pub struct File {
    pub content: Bytes,
    content_type: &'static str,
    /// Half the content's hash, in hexadecimal.
    tag: String,
    changed: SystemTime,
}

impl File {
    pub fn read(path: &Path) -> io::Result<Self> {
        let content = fs::read(path)?;
        let mut tag = hash_bytes(&content);
        tag.truncate(32);
        // HTTP's dates have whole seconds.
        let changed = fs::metadata(path)?.modified()?;
        let seconds = changed.duration_since(UNIX_EPOCH).unwrap_or_default();
        Ok(Self {
            content: content.into(),
            content_type: content_type(path),
            tag,
            changed: UNIX_EPOCH + Duration::from_secs(seconds.as_secs()),
        })
    }

    /// Whether the client already has the file as it is.
    pub fn is_unchanged(&self, request: &HeaderMap) -> bool {
        let tags = text(request, &IF_NONE_MATCH);
        if !tags.is_empty() {
            let own = self.quoted_tag();
            return tags.trim() == "*"
                || tags
                    .split(',')
                    .map(str::trim)
                    .any(|tag| tag.strip_prefix("W/").unwrap_or(tag) == own);
        }
        let since = httpdate::parse_http_date(text(request, &IF_MODIFIED_SINCE));
        since.is_ok_and(|since| since >= self.changed)
    }

    pub fn not_modified(&self) -> Response {
        let tag = [(ETAG, self.quoted_tag())];
        (StatusCode::NOT_MODIFIED, tag).into_response()
    }

    /// The file, or the parts of it that the request asks for.
    pub fn answer(&self, request: &HeaderMap) -> Response {
        if !request.contains_key(RANGE) || !self.is_same(request) {
            return self.whole();
        }
        let size = self.content.len();
        match ranges::read(text(request, &RANGE), size) {
            Ranges::All => self.whole(),
            Ranges::Parts(parts) => match parts[..] {
                [(start, end)] => {
                    let range = format!("bytes {start}-{}/{size}", end - 1);
                    let mut answer = self.with_headers(self.content.slice(start..end));
                    *answer.status_mut() = StatusCode::PARTIAL_CONTENT;
                    answer.headers_mut().insert(CONTENT_RANGE, ascii(&range));
                    answer
                }
                _ => self.several(&parts),
            },
            Ranges::OutsideTheFile => {
                let size = [(CONTENT_RANGE, format!("bytes */{size}"))];
                (StatusCode::RANGE_NOT_SATISFIABLE, size, "").into_response()
            }
            Ranges::Mistake(mistake) => (StatusCode::BAD_REQUEST, mistake).into_response(),
        }
    }

    /// Whether the file is still the one that the client has a part of, if it says which.
    fn is_same(&self, request: &HeaderMap) -> bool {
        !request.contains_key(IF_RANGE)
            || text(request, &IF_RANGE) == self.quoted_tag()
            || text(request, &IF_RANGE) == self.last_modified()
    }

    fn whole(&self) -> Response {
        self.with_headers(self.content.clone())
    }

    /// Several parts in one answer, each with its own headers (RFC 9110, section 14.6).
    fn several(&self, parts: &[(usize, usize)]) -> Response {
        // What stands between the parts must not be in the file. A file can't hold its own hash.
        let boundary = &self.tag;
        let mut body = Vec::new();
        for &(start, end) in parts {
            let head = format!(
                "--{boundary}\r\nContent-Type: {}\r\nContent-Range: bytes {start}-{}/{}\r\n\r\n",
                self.content_type,
                end - 1,
                self.content.len()
            );
            body.extend_from_slice(head.as_bytes());
            body.extend_from_slice(&self.content[start..end]);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}--").as_bytes());

        let mut answer = self.with_headers(body.into());
        *answer.status_mut() = StatusCode::PARTIAL_CONTENT;
        let content_type = ascii(&format!("multipart/byteranges; boundary={boundary}"));
        answer.headers_mut().insert(CONTENT_TYPE, content_type);
        answer
    }

    fn with_headers(&self, body: Bytes) -> Response {
        let headers = [
            (CONTENT_TYPE, HeaderValue::from_static(self.content_type)),
            (ACCEPT_RANGES, HeaderValue::from_static("bytes")),
            (LAST_MODIFIED, ascii(&self.last_modified())),
            (ETAG, ascii(&self.quoted_tag())),
        ];
        (headers, body).into_response()
    }

    fn quoted_tag(&self) -> String {
        format!("\"{}\"", self.tag)
    }

    fn last_modified(&self) -> String {
        httpdate::fmt_http_date(self.changed)
    }
}

/// A request header's value, or an empty text without one that can be read.
fn text<'a>(request: &'a HeaderMap, name: &HeaderName) -> &'a str {
    let value = request.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default()
}

fn ascii(text: &str) -> HeaderValue {
    HeaderValue::from_str(text).expect("it is made here, of plain ASCII")
}

/// By the end of the file's name, as Python knows them. It has none for fonts and WebP images.
fn content_type(path: &Path) -> &'static str {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    match ending.to_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "xml" => "text/xml; charset=utf-8",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "ico" => "image/vnd.microsoft.icon",
        _ => "application/octet-stream",
    }
}
