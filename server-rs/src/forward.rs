//! Forwarding a request to the Python server, and its answer back.
//!
//! Bodies are passed on piece by piece as they arrive, never held whole: model files are large.

use std::error::Error;
use std::net::SocketAddr;

use axum::Extension;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;

use crate::app::PythonSocket;
use crate::body::UploadBody;
use crate::headers::{remove_connection_headers, set_peer};

/// The client's address, which `connections.rs` puts on every request.
#[derive(Clone, Copy)]
pub struct Peer(pub SocketAddr);

/// Answer a request with the Python server's answer, or a 502 if it can't give one.
pub async fn forward(
    State(python): State<PythonSocket>,
    Extension(Peer(peer)): Extension<Peer>,
    request: Request,
) -> Response {
    let summary = format!("{} {}", request.method(), request.uri().path());
    match ask_python(&python, peer, request).await {
        Ok(answer) => answer,
        Err(error) => {
            eprintln!("rollcall: no answer from the Python server to {summary}: {error}");
            unavailable()
        }
    }
}

async fn ask_python(
    python: &PythonSocket,
    peer: SocketAddr,
    mut request: Request,
) -> Result<Response, Box<dyn Error + Send + Sync>> {
    remove_connection_headers(request.headers_mut());
    set_peer(request.headers_mut(), peer);

    // A new connection for each request: over a Unix socket it costs next to nothing, and a
    // request can't fail because the Python server was just closing an idle one.
    let stream = UnixStream::connect(python).await?;
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
    // This task moves the bytes. It ends, closing the connection, once the answer has been read
    // or the client has gone away, so the Python server sees a client leave.
    tokio::spawn(async move {
        // An error here also reaches whoever waits for the answer or reads its body.
        let _ = connection.await;
    });

    let answer = sender.send_request(request.map(UploadBody::new)).await?;
    let mut answer = answer.map(Body::new);
    remove_connection_headers(answer.headers_mut());
    Ok(answer)
}

/// The answer while the Python server is starting, restarting or stopped. It is a 502, as from
/// any proxy: the app reads a 503 as "no tag key constant". And it has no `X-RollCall` header,
/// which tells a paired phone that the server itself answered.
fn unavailable() -> Response {
    let detail = r#"{"detail":"RollCall is starting or restarting. Try again in a moment."}"#;
    let mut answer = Response::new(Body::from(detail));
    *answer.status_mut() = StatusCode::BAD_GATEWAY;
    let headers = answer.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}
