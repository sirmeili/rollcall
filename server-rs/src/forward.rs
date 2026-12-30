//! Forwarding a request to the Python server, and its answer back.
//!
//! Bodies are passed on piece by piece as they arrive, never held whole: model files are large.

use std::net::SocketAddr;

use axum::Extension;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::HOST;
use axum::response::{IntoResponse, Response};
use http_body_util::BodyExt;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;

use crate::answers::Failure;
use crate::app::{App, PythonSocket};
use crate::body::UploadBody;
use crate::headers::{remove_connection_headers, set_peer};
use crate::paths::untidy;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// The client's address, which `connections.rs` puts on every request.
#[derive(Clone, Copy)]
pub struct Peer(pub SocketAddr);

/// Answer a request with the Python server's answer, or a 502 if it can't give one.
pub async fn forward(
    State(app): State<App>,
    Extension(Peer(peer)): Extension<Peer>,
    mut request: Request,
) -> Response {
    untidy(&mut request);
    let summary = format!("{} {}", request.method(), request.uri().path());
    match pass_on(&app.python, peer, request).await {
        Ok(answer) => answer,
        Err(error) => {
            eprintln!("rollcall: no answer from the Python server to {summary}: {error}");
            Failure::Starting.into_response()
        }
    }
}

async fn pass_on(
    python: &PythonSocket,
    peer: SocketAddr,
    mut request: Request,
) -> Result<Response, Error> {
    remove_connection_headers(request.headers_mut());
    set_peer(request.headers_mut(), peer);
    let mut answer = ask(python, request).await?;
    remove_connection_headers(answer.headers_mut());
    Ok(answer)
}

/// Ask the Python server something of the front door's own. Without the header that names a
/// client, it knows that no client is asking (`front_door.py`).
pub async fn get_from_python(python: &PythonSocket, path: &str) -> Result<Bytes, Error> {
    let request = Request::get(path).header(HOST, "front-door");
    let answer = ask(python, request.body(Body::empty())?).await?;
    if answer.status() != StatusCode::OK {
        return Err(format!("it answered {}", answer.status()).into());
    }
    Ok(answer.into_body().collect().await?.to_bytes())
}

async fn ask(python: &PythonSocket, request: Request) -> Result<Response, Error> {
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
    Ok(answer.map(Body::new))
}
