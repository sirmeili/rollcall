//! `/mcp`: the tools for an agent such as Claude Code, which calls them with a machine token
//! (ADR-0027). Each does what one route of the API does, by calling the same code.
//!
//! - `tools.rs` lists the tools, with the role that each needs, and runs them.
//! - `descriptions.rs` is what an agent is told about them. The texts are in `tools.json`.
//! - `reads.rs` and `requests.rs` read a tool's arguments and do what it is for.
//!
//! `rmcp` knows the protocol: JSON-RPC over HTTP, with JSON as the answer. There are no sessions,
//! so each request stands alone.

mod descriptions;
mod reads;
mod requests;
mod tools;

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::ACCEPT;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, DiscoverResult,
    Implementation, ListToolsResult, MetaObject, PaginatedRequestParams, ProtocolVersion,
    ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, ServerHandler};
use serde_json::{Value, json};

use crate::answers::Failure;
use crate::app::App;
use crate::around::LARGEST_BODY;
use crate::callers::{Caller, MachineToken};
use crate::python;

pub async fn answer_agent(
    MachineToken(caller): MachineToken,
    State(app): State<App>,
    mut request: Request,
) -> Response {
    accept_events_too(request.headers_mut());
    let tools = Tools {
        app,
        caller: Arc::new(caller),
    };
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(LARGEST_BODY)
        // The server has whatever name its network gives it. A page on another site can't send
        // the token, which is what this check is for.
        .disable_allowed_hosts();
    let sessions = Arc::new(NeverSessionManager::default());
    let service = StreamableHttpService::new(move || Ok(tools.clone()), sessions, config);
    service.handle(request).await.map(Body::new)
}

/// The protocol says that a client accepts both JSON and a stream of events, and `rmcp` refuses
/// one that doesn't. All it gets here is JSON, so that is enough.
fn accept_events_too(headers: &mut HeaderMap) {
    let accepted = headers.get_all(ACCEPT).iter();
    let accepted: Vec<&str> = accepted.filter_map(|value| value.to_str().ok()).collect();
    let accepted = accepted.join(",");
    let takes_json = accepted.split(',').any(|kind| {
        let kind = kind.split(';').next().unwrap_or_default().trim();
        ["application/json", "application/*", "*/*"]
            .iter()
            .any(|json| kind.eq_ignore_ascii_case(json))
    });
    if takes_json || accepted.is_empty() {
        let both = HeaderValue::from_static("application/json, text/event-stream");
        headers.insert(ACCEPT, both);
    }
}

/// The tools for one request.
#[derive(Clone)]
struct Tools {
    app: App,
    caller: Arc<Caller>,
}

impl Tools {
    /// The server's name and version, for an answer to a client that had no handshake to learn
    /// them from. None for an older client, which had one.
    fn name_for(&self, context: &RequestContext<RoleServer>) -> Option<MetaObject> {
        if context.protocol_version()? != ProtocolVersion::V_2026_07_28 {
            return None;
        }
        let name = json!(self.get_info().server_info);
        let key = "io.modelcontextprotocol/serverInfo".to_owned();
        Some(MetaObject([(key, name)].into_iter().collect()))
    }
}

impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        let mut capabilities = ServerCapabilities::builder().enable_tools().build();
        if let Some(tools) = &mut capabilities.tools {
            tools.list_changed = Some(false);
        }
        let version = self.app.settings.version.as_str();
        ServerConfig::new(capabilities).with_server_info(Implementation::new("RollCall", version))
    }

    /// Only the version without a handshake: a client of an older one doesn't ask.
    async fn discover(&self, _: RequestContext<RoleServer>) -> Result<DiscoverResult, ErrorData> {
        let versions = vec![ProtocolVersion::V_2026_07_28];
        Ok(DiscoverResult::from_server_info(versions, self.get_info()))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let offered = tools::offered(&self.caller);
        let described = offered.map(|tool| descriptions::describe(tool.name));
        let mut listed = ListToolsResult::with_all_items(described.collect());
        listed.meta = self.name_for(&context);
        Ok(listed)
    }

    async fn call_tool(
        &self,
        call: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = call.arguments.unwrap_or_default();
        let mut result = match tools::run(&self.app, &self.caller, &call.name, arguments).await {
            Ok(result) => given(result),
            Err(failure) => refused(failure)?,
        };
        result.meta = self.name_for(&context);
        Ok(result.into())
    }
}

/// What a tool gives, twice: as it is, and as text for a client that reads only that. The first
/// must be an object, so the result has a name in it.
fn given(result: Value) -> CallToolResult {
    let text = python::json(&result);
    let mut given = CallToolResult::structured(json!({"result": result}));
    given.content = vec![ContentBlock::text(text)];
    given
}

/// A refusal says what the API would say, for the agent to read. It is an answer of the tool, not
/// an error of the protocol.
fn refused(failure: Failure) -> Result<CallToolResult, ErrorData> {
    let Some((_, why)) = failure.told() else {
        return Err(ErrorData::internal_error("Internal server error", None));
    };
    let text = match why {
        Value::String(text) => text,
        problems => python::json(&problems),
    };
    Ok(CallToolResult::error(vec![ContentBlock::text(text)]))
}
