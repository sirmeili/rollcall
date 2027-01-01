//! The `rollcall` program: how it starts, whom it takes for a client on the LAN, its health check
//! and how it stops.

mod support;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Output};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use nix::sys::signal::Signal;
use support::program::{ADMIN_TOKEN, DATABASE, Program, WEB_PAGE};

const ANY_PORT: [&str; 2] = ["--listen", "127.0.0.1:0"];

/// Ask with a token, which is accepted only on the LAN (ADR-0006). `/mcp` is only for machine
/// tokens, so the admin token gets `ON_THE_LAN` there, or `OFF_THE_LAN`.
fn ask_with_a_token(program: &Program, headers: &str) -> String {
    let token = format!("Authorization: Bearer {ADMIN_TOKEN}\r\n");
    program.get("/mcp", &(token + headers))
}

const ON_THE_LAN: &str = "only machine tokens can use this endpoint";
const OFF_THE_LAN: &str = "tokens are accepted only from the local network";

#[test]
fn it_answers() {
    let program = Program::start();
    program.wait_until_ready();

    let health = program.get("/api/v1/health", "");
    let mcp = ask_with_a_token(&program, "");

    assert!(health.starts_with("HTTP/1.1 200 OK"), "{health}");
    assert!(mcp.starts_with("HTTP/1.1 403 Forbidden"), "{mcp}");
    assert!(mcp.contains("x-rollcall: 1"), "{mcp}");
    assert!(mcp.contains(ON_THE_LAN), "{mcp}");
}

/// Here 10.0.0.0/8 is the LAN, so the test, on 127.0.0.1, is a client from outside it.
#[test]
fn a_client_from_outside_cannot_pass_for_one_on_the_lan() {
    let settings = [
        ("TRUSTED_NETWORKS", "10.0.0.0/8"),
        ("FORWARDED_ALLOW_IPS", "10.0.0.9"),
    ];
    let program = Program::start_with(&ANY_PORT, &settings);
    program.wait_until_ready();

    for claim in [
        "",
        "X-Forwarded-For: 10.0.0.1\r\n",
        "X-Real-IP: 10.0.0.1\r\n",
        "Forwarded: for=10.0.0.1\r\n",
    ] {
        let mcp = ask_with_a_token(&program, claim);
        assert!(mcp.contains(OFF_THE_LAN), "{claim}: {mcp}");
    }
}

#[test]
fn a_client_on_the_lan_is_trusted() {
    let program = Program::start_with(&ANY_PORT, &[("TRUSTED_NETWORKS", "127.0.0.0/8")]);
    program.wait_until_ready();

    assert!(ask_with_a_token(&program, "").contains(ON_THE_LAN));
}

#[test]
fn a_trusted_proxy_says_who_its_client_is() {
    let settings = [
        ("TRUSTED_NETWORKS", "10.0.0.0/8,127.0.0.0/8"),
        ("FORWARDED_ALLOW_IPS", "127.0.0.1"),
    ];
    let program = Program::start_with(&ANY_PORT, &settings);
    program.wait_until_ready();

    for (forwarded, expected) in [
        ("X-Forwarded-For: 10.0.0.1\r\n", ON_THE_LAN),
        ("X-Forwarded-For: 203.0.113.7\r\n", OFF_THE_LAN),
        // The left entry came from the client.
        ("X-Forwarded-For: 10.0.0.1, 203.0.113.7\r\n", OFF_THE_LAN),
        // Without the header, the client would be taken for the proxy.
        (
            "X-Forwarded-For: 203.0.113.7\r\nConnection: X-Forwarded-For\r\n",
            OFF_THE_LAN,
        ),
    ] {
        let mcp = ask_with_a_token(&program, forwarded);
        assert!(mcp.contains(expected), "{forwarded}: {mcp}");
    }
}

/// The log names each request's client, so that whoever sets up a proxy sees whom the server takes
/// for it.
#[test]
fn each_request_is_logged() {
    for (proxies, client) in [("", "127.0.0.1:"), ("127.0.0.1", "203.0.113.7:0")] {
        let settings = [("FORWARDED_ALLOW_IPS", proxies)];
        let program = Program::start_with(&ANY_PORT, &settings);
        program.wait_until_ready();

        let forwarded = "X-Forwarded-For: 203.0.113.7\r\n";
        program.get("/api/v1/spools?limit=2&search=a%20b", forwarded);
        program.get("/api/v1/%68ealth", forwarded);
        program.get("/", &format!("Authorization: Bearer secret\r\n{forwarded}"));

        let log = program.log();
        let lines: Vec<_> = log
            .lines()
            .filter(|line| line.starts_with("INFO:"))
            .collect();
        assert_eq!(lines.len(), 3, "{log}");
        for (line, rest) in lines.iter().zip([
            r#" - "GET /api/v1/spools?limit=2&search=a%20b HTTP/1.1" 401 Unauthorized"#,
            r#" - "GET /api/v1/health HTTP/1.1" 200 OK"#,
            r#" - "GET / HTTP/1.1" 200 OK"#,
        ]) {
            assert!(line.starts_with(&format!("INFO:     {client}")), "{line}");
            assert!(line.ends_with(rest), "{line}");
        }
        assert!(!log.contains("secret"), "{log}");
    }
}

/// What a proxy or a client says can't add a line to the log.
#[test]
fn a_request_can_not_write_its_own_log_line() {
    let settings = [("FORWARDED_ALLOW_IPS", "127.0.0.1")];
    let program = Program::start_with(&ANY_PORT, &settings);
    program.wait_until_ready();

    let claim = "X-Forwarded-For: made up\r\n";
    program.get("/a%0AINFO:%20made%20up", claim);

    let log = program.log();
    assert!(
        log.contains("INFO:     unknown:0 - \"GET /a%0AINFO:%20made%20up HTTP/1.1\""),
        "{log}"
    );
    assert!(!log.contains("\nINFO: made up"), "{log}");
}

#[test]
fn a_stop_signal_stops_it_in_order() {
    for signal in [Signal::SIGTERM, Signal::SIGINT] {
        let mut program = Program::start();
        program.wait_until_ready();
        // So that it has opened the database.
        let list = program.get("/api/v1/spools", "Authorization: Bearer rcm_unknown\r\n");
        assert!(list.starts_with("HTTP/1.1 401"), "{list}");

        program.signal(signal);

        assert_eq!(program.wait_for_exit().code(), Some(0), "{signal}");
        assert!(program.log().ends_with("rollcall: stopped\n"));
        // The database is one whole file again, so a copy of it misses nothing.
        let database = program.folder.path().join(DATABASE);
        assert!(database.exists());
        assert!(!database.with_extension("db-wal").exists(), "{signal}");
    }
}

/// Docker kills it after 10 seconds.
#[test]
fn a_request_that_does_not_end_cannot_keep_it_from_stopping() {
    let mut program = Program::start();
    program.wait_until_ready();
    let mut stream = TcpStream::connect(program.address()).unwrap();
    let started = "POST /api/v1/auth/login HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\n{";
    stream.write_all(started.as_bytes()).unwrap();
    // Until the server has read it. Nothing outside shows that.
    sleep(Duration::from_millis(500));
    let start = Instant::now();

    program.signal(Signal::SIGTERM);

    assert_eq!(program.wait_for_exit().code(), Some(0));
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_page_of_the_web_app_is_served() {
    let program = Program::start();
    program.wait_until_ready();

    assert!(program.get("/", "").contains(WEB_PAGE));
}

/// Run `rollcall healthcheck` as Docker does, for the server at this address.
fn health_check(address: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rollcall"))
        .args(["healthcheck", "--listen", address])
        // It is not for the health check, which asks its own computer.
        .env("http_proxy", "http://127.0.0.1:1")
        .output()
        .unwrap()
}

#[test]
fn the_health_check_passes_while_the_server_works() {
    let mut program = Program::start();
    program.wait_until_ready();
    let address = program.address();

    let working = health_check(&address);
    program.signal(Signal::SIGTERM);
    program.wait_for_exit();
    let stopped = health_check(&address);

    assert_eq!(working.status.code(), Some(0), "{working:?}");
    assert_eq!(stopped.status.code(), Some(1), "{stopped:?}");
    assert!(stopped.stderr.starts_with(b"rollcall: "), "{stopped:?}");
}

/// Docker gives up after 5 seconds, and then the log doesn't say why.
#[test]
fn the_health_check_fails_if_the_server_hangs_or_refuses() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap().to_string();
    let start = Instant::now();

    let hung = health_check(&address);

    assert_eq!(hung.status.code(), Some(1), "{hung:?}");
    assert!(start.elapsed() < Duration::from_secs(5));

    let refuses = thread::spawn(move || {
        // The first is the check that has given up.
        for stream in server.incoming().take(2) {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 1024]);
            let _ = stream.write_all(b"HTTP/1.1 500 Broken\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let refused = health_check(&address);

    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    refuses.join().unwrap();
}

/// The keys for phone notifications are sealed with it, so it is needed from the start.
#[test]
fn a_settings_key_that_is_none_ends_the_program() {
    let mut program = Program::start_with(&ANY_PORT, &[("SETTINGS_KEY", "not a key")]);

    assert_eq!(program.wait_for_exit().code(), Some(1));
    let log = program.log();
    let message = "SETTINGS_KEY must be 32 random bytes in base64";
    assert!(log.contains(message), "{log}");
    assert!(!log.contains("not a key"), "{log}");
}

#[test]
fn a_mistake_in_how_it_is_run_is_reported() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = taken.local_addr().unwrap().to_string();
    for (arguments, code, message) in [
        (vec!["sh"], 2, "unknown argument: sh"),
        (vec!["--listen", &taken], 1, "could not listen on"),
    ] {
        let mut program = Program::start_with(&arguments, &[]);

        assert_eq!(program.wait_for_exit().code(), Some(code), "{message}");
        assert!(program.log().contains(message), "{}", program.log());
    }
}
