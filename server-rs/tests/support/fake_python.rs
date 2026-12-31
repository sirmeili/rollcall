//! The front door in this process, with a stand-in for the Python server that shows the exact
//! bytes it is sent and answers with the exact bytes a test gives it.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rollcall::app::{App, routes};
use rollcall::clock::SystemClock;
use rollcall::connections::Connections;
use rollcall::database::Database;
use rollcall::schema::migrate;
use rollcall::settings::Settings;
use rollcall::variables::Variables;
use rollcall::web_app::WebApp;
use tempfile::TempDir;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixListener, UnixStream};
use tokio::time::timeout;

const TOO_LONG: Duration = Duration::from_secs(10);

pub struct FrontDoor {
    pub address: SocketAddr,
    python: UnixListener,
    _folder: TempDir,
}

impl FrontDoor {
    pub async fn open() -> Self {
        Self::open_with_idle(Duration::from_secs(30)).await
    }

    pub async fn open_with_idle(idle: Duration) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("server.sock");
        let python = UnixListener::bind(&socket).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let database = folder.path().join("rollcall.db");
        migrate(&database).await.unwrap();
        let url = format!("sqlite:///{}", database.display());
        let database = Database::new(&database);
        let variables = Variables::new(&[("DATABASE_URL", &url)], "");
        let settings = Settings::read(&variables).unwrap();
        let clock = Arc::new(SystemClock::start());
        let app = App::new(
            Arc::from(socket),
            settings,
            database,
            WebApp::default(),
            clock,
        );
        let app = app.await.unwrap();
        tokio::spawn(async move {
            Connections::new(idle).accept(&listener, routes(app)).await;
        });
        Self {
            address,
            python,
            _folder: folder,
        }
    }

    /// A client's connection, with `request` already sent on it.
    pub async fn client(&self, request: &str) -> TcpStream {
        let mut client = TcpStream::connect(self.address).await.unwrap();
        client.write_all(request.as_bytes()).await.unwrap();
        client
    }

    /// The Python server's side of the next forwarded request.
    pub async fn python(&self) -> UnixStream {
        let (stream, _) = timeout(TOO_LONG, self.python.accept())
            .await
            .expect("no request was forwarded")
            .unwrap();
        stream
    }

    /// Send `request`, answer it with `answer`, and return what each side received.
    pub async fn exchange(&self, request: &str, answer: &str) -> (String, String) {
        let mut client = self.client(request).await;
        let mut python = self.python().await;
        let forwarded = read_head(&mut python).await;
        python.write_all(answer.as_bytes()).await.unwrap();
        drop(python);
        (forwarded, read_head(&mut client).await)
    }
}

/// Read up to the blank line that ends the headers.
pub async fn read_head(stream: &mut (impl AsyncRead + Unpin)) -> String {
    read_until(stream, "\r\n\r\n").await
}

/// Read until what has arrived ends with `end`.
pub async fn read_until(stream: &mut (impl AsyncRead + Unpin), end: &str) -> String {
    let mut text = Vec::new();
    while !text.ends_with(end.as_bytes()) {
        let byte = timeout(TOO_LONG, stream.read_u8()).await;
        match byte.unwrap_or_else(|_| panic!("only got {:?}", String::from_utf8_lossy(&text))) {
            Ok(byte) => text.push(byte),
            Err(_) => panic!("closed after {:?}", String::from_utf8_lossy(&text)),
        }
    }
    String::from_utf8(text).unwrap()
}

/// Read until the other side closes, whether it does so cleanly or not.
pub async fn read_to_close(stream: &mut (impl AsyncRead + Unpin)) -> String {
    let mut text = Vec::new();
    let _ = timeout(TOO_LONG, stream.read_to_end(&mut text))
        .await
        .expect("the connection stayed open");
    String::from_utf8(text).unwrap()
}
