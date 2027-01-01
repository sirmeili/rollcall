//! Asking the Python server what only it knows, over its Unix socket. No client's request goes
//! there.

use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::header::HOST;
use axum::response::Response;
use http_body_util::BodyExt;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;

use crate::app::PythonSocket;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// What the Python server answers at one of `front_door.py`'s paths.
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
    // This task moves the bytes. It ends, closing the connection, once the answer has been read.
    tokio::spawn(async move {
        // An error here also reaches whoever waits for the answer or reads its body.
        let _ = connection.await;
    });
    let answer = sender.send_request(request).await?;
    Ok(answer.map(Body::new))
}
