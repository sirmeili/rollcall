//! What the front door changes on the way through, and what it doesn't, byte for byte.
//!
//! Only the routes the Python server still has are forwarded. `/mcp` stands for them here.

mod support;

use std::time::Duration;

use support::fake_python::{FrontDoor, read_head, read_to_close, read_until};
use tokio::io::AsyncWriteExt;

const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n";

/// The headers named `name`, in order.
fn values<'a>(message: &'a str, name: &str) -> Vec<&'a str> {
    message
        .lines()
        .filter_map(|line| line.split_once(": "))
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
        .collect()
}

#[tokio::test]
async fn a_request_arrives_as_the_client_sent_it() {
    let front_door = FrontDoor::open().await;
    let mut client = front_door
        .client(
            "PUT /api/v1/shopping-list%2Fitems/%C3%A9%2db%20/size?x=1&x=%20+&empty= HTTP/1.1\r\n\
             Host: rollcall.lan:8000\r\n\
             Accept: text/html\r\n\
             Accept: application/json\r\n\
             X-Requested-With: rollcall\r\n\
             Content-Length: 5\r\n\r\n\
             hello",
        )
        .await;
    let port = client.local_addr().unwrap().port();

    let mut python = front_door.python().await;

    assert_eq!(
        read_until(&mut python, "hello").await,
        format!(
            "PUT /api/v1/shopping-list%2Fitems/%C3%A9%2db%20/size?x=1&x=%20+&empty= HTTP/1.1\r\n\
             host: rollcall.lan:8000\r\n\
             accept: text/html\r\n\
             accept: application/json\r\n\
             x-requested-with: rollcall\r\n\
             content-length: 5\r\n\
             x-rollcall-peer: 127.0.0.1 {port}\r\n\r\n\
             hello"
        )
    );
    python.write_all(OK.as_bytes()).await.unwrap();
    assert!(read_head(&mut client).await.starts_with("HTTP/1.1 200 OK"));
}

#[tokio::test]
async fn an_answer_arrives_as_the_python_server_sent_it() {
    let front_door = FrontDoor::open().await;
    let mut client = front_door
        .client("GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n")
        .await;
    let mut python = front_door.python().await;
    read_head(&mut python).await;

    let answer = "HTTP/1.1 409 Conflict\r\n\
                  date: Tue, 29 Dec 2026 12:00:00 GMT\r\n\
                  server: uvicorn\r\n\
                  set-cookie: session=a; HttpOnly\r\n\
                  set-cookie: seen=b\r\n\
                  x-rollcall: 1\r\n\
                  content-length: 2\r\n\r\n\
                  no";
    python.write_all(answer.as_bytes()).await.unwrap();

    assert_eq!(read_until(&mut client, "\r\n\r\nno").await, answer);
}

#[tokio::test]
async fn an_answer_with_no_body_is_passed_on() {
    let front_door = FrontDoor::open().await;

    let answer = "HTTP/1.1 200 OK\r\ncontent-length: 1234\r\n\r\n";
    let (_, received) = front_door
        .exchange("HEAD /mcp HTTP/1.1\r\nHost: a\r\n\r\n", answer)
        .await;
    assert_eq!(values(&received, "content-length"), ["1234"]);

    let answer = "HTTP/1.1 304 Not Modified\r\netag: \"a\"\r\n\r\n";
    let (_, received) = front_door
        .exchange("GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n", answer)
        .await;
    assert!(received.starts_with("HTTP/1.1 304 Not Modified"));
    assert_eq!(values(&received, "etag"), ["\"a\""]);
}

#[tokio::test]
async fn headers_about_one_connection_are_not_passed_on() {
    let front_door = FrontDoor::open().await;

    let (forwarded, received) = front_door
        .exchange(
            "GET /mcp HTTP/1.1\r\nHost: a\r\n\
             Connection: Upgrade, X-Only-Here\r\nX-Only-Here: 1\r\n\
             Upgrade: websocket\r\nKeep-Alive: timeout=5\r\nTE: trailers\r\n\
             Proxy-Connection: keep-alive\r\nCookie: session=a\r\n\r\n",
            "HTTP/1.1 200 OK\r\nconnection: keep-alive, x-private\r\nx-private: 1\r\n\
             keep-alive: timeout=5\r\nx-rollcall: 1\r\ncontent-length: 0\r\n\r\n",
        )
        .await;

    for name in [
        "connection",
        "x-only-here",
        "upgrade",
        "keep-alive",
        "te",
        "proxy-connection",
    ] {
        assert!(values(&forwarded, name).is_empty(), "{name} was forwarded");
    }
    assert_eq!(values(&forwarded, "cookie"), ["session=a"]);
    for name in ["connection", "x-private", "keep-alive"] {
        assert!(values(&received, name).is_empty(), "{name} was returned");
    }
    assert_eq!(values(&received, "x-rollcall"), ["1"]);
}

#[tokio::test]
async fn a_client_cannot_choose_the_address_the_python_server_sees() {
    let front_door = FrontDoor::open().await;
    for claim in [
        "X-RollCall-Peer: 192.168.1.20 1\r\n",
        "x-rollcall-peer: 192.168.1.20 1\r\nX-ROLLCALL-PEER: 10.0.0.1 1\r\n",
        "X-RollCall-Peer:\r\n",
        "X-RollCall-Peer: 192.168.1.20 1\r\nConnection: X-RollCall-Peer\r\n",
        "Connection: X-RollCall-Peer\r\n",
    ] {
        let (forwarded, _) = front_door
            .exchange(&format!("GET /mcp HTTP/1.1\r\nHost: a\r\n{claim}\r\n"), OK)
            .await;

        let peers = values(&forwarded, "x-rollcall-peer");
        assert_eq!(peers.len(), 1, "{claim}");
        assert!(peers[0].starts_with("127.0.0.1 "), "{claim}: {}", peers[0]);
    }
}

/// Dropping these would make a client behind a proxy on the LAN look like the proxy.
#[tokio::test]
async fn the_proxys_headers_are_passed_on_even_if_connection_names_them() {
    let front_door = FrontDoor::open().await;

    let (forwarded, _) = front_door
        .exchange(
            "GET /mcp HTTP/1.1\r\nHost: a\r\n\
             X-Forwarded-For: 192.168.1.20\r\nX-Forwarded-For: 203.0.113.7\r\n\
             X-Forwarded-Proto: https\r\n\
             Connection: X-Forwarded-For, X-Forwarded-Proto\r\n\r\n",
            OK,
        )
        .await;

    assert_eq!(
        values(&forwarded, "x-forwarded-for"),
        ["192.168.1.20", "203.0.113.7"]
    );
    assert_eq!(values(&forwarded, "x-forwarded-proto"), ["https"]);
}

#[tokio::test]
async fn an_upload_is_passed_on_as_it_arrives() {
    let front_door = FrontDoor::open().await;
    let mut client = front_door
        .client("POST /mcp HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nfirst\r\n")
        .await;
    let mut python = front_door.python().await;

    let start = read_until(&mut python, "first\r\n").await;
    assert_eq!(values(&start, "transfer-encoding"), ["chunked"]);

    client.write_all(b"6\r\nsecond\r\n0\r\n\r\n").await.unwrap();
    assert_eq!(
        read_until(&mut python, "0\r\n\r\n").await,
        "6\r\nsecond\r\n0\r\n\r\n"
    );
}

#[tokio::test]
async fn an_answer_is_passed_on_as_it_arrives() {
    let front_door = FrontDoor::open().await;
    let mut client = front_door
        .client("GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n")
        .await;
    let mut python = front_door.python().await;
    read_head(&mut python).await;

    python
        .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nfirst\r\n")
        .await
        .unwrap();
    read_until(&mut client, "5\r\nfirst\r\n").await;

    python.write_all(b"0\r\n\r\n").await.unwrap();
    assert_eq!(read_until(&mut client, "0\r\n\r\n").await, "0\r\n\r\n");
}

/// A request with two lengths is how one request is smuggled inside another.
#[tokio::test]
async fn a_request_with_two_lengths_is_forwarded_with_one() {
    let front_door = FrontDoor::open().await;
    let _client = front_door
        .client(
            "POST /mcp HTTP/1.1\r\nHost: a\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n\
             0\r\n\r\nGET /smuggled HTTP/1.1\r\n\r\n",
        )
        .await;

    let forwarded = read_head(&mut front_door.python().await).await;

    let lengths = values(&forwarded, "content-length").len();
    let chunked = values(&forwarded, "transfer-encoding").len();
    assert!(lengths + chunked <= 1, "{forwarded}");
    assert!(!forwarded.contains("smuggled"));
}

/// As uvicorn does: a client that is still sending would otherwise miss the answer.
#[tokio::test]
async fn an_answer_before_the_end_of_an_upload_reaches_the_client() {
    const SIZE: usize = 20 * 1024 * 1024;
    let front_door = FrontDoor::open().await;
    let mut client = front_door
        .client(&format!(
            "POST /mcp HTTP/1.1\r\nHost: a\r\nContent-Length: {SIZE}\r\n\r\n"
        ))
        .await;
    let mut python = front_door.python().await;
    read_head(&mut python).await;
    python
        .write_all(b"HTTP/1.1 413 Payload Too Large\r\ncontent-length: 0\r\n\r\n")
        .await
        .unwrap();
    drop(python);

    client.write_all(&vec![0; SIZE]).await.unwrap();

    assert!(read_head(&mut client).await.starts_with("HTTP/1.1 413"));
    // The connection is still good for the next request.
    client
        .write_all(b"GET /mcp?next HTTP/1.1\r\nHost: a\r\n\r\n")
        .await
        .unwrap();
    let next = read_head(&mut front_door.python().await).await;
    assert!(next.starts_with("GET /mcp?next "));
}

#[tokio::test]
async fn the_python_server_sees_a_client_leave_before_its_answer() {
    let front_door = FrontDoor::open().await;
    let client = front_door
        .client("GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n")
        .await;
    let mut python = front_door.python().await;
    read_head(&mut python).await;

    drop(client);

    assert_eq!(read_to_close(&mut python).await, "");
}

#[tokio::test]
async fn the_python_server_sees_a_client_leave_during_its_answer() {
    let front_door = FrontDoor::open().await;
    let mut client = front_door
        .client("GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n")
        .await;
    let mut python = front_door.python().await;
    read_head(&mut python).await;
    python
        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nstart")
        .await
        .unwrap();
    read_until(&mut client, "start").await;

    drop(client);

    assert_eq!(read_to_close(&mut python).await, "");
}

#[tokio::test]
async fn an_answer_the_python_server_never_finishes_is_not_passed_off_as_whole() {
    let front_door = FrontDoor::open().await;
    let mut client = front_door
        .client("GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n")
        .await;
    let mut python = front_door.python().await;
    read_head(&mut python).await;
    python
        .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nstart\r\n")
        .await
        .unwrap();
    drop(python);

    let received = read_to_close(&mut client).await;

    assert!(received.contains("start"));
    assert!(!received.ends_with("0\r\n\r\n"));
}

#[tokio::test]
async fn without_an_answer_from_the_python_server_the_client_is_told_to_try_again() {
    let front_door = FrontDoor::open().await;
    let mut client = front_door
        .client("GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n")
        .await;
    let mut python = front_door.python().await;
    read_head(&mut python).await;
    drop(python);

    let received = read_until(&mut client, "}").await;

    assert!(received.starts_with("HTTP/1.1 502 Bad Gateway"));
    assert_eq!(values(&received, "content-type"), ["application/json"]);
    assert_eq!(values(&received, "cache-control"), ["no-store"]);
    assert!(
        received.ends_with(
            r#"{"detail":"RollCall is starting or restarting. Try again in a moment."}"#
        )
    );
    // Only the server's own answers have it, so a paired phone knows this isn't one.
    assert!(values(&received, "x-rollcall").is_empty());
}

#[tokio::test]
async fn an_idle_connection_is_closed() {
    let front_door = FrontDoor::open_with_idle(Duration::from_millis(200)).await;
    let mut used = front_door
        .client("GET /mcp HTTP/1.1\r\nHost: a\r\n\r\n")
        .await;
    let mut python = front_door.python().await;
    read_head(&mut python).await;
    // A slow answer is not idle.
    tokio::time::sleep(Duration::from_millis(500)).await;
    python.write_all(OK.as_bytes()).await.unwrap();
    assert!(read_head(&mut used).await.starts_with("HTTP/1.1 200 OK"));

    let mut unused = front_door.client("").await;

    assert_eq!(read_to_close(&mut used).await, "");
    assert_eq!(read_to_close(&mut unused).await, "");
}
