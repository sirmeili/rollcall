//! Downloading one of the catalog's files, unless it is still the one that was stored last.

use std::time::Duration;

use reqwest::header::{ETAG, HeaderName, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use reqwest::redirect::Policy;
use reqwest::{Client, Error, Response, StatusCode};

const USER_AGENT: &str = "RollCall catalog sync";
const CONNECT: Duration = Duration::from_secs(30);
/// How long the server may send nothing.
const SILENCE: Duration = Duration::from_secs(60);
const MOST_REDIRECTS: usize = 20;

/// Where a file is.
pub struct Place<'a> {
    pub url: &'a str,
    /// What the server is called when something goes wrong.
    pub server: &'static str,
    pub most_bytes: usize,
}

/// What the server said about which version of the file it sent, as it said it. Asked with this,
/// it says whether the file has changed.
#[derive(Clone, Default)]
pub struct Version {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

pub enum Answer {
    File(Vec<u8>, Version),
    NotModified(Version),
}

pub fn client() -> Result<Client, String> {
    Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT)
        .read_timeout(SILENCE)
        .redirect(Policy::limited(MOST_REDIRECTS))
        .referer(false)
        // The next sync is hours away.
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|error| format!("downloading the catalog: {error}"))
}

/// The file, unless it is still the version in `stored`. What went wrong is a short sentence that
/// an Admin sees. It never has the server's own words.
pub async fn download(
    client: &Client,
    place: &Place<'_>,
    stored: Option<&Version>,
) -> Result<Answer, String> {
    let went_wrong = |error: Error| reason(&error, place.server);
    let mut request = client.get(place.url);
    if let Some(stored) = stored {
        for (name, value) in [
            (IF_NONE_MATCH, &stored.etag),
            (IF_MODIFIED_SINCE, &stored.last_modified),
        ] {
            if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
                request = request.header(name, value);
            }
        }
    }
    let mut answer = request.send().await.map_err(went_wrong)?;
    let version = Version {
        etag: header(&answer, &ETAG),
        last_modified: header(&answer, &LAST_MODIFIED),
    };
    match answer.status() {
        StatusCode::OK => {}
        StatusCode::NOT_MODIFIED if stored.is_some() => return Ok(Answer::NotModified(version)),
        other => return Err(format!("{} answered {}", place.server, other.as_u16())),
    }
    let mut body = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(went_wrong)? {
        body.extend_from_slice(&part);
        if body.len() > place.most_bytes {
            return Err("download too large".to_owned());
        }
    }
    Ok(Answer::File(body, version))
}

fn header(answer: &Response, name: &HeaderName) -> Option<String> {
    let value = answer.headers().get(name)?.to_str().ok()?;
    Some(value.to_owned())
}

fn reason(error: &Error, server: &str) -> String {
    if error.is_timeout() {
        format!("{server} did not answer in time")
    } else if error.is_connect() || error.is_redirect() || error.is_builder() {
        format!("could not reach {server}")
    } else {
        "download incomplete".to_owned()
    }
}
