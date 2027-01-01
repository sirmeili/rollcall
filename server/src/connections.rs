//! The clients' connections: accepting them, and letting them finish when the server stops.

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{sleep, timeout};
use tower::ServiceExt;

use crate::paths::tidy;

/// How long a connection may stay open with no request on it. Without a limit, a phone that
/// left the Wi-Fi would hold its connection for good.
pub const IDLE: Duration = Duration::from_secs(30);
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

/// The client's address, or its proxy's, which is put on every request.
#[derive(Clone, Copy)]
pub struct Peer(pub SocketAddr);

pub struct Connections {
    open: GracefulShutdown,
    idle: Duration,
}

impl Connections {
    /// `idle` is `IDLE`, but shorter in tests.
    pub fn new(idle: Duration) -> Self {
        Self {
            open: GracefulShutdown::new(),
            idle,
        }
    }

    /// Accept clients and answer them with `app`, for as long as this is awaited.
    pub async fn accept(&self, listener: &TcpListener, app: Router) {
        loop {
            match listener.accept().await {
                Ok((stream, peer)) => self.serve(stream, peer, app.clone()),
                Err(error) => {
                    // Such as too many open files, which passes once some connections close.
                    eprintln!("rollcall: could not accept a connection: {error}");
                    sleep(ACCEPT_AGAIN).await;
                }
            }
        }
    }

    fn serve(&self, stream: TcpStream, peer: SocketAddr, app: Router) {
        // Send small answers at once. A failure only makes them slower.
        let _ = stream.set_nodelay(true);
        let service = service_fn(move |mut request: hyper::Request<hyper::body::Incoming>| {
            request.extensions_mut().insert(Peer(peer));
            app.clone().oneshot(tidy(request))
        });
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(self.idle)
            .serve_connection(TokioIo::new(stream), service);
        let connection = self.open.watch(connection);
        tokio::spawn(async move {
            // An error means the client went away or sent something that isn't HTTP.
            let _ = connection.await;
        });
    }

    /// Close the idle connections, and wait for the others to get their answers, up to `limit`.
    pub async fn finish(self, limit: Duration) {
        if timeout(limit, self.open.shutdown()).await.is_err() {
            eprintln!("rollcall: closing connections that did not finish in time");
        }
    }
}
