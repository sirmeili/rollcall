//! Who is told of a change of stock after it is saved: Home Assistant, and people by email. The
//! front door's database poll tells them. It looks in the database every few seconds, so it
//! doesn't matter which of the two servers made the change (ADR-0009, ADR-0034).

mod support;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use nix::sys::signal::{Signal, kill};
use reqwest::Method;
use serde_json::{Value, json};
use support::fake_mail::FakeMail;
use support::server::Server;
use support::shelf::{SPOOLS, Shelf, done, same_tag};
use support::waiting::wait_until;

/// A Home Assistant that takes every event, and keeps its type and data.
struct FakeHomeAssistant {
    url: String,
    events: Arc<Mutex<Vec<(String, Value)>>>,
}

impl FakeHomeAssistant {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let events = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&events);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut lines = (&mut stream).lines().map(Result::unwrap);
                let head: Vec<String> = (&mut lines).take_while(|line| !line.is_empty()).collect();
                let path = head[0].split(' ').nth(1).unwrap().to_owned();
                let length = head.iter().find_map(|line| {
                    let (name, value) = line.split_once(": ")?;
                    let is_length = name.eq_ignore_ascii_case("content-length");
                    is_length.then(|| value.parse().unwrap())
                });
                let mut body = vec![0; length.unwrap_or(0)];
                stream.read_exact(&mut body).unwrap();
                let event = path.strip_prefix("/api/events/").unwrap().to_owned();
                let data = serde_json::from_slice(&body).unwrap();
                kept.lock().unwrap().push((event, data));
                let answer = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
                stream.get_mut().write_all(answer.as_bytes()).unwrap();
            }
        });
        Self { url, events }
    }

    fn events(&self) -> Vec<(String, Value)> {
        self.events.lock().unwrap().clone()
    }

    async fn wait_for(&self, count: usize) -> Vec<(String, Value)> {
        let what = format!("{count} events");
        wait_until(&what, || self.events().len() >= count).await;
        self.events()
    }
}

/// Every change that a spool goes through, and what follows from it.
#[tokio::test]
async fn a_change_is_told_to_home_assistant_and_by_email() {
    let mail = FakeMail::start();
    let home = FakeHomeAssistant::start();
    let mut settings = mail.settings();
    settings.extend([("HA_URL", home.url.as_str()), ("HA_TOKEN", "test-ha-token")]);
    let shelf = Shelf::on(Server::start_with(&settings)).await;
    shelf
        .server
        .sql(
            r#"UPDATE user SET email = 'boss@example.com' WHERE username = 'admin';
             INSERT INTO notification_choice (user_id, kind, channel, "on")
             SELECT id, 'low_stock', 'email', 1 FROM user WHERE username = 'admin'"#,
        )
        .await;
    let tag = same_tag(1, "000000FF");
    shelf.scan(&tag, "received").await;
    done(
        shelf
            .patch("/api/v1/products/1", json!({"low_stock_threshold": 1}))
            .await,
    );
    // It is low now. The first look at the database only learns what was low before.
    let [low] = mail.wait_for().await;
    assert_eq!(low.to, ["boss@example.com"]);

    let events = home.wait_for(2).await;
    assert_eq!(events[0].0, "rollcall_spool_received");
    assert_eq!(events[0].1["spool_id"], 1);
    assert_eq!(events[0].1["source"], "scanner");
    assert_eq!(events[1].0, "rollcall_low_stock");

    let path = format!("{SPOOLS}/1/events");
    done(shelf.post(&path, json!({"action": "opened"})).await);
    let events = home.wait_for(3).await;
    assert_eq!(
        (events[2].0.as_str(), &events[2].1["source"]),
        ("rollcall_spool_opened", &json!("ui"))
    );
}

/// The front door answers on its own while the Python server is down. What it saves is there for
/// the Python server when that is back, and what must happen with the change has happened.
#[tokio::test]
async fn a_change_is_saved_while_the_python_server_is_down() {
    let shelf = Shelf::new().await;
    shelf.scan(&same_tag(1, "000000FF"), "received").await;
    shelf
        .server
        .sql(
            "INSERT INTO print_request (id, requester_id, title, notes, quantity, priority, status,
                                        created_at, updated_at)
             VALUES (1, 1, 'Lamp', '', 1, 'normal', 'waiting_on_filament',
                     '2026-11-01 08:00:00.000000', '2026-11-01 08:00:00.000000');
             INSERT INTO filament_choice (id, request_id, position, product_id, note, grams)
             VALUES (1, 1, 0, 1, '', 1500)",
        )
        .await;
    let program = &shelf.server.program;
    kill(program.python(), Signal::SIGKILL).unwrap();
    program.wait_for_log("starting it again", 1);

    shelf.scan(&same_tag(2, "000000FF"), "received").await;
    let left = json!({"grams_left_g": 900});
    let path = format!("{SPOOLS}/1");
    done(shelf.by(&shelf.admin, Method::PATCH, &path, left).await);
    let printers = shelf.server.get("/api/v1/printers");
    let without = support::answer::send(printers).await;
    assert_eq!(without.status, 502);

    let status = "SELECT status FROM print_request";
    assert_eq!(shelf.server.value(status).await.unwrap(), "queued");
    program.wait_for_log("the Python server is ready", 2);
    let request = shelf.read("/api/v1/requests/1").await;
    assert_eq!(request["status"], "queued");
}
