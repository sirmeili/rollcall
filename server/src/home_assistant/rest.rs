//! Home Assistant's REST API: fire events, and check the address and token.
//!
//! Requests use a long-lived access token. It goes only in the Authorization header of requests to
//! HA_URL. It is never logged, and no error has it.

use std::fmt::{self, Display};
use std::time::Duration;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, Method, Response, redirect};
use serde_json::Value;

use crate::python;

const PATIENCE: Duration = Duration::from_secs(10);
const LONGEST_ANSWER: usize = 2000;
/// Every entity's state. A large install's are a few MB.
const LONGEST_STATES: usize = 16 * 1024 * 1024;
/// What Python's `quote(text, safe='')` leaves as it is.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~');

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// No answer: a wrong address, Home Assistant is down, the network.
    Unreachable,
    /// 401 or 403: the token wasn't accepted.
    Refused,
    /// Any other answer that isn't a success.
    Error,
}

#[derive(Debug)]
pub struct RestError {
    pub problem: Problem,
    status: Option<u16>,
}

impl Display for RestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let problem = match self.problem {
            Problem::Unreachable => "unreachable",
            Problem::Refused => "refused",
            Problem::Error => "error",
        };
        match self.status {
            Some(status) => write!(formatter, "{problem} ({status})"),
            None => formatter.write_str(problem),
        }
    }
}

const fn failed(problem: Problem) -> RestError {
    RestError {
        problem,
        status: None,
    }
}

/// Where Home Assistant is, and its token. It has no `Debug`, so the token can't be logged.
#[derive(Clone)]
pub struct Rest {
    pub url: String,
    token: String,
    client: Client,
}

impl Rest {
    /// `url` must be one that the setting takes.
    pub fn new(url: String, token: String) -> Self {
        // A redirect could send the token to another host, so none is followed: it is an error.
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            // As Python's `urlopen(timeout=10)`: for each wait, not for the whole request.
            .connect_timeout(PATIENCE)
            .read_timeout(PATIENCE)
            .build()
            .expect("the TLS library can be used");
        Self { url, token, client }
    }

    /// Fire an event on Home Assistant's event bus.
    pub async fn fire(&self, event_type: &str, data: &Value) -> Result<(), RestError> {
        let path = format!(
            "/api/events/{}",
            utf8_percent_encode(event_type, UNRESERVED)
        );
        let body = python::json(data);
        let read = self.request(Method::POST, &path, Some(body), LONGEST_ANSWER);
        read.await.map(|_| ())
    }

    /// Whether the address answers and takes the token.
    pub async fn check(&self) -> Result<(), RestError> {
        let read = self.request(Method::GET, "/api/", None, LONGEST_ANSWER);
        read.await.map(|_| ())
    }

    /// Every entity's state, for `rc-ha check`.
    pub async fn states(&self) -> Result<Vec<Value>, RestError> {
        let read = self.request(Method::GET, "/api/states", None, LONGEST_STATES);
        match read.await? {
            Some(Value::Array(states)) => Ok(states.into_iter().filter(Value::is_object).collect()),
            _ => Err(failed(Problem::Error)),
        }
    }

    /// What a success answered, as JSON. None if it isn't, which is still a success for firing an
    /// event.
    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<String>,
        longest: usize,
    ) -> Result<Option<Value>, RestError> {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.url))
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .header(CONTENT_TYPE, "application/json");
        if let Some(body) = body {
            request = request.body(body);
        }
        let answer = request
            .send()
            .await
            .map_err(|_| failed(Problem::Unreachable))?;
        let status = answer.status().as_u16();
        if !answer.status().is_success() {
            let problem = if matches!(status, 401 | 403) {
                Problem::Refused
            } else {
                Problem::Error
            };
            let status = Some(status);
            return Err(RestError { problem, status });
        }
        let text = read_at_most(answer, longest).await?;
        if text.is_empty() {
            return Ok(Some(Value::Null));
        }
        Ok(serde_json::from_slice(&text).ok())
    }
}

async fn read_at_most(mut answer: Response, longest: usize) -> Result<Vec<u8>, RestError> {
    let mut text = Vec::new();
    while text.len() < longest {
        let chunk = answer.chunk().await;
        match chunk.map_err(|_| failed(Problem::Unreachable))? {
            Some(chunk) => text.extend_from_slice(&chunk),
            None => break,
        }
    }
    text.truncate(longest);
    Ok(text)
}
