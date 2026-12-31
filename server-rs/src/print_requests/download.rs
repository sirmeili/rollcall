//! `GET /api/v1/requests/{id}/file`: the model file of a request. It is always a file to save, so
//! that a browser never shows what somebody uploaded as a page of this server.
//!
//! It is read from the disk piece by piece, as fast as the client takes it.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::time::UNIX_EPOCH;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{
    ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG,
    LAST_MODIFIED,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use http_body_util::channel::{Channel, Sender};
use openssl::hash::{MessageDigest, hash};
use tokio::task::spawn_blocking;

use super::files;
use super::gates::Opens;
use super::names::content_disposition;
use super::request::PrintRequest;
use crate::answers::Failure;
use crate::app::App;
use crate::decoder::to_hex;
use crate::query::{number_before_last, refused};
use crate::random;
use crate::ranges::{Ranges, asked_for};

/// How much is read at once.
const PIECE: usize = 256 * 1024;
const ANY_FILE: &str = "application/octet-stream";

pub async fn download(
    Opens(caller): Opens,
    State(app): State<App>,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let id = number_before_last("request_id", &uri).map_err(refused)?;
    let mut database = app.database.connections().begin().await?;
    let request = PrintRequest::find(&mut database, &caller, id).await?;
    database.commit().await?;

    let name = request.file_name.as_deref().filter(|name| !name.is_empty());
    let disposition = content_disposition(name.unwrap_or("model"), "attachment");
    let path = request
        .file_stored_name
        .map(|name| files::path(&app, &name));
    let open = move || path.map(Stored::open).transpose().map(Option::flatten);
    let stored = spawn_blocking(open).await.map_err(|error| failed(&error))?;
    let stored = stored.map_err(|error| failed(&error))?;
    stored
        .ok_or(Failure::NotFound("this request has no file"))?
        .answer(&headers, &disposition)
}

fn failed(error: &dyn std::fmt::Display) -> Failure {
    Failure::broken("a model file to download", error)
}

struct Stored {
    file: File,
    size: usize,
    /// The `ETag`: a client that has a part of the file finds out whether it is still the same.
    tag: String,
    last_modified: String,
}

/// One after the other, these are the body.
enum Part {
    Text(String),
    OfFile(Range<usize>),
}

impl Part {
    fn length(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::OfFile(range) => range.len(),
        }
    }
}

impl Stored {
    /// None: it isn't there, or no file.
    fn open(path: impl AsRef<std::path::Path>) -> io::Result<Option<Self>> {
        let path = path.as_ref();
        if !path.is_file() {
            return Ok(None);
        }
        let file = File::open(path)?;
        let about = file.metadata()?;
        let size = usize::try_from(about.len()).map_err(io::Error::other)?;
        let changed = about.modified()?;
        // The Python server made the tag of these two. The same one lets a download go on that was
        // started before an update.
        let seconds = changed.duration_since(UNIX_EPOCH).unwrap_or_default();
        let seconds = seconds.as_secs_f64();
        let tag = hash(
            MessageDigest::md5(),
            format!("{seconds:?}-{size}").as_bytes(),
        )?;
        Ok(Some(Self {
            file,
            size,
            tag: format!("\"{}\"", to_hex(&tag).to_lowercase()),
            last_modified: httpdate::fmt_http_date(changed),
        }))
    }

    fn answer(self, request: &HeaderMap, disposition: &str) -> Result<Response, Failure> {
        let size = self.size;
        let ranges = asked_for(request, size, &self.tag, &self.last_modified);
        let of_file = |(start, end): (usize, usize)| format!("bytes {start}-{}/{size}", end - 1);
        let mut content_type = ANY_FILE.to_owned();
        let mut content_range = None;
        let parts = match ranges {
            Ranges::All => vec![Part::OfFile(0..size)],
            Ranges::Parts(parts) if parts.len() == 1 => {
                content_range = Some(of_file(parts[0]));
                vec![Part::OfFile(parts[0].0..parts[0].1)]
            }
            Ranges::Parts(ranges) => {
                // It stands between the parts, so it must not be in the file. Nobody can know it
                // before.
                let boundary = to_hex(&random::bytes::<13>()?).to_lowercase();
                content_type = format!("multipart/byteranges; boundary={boundary}");
                let mut parts = Vec::new();
                for range in ranges {
                    parts.push(Part::Text(format!(
                        "--{boundary}\r\nContent-Type: {ANY_FILE}\r\nContent-Range: {}\r\n\r\n",
                        of_file(range)
                    )));
                    parts.push(Part::OfFile(range.0..range.1));
                    parts.push(Part::Text("\r\n".to_owned()));
                }
                parts.push(Part::Text(format!("--{boundary}--")));
                parts
            }
            Ranges::OutsideTheFile => {
                let size = [(CONTENT_RANGE, format!("bytes */{size}"))];
                return Ok((StatusCode::RANGE_NOT_SATISFIABLE, size, "").into_response());
            }
            Ranges::Mistake(mistake) => {
                return Ok((StatusCode::BAD_REQUEST, mistake).into_response());
            }
        };
        let is_part = content_range.is_some() || content_type != ANY_FILE;
        let length: usize = parts.iter().map(Part::length).sum();

        let mut headers = HeaderMap::new();
        for (name, value) in [
            (CONTENT_TYPE, Some(content_type)),
            (CONTENT_DISPOSITION, Some(disposition.to_owned())),
            (CONTENT_LENGTH, Some(length.to_string())),
            (CONTENT_RANGE, content_range),
            (ACCEPT_RANGES, Some("bytes".to_owned())),
            (LAST_MODIFIED, Some(self.last_modified)),
            (ETAG, Some(self.tag)),
        ] {
            if let Some(value) = value {
                let value = HeaderValue::try_from(value).map_err(|error| failed(&error))?;
                headers.insert(name, value);
            }
        }
        let status = if is_part {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        };
        // One piece waits while the client takes the one before.
        let (sender, body) = Channel::new(1);
        tokio::spawn(send(self.file, parts, sender));
        Ok((status, headers, Body::new(body)).into_response())
    }
}

async fn send(file: File, parts: Vec<Part>, mut to: Sender<Bytes, io::Error>) {
    if let Err(error) = send_all(file, parts, &mut to).await {
        // The headers are sent, so all that is left is to end the answer too early. The client
        // knows how long it should have been.
        eprintln!("rollcall: a model file couldn't be sent whole: {error}");
        to.abort(error);
    }
}

async fn send_all(
    mut file: File,
    parts: Vec<Part>,
    to: &mut Sender<Bytes, io::Error>,
) -> io::Result<()> {
    for part in parts {
        let range = match part {
            Part::Text(text) => {
                if to.send_data(text.into()).await.is_err() {
                    return Ok(());
                }
                continue;
            }
            Part::OfFile(range) => range,
        };
        let mut at = range.start;
        while at < range.end {
            let length = PIECE.min(range.end - at);
            let read = move || read_piece(&mut file, at, length).map(|piece| (file, piece));
            let (same, piece) = spawn_blocking(read).await.map_err(io::Error::other)??;
            file = same;
            at += length;
            if to.send_data(piece.into()).await.is_err() {
                // The client went away.
                return Ok(());
            }
        }
    }
    Ok(())
}

fn read_piece(file: &mut File, at: usize, length: usize) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at as u64))?;
    let mut piece = vec![0; length];
    file.read_exact(&mut piece)?;
    Ok(piece)
}
