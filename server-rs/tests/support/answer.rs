//! An answer from the server, read whole.

use reqwest::RequestBuilder;
use reqwest::header::HeaderMap;
use serde_json::Value;
use tokio::task::JoinSet;

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub text: String,
}

/// Send a request and read its answer.
pub async fn send(request: RequestBuilder) -> Answer {
    let response = request.send().await.unwrap();
    Answer {
        status: response.status().as_u16(),
        headers: response.headers().clone(),
        text: response.text().await.unwrap(),
    }
}

impl Answer {
    /// The body, with its fields in the order the server sent them.
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|error| panic!("{error}: {}", self.text))
    }

    /// The body, with the values that differ on every run replaced by their field's name, for a
    /// snapshot. A null stays.
    pub fn json_without(&self, fields: &[&str]) -> Value {
        let mut json = self.json();
        hide(&mut json, fields);
        json
    }

    /// The one value of a header, or None without it.
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut values = self.headers.get_all(name).iter();
        let value = values.next()?;
        assert!(values.next().is_none(), "{name} was sent more than once");
        Some(value.to_str().unwrap())
    }

    /// The status and body on one line, and every header a client may act on, for a snapshot.
    pub fn summary(&self) -> String {
        // These differ from one answer or one server program to the next.
        const LEFT_OUT: [&str; 2] = ["date", "server"];
        let mut lines = vec![format!("{} {}", self.status, self.text)];
        let mut headers: Vec<String> = self
            .headers
            .iter()
            .filter(|(name, _)| !LEFT_OUT.contains(&name.as_str()))
            .map(|(name, value)| format!("{name}: {}", value.to_str().unwrap()))
            .collect();
        headers.sort();
        lines.append(&mut headers);
        lines.join("\n")
    }
}

fn hide(value: &mut Value, fields: &[&str]) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| hide(item, fields)),
        Value::Object(object) => {
            for (name, value) in object.iter_mut() {
                if fields.contains(&name.as_str()) && !value.is_null() {
                    *value = Value::from(format!("<{name}>"));
                } else {
                    hide(value, fields);
                }
            }
        }
        _ => {}
    }
}

/// Send all of them at the same moment. The answers' statuses, the lowest first.
pub async fn send_together(requests: impl IntoIterator<Item = RequestBuilder>) -> Vec<u16> {
    let sent: JoinSet<Answer> = requests.into_iter().map(send).collect();
    let mut statuses: Vec<u16> = sent.join_all().await.iter().map(|it| it.status).collect();
    statuses.sort_unstable();
    statuses
}
