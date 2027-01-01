//! The clients' connections: how long an idle one stays open, and where one request on it ends and
//! the next begins.

mod support;

use std::time::Duration;

use support::in_process::InProcess;
use support::server::Server;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

const TOO_LONG: Duration = Duration::from_secs(10);

/// Read until what has arrived ends with `end`.
async fn read_until(stream: &mut TcpStream, end: &str) -> String {
    let mut text = Vec::new();
    while !text.ends_with(end.as_bytes()) {
        let byte = timeout(TOO_LONG, stream.read_u8()).await;
        text.push(byte.expect("no more came").expect("it was closed"));
    }
    String::from_utf8(text).unwrap()
}

/// Read until the other side closes.
async fn read_to_close(stream: &mut TcpStream) -> String {
    let mut text = String::new();
    timeout(TOO_LONG, stream.read_to_string(&mut text))
        .await
        .expect("the connection stayed open")
        .unwrap();
    text
}

#[tokio::test]
async fn an_idle_connection_is_closed() {
    let server = InProcess::start().await;
    let address = server.listen(Duration::from_millis(200)).await;
    let mut used = TcpStream::connect(address).await.unwrap();
    used.write_all(b"POST /api/v1/spools HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\n{")
        .await
        .unwrap();
    // A slow request is not idle.
    tokio::time::sleep(Duration::from_millis(500)).await;
    used.write_all(b"}").await.unwrap();
    let answer = read_until(&mut used, "}").await;
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");

    let mut unused = TcpStream::connect(address).await.unwrap();

    assert_eq!(read_to_close(&mut used).await, "");
    assert_eq!(read_to_close(&mut unused).await, "");
}

/// A request with two lengths is how one request is smuggled inside another, past a proxy.
#[tokio::test]
async fn a_request_with_two_lengths_does_not_hide_another() {
    let server = Server::start();
    let mut client = TcpStream::connect(server.program.address()).await.unwrap();
    let smuggled = "GET /api/v1/health HTTP/1.1\r\nHost: a\r\n\r\n";

    client
        .write_all(
            format!(
                "POST /api/v1/spools HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\
                 Content-Length: {}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n{smuggled}",
                5 + smuggled.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();

    let answers = read_to_close(&mut client).await;
    assert_eq!(answers.matches("HTTP/1.1 ").count(), 1, "{answers}");
    assert!(!answers.contains("home_assistant"), "{answers}");
}

/// Its body can't be told from the next request.
#[tokio::test]
async fn a_request_whose_length_is_no_number_is_refused() {
    let server = Server::start();
    let mut client = TcpStream::connect(server.program.address()).await.unwrap();

    client
        .write_all(b"POST /api/v1/scans HTTP/1.1\r\nHost: a\r\nContent-Length: abc\r\n\r\n{}")
        .await
        .unwrap();

    let answer = read_to_close(&mut client).await;
    assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
}

/// A client that is still sending would otherwise miss the answer.
#[tokio::test]
async fn an_answer_before_the_end_of_an_upload_reaches_the_client() {
    const SIZE: usize = 20 * 1024 * 1024;
    let server = Server::start();
    let mut client = TcpStream::connect(server.program.address()).await.unwrap();

    client
        .write_all(
            format!("POST /mcp HTTP/1.1\r\nHost: a\r\nContent-Length: {SIZE}\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
    client.write_all(&vec![0; SIZE]).await.unwrap();

    let answer = read_until(&mut client, "}").await;
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    // The connection is still good for the next request.
    client
        .write_all(b"GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n")
        .await
        .unwrap();
    let next = read_until(&mut client, "}").await;
    assert!(next.starts_with("HTTP/1.1 401"), "{next}");
}
