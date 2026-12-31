//! `GET /api/v1/health`, which the container's health check, the web app and the phones read.

mod support;

use std::time::{Duration, Instant};

use insta::assert_snapshot;
use nix::sys::signal::{Signal, kill};
use reqwest::Method;
use rstest::rstest;
use support::answer::send;
use support::program::WEB_PAGE;
use support::server::Server;
use tokio::time::sleep;

const HEALTH: &str = "/api/v1/health";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[tokio::test]
async fn it_answers_anyone() {
    let server = Server::start();

    let answer = send(server.get(HEALTH)).await;
    let outside = send(server.get(HEALTH).header("X-Forwarded-For", "203.0.113.7")).await;

    assert_snapshot!(answer.summary());
    assert_eq!(outside.summary(), answer.summary());
    // Only under the API's path: anywhere else is a page of the web app.
    assert_eq!(send(server.get("/health")).await.text, WEB_PAGE);
    assert_eq!(send(server.get("/api/v1/health/")).await.status, 404);
}

#[rstest]
#[case::a_release("1.4.0", COMMIT, "1.4.0")]
#[case::a_release_candidate(" 1.4.0-rc.1 ", "", "1.4.0-rc.1")]
#[case::a_build_with_only_a_commit("", COMMIT, "dev (0123456)")]
#[case::a_build_with_neither(" ", " ", "dev")]
#[tokio::test]
async fn it_gives_the_version_the_image_was_built_with(
    #[case] version: &str,
    #[case] commit: &str,
    #[case] expected: &str,
) {
    let settings = [("ROLLCALL_VERSION", version), ("ROLLCALL_COMMIT", commit)];
    let server = Server::start_with(&settings);

    let health = send(server.get(HEALTH)).await.json();

    assert_eq!(health["version"], expected);
}

#[tokio::test]
async fn it_gives_the_state_of_the_home_assistant_links() {
    let settings = [
        // Nothing listens there.
        ("MQTT_URL", "mqtt://127.0.0.1:1"),
        ("HA_URL", "http://127.0.0.1:1"),
        ("HA_TOKEN", "a-token"),
    ];
    let server = Server::start_with(&settings);

    let mut links = send(server.get(HEALTH)).await.json()["home_assistant"].take();
    while links["mqtt"] == "connecting" {
        sleep(Duration::from_millis(50)).await;
        links = send(server.get(HEALTH)).await.json()["home_assistant"].take();
    }

    assert_eq!(links["mqtt"], "disconnected");
    assert_eq!(links["events"], "ready");
}

#[tokio::test]
async fn it_can_only_be_read_with_get() {
    let server = Server::start();

    for method in [Method::HEAD, Method::POST, Method::OPTIONS] {
        let answer = send(server.request(method.clone(), HEALTH)).await;

        assert_eq!(answer.status, 405, "{method}");
        assert_eq!(answer.header("allow"), Some("GET"), "{method}");
        assert_eq!(answer.header("x-rollcall"), Some("1"), "{method}");
    }
}

/// It is a 502, as for any request the Python server can't answer: the app reads a 503 as "no
/// tag key constant". And it has no X-RollCall header, which tells a phone that the server
/// itself answered.
#[tokio::test]
async fn it_is_unhealthy_while_the_python_server_is_down() {
    let server = Server::start();

    kill(server.program.python(), Signal::SIGKILL).unwrap();
    server.program.wait_for_log("was killed by SIGKILL", 1);
    let down = send(server.get(HEALTH)).await;
    server.program.wait_for_log("the Python server is ready", 2);
    let back = send(server.get(HEALTH)).await;

    assert_snapshot!(down.summary());
    assert_eq!(back.status, 200);
}

#[tokio::test]
async fn it_is_unhealthy_while_the_python_server_does_not_answer() {
    let server = Server::start();
    let python = server.program.python();

    kill(python, Signal::SIGSTOP).unwrap();
    let asked = Instant::now();
    let hung = send(server.get(HEALTH)).await;
    let waited = asked.elapsed();
    kill(python, Signal::SIGCONT).unwrap();

    assert_eq!(hung.status, 502);
    // The container's health check gives up after 4 seconds.
    assert!(waited < Duration::from_secs(4), "{waited:?}");
    assert_eq!(send(server.get(HEALTH)).await.status, 200);
}

/// The front door asks the Python server for part of some answers at paths of its own. For a
/// client each is a page of the web app, like any other path.
#[rstest]
#[tokio::test]
async fn a_client_cannot_ask_the_python_server_what_the_front_door_asks(
    #[values("/front-door/home-assistant", "/front-door/email")] path: &str,
) {
    let server = Server::start();

    for peer in [None, Some("127.0.0.1 1"), Some("")] {
        let mut request = server.get(path);
        if let Some(peer) = peer {
            request = request.header("X-RollCall-Peer", peer);
        }
        assert_eq!(send(request).await.text, WEB_PAGE, "{peer:?}");
    }
}
