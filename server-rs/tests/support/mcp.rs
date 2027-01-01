//! A client of the MCP endpoint, as Claude Code is one: it sends JSON-RPC to `/mcp` with a
//! machine token.
//!
//! ```ignore
//! let agent = Agent::new(&server, "editor").await;
//! let found = agent.call("stock_lookup", json!({"query": "black pla"})).await;
//! assert_eq!(agent.refused("request_get", json!({"request_id": 9})).await, "...");
//! ```

use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};

use super::answer::{Answer, send};
use super::server::Server;

pub const MCP: &str = "/mcp";

pub struct Agent<'a> {
    server: &'a Server,
    pub token: String,
}

/// A JSON-RPC request.
pub fn message(method: &str, params: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}

/// A POST to `/mcp` with the headers that every MCP client sends, but without a token.
pub fn post(server: &Server, message: &Value) -> RequestBuilder {
    let request = server.request(Method::POST, MCP);
    let request = request.header("Accept", "application/json, text/event-stream");
    request.json(message)
}

/// JSON with the names of each object in order, except a schema's properties: a reader sees theirs.
pub fn in_order(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(in_order).collect(),
        Value::Object(fields) => {
            let mut fields: Vec<(String, Value)> = fields
                .into_iter()
                .map(|(name, value)| match value {
                    Value::Object(properties) if name == "properties" => {
                        let properties = properties.into_iter();
                        let properties = properties.map(|(name, it)| (name, in_order(it)));
                        (name, Value::Object(properties.collect()))
                    }
                    value => (name, in_order(value)),
                })
                .collect();
            fields.sort_by(|(one, _), (other, _)| one.cmp(other));
            Value::Object(fields.into_iter().collect())
        }
        other => other,
    }
}

impl<'a> Agent<'a> {
    /// With a new machine token of this role.
    pub async fn new(server: &'a Server, role: &str) -> Self {
        let token = server.machine_token(role).await;
        Self { server, token }
    }

    /// The whole answer to a request.
    pub async fn ask(&self, method: &str, params: &Value) -> Answer {
        let request = post(self.server, &message(method, params));
        send(request.bearer_auth(&self.token)).await
    }

    /// The result of a request that isn't refused.
    pub async fn result(&self, method: &str, params: &Value) -> Value {
        let answer = self.ask(method, params).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        let mut body = answer.json();
        assert_eq!(body["error"], Value::Null, "{body}");
        body["result"].take()
    }

    /// The tools that the token is offered.
    pub async fn offered(&self) -> Vec<Value> {
        let mut result = self.result("tools/list", &json!({})).await;
        serde_json::from_value(result["tools"].take()).unwrap()
    }

    /// What a tool gives.
    pub async fn call(&self, tool: &str, arguments: Value) -> Value {
        let mut result = self.called(tool, &arguments).await;
        assert_eq!(result["isError"], false, "{tool}: {result}");
        let found = result["structuredContent"]["result"].take();
        // The same again as text, for a client that reads no structured content.
        let text: Value = serde_json::from_str(&text_of(&result)).unwrap();
        assert_eq!(text, found);
        found
    }

    /// The message of a tool that refuses. It is an answer of the tool, not a JSON-RPC error.
    pub async fn refused(&self, tool: &str, arguments: Value) -> String {
        let result = self.called(tool, &arguments).await;
        assert_eq!(result["isError"], true, "{tool}: {result}");
        assert_eq!(result.get("structuredContent"), None);
        text_of(&result)
    }

    async fn called(&self, tool: &str, arguments: &Value) -> Value {
        let call = json!({"name": tool, "arguments": arguments});
        self.result("tools/call", &call).await
    }
}

/// The one text in a tool's answer.
fn text_of(result: &Value) -> String {
    let content = result["content"].as_array().unwrap();
    assert_eq!(content.len(), 1, "{result}");
    assert_eq!(content[0]["type"], "text");
    content[0]["text"].as_str().unwrap().to_owned()
}
