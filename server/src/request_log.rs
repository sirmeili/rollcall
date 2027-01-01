//! A line in the log for each request, as release 1.4.0 wrote it. The address it starts with shows
//! whether the proxies are set up right (docs/deploy.md).

use std::net::SocketAddr;

use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::Response;

use crate::app::App;
use crate::client::sent_from;
use crate::connections::Peer;
use crate::settings::Settings;

pub async fn log_request(State(app): State<App>, request: Request, next: Next) -> Response {
    let peer = request.extensions().get::<Peer>().copied();
    let client = peer.map(|Peer(peer)| client(peer, request.headers(), &app.settings));
    let client = client.unwrap_or_default();
    // Neither the method nor the address can hold a line break: hyper refuses such a request.
    let method = request.method().clone();
    let path = request.uri().path_and_query().cloned();
    let path = path.map_or("/".to_owned(), |path| path.to_string());
    let version = request.version();

    let answer = next.run(request).await;
    eprintln!(
        "INFO:     {client} - \"{method} {path} {version:?}\" {}",
        answer.status()
    );
    answer
}

/// The client's address. One that a trusted proxy gave has no port, so that is 0.
fn client(peer: SocketAddr, headers: &HeaderMap, settings: &Settings) -> String {
    match sent_from(peer.ip(), headers, settings) {
        Some(address) if address == peer.ip() => peer.to_string(),
        Some(address) => SocketAddr::new(address, 0).to_string(),
        None => "unknown:0".to_owned(),
    }
}
