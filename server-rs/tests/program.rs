//! The `rollcall` program with the real Python server as its child. `uvicorn` must be on the
//! PATH, from server/'s environment (README.md).

mod support;

use std::net::TcpListener;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use support::program::{ADMIN_TOKEN, DATABASE, Program, WEB_PAGE, is_running};

const ANY_PORT: [&str; 2] = ["--listen", "127.0.0.1:0"];

/// Ask for the route that the Python server still has, with a token, which it accepts only on the
/// LAN (ADR-0006). `/mcp` is only for machine tokens, so the admin token gets `ON_THE_LAN` there,
/// or `OFF_THE_LAN`.
fn ask_python(program: &Program, headers: &str) -> String {
    let token = format!("Authorization: Bearer {ADMIN_TOKEN}\r\n");
    program.get("/mcp", &(token + headers))
}

const ON_THE_LAN: &str = "only machine tokens can use this endpoint";
const OFF_THE_LAN: &str = "tokens are accepted only from the local network";

#[test]
fn the_real_server_answers_through_the_front_door() {
    let program = Program::start();
    program.wait_until_ready();

    let mcp = ask_python(&program, "");

    assert!(mcp.starts_with("HTTP/1.1 403 Forbidden"), "{mcp}");
    assert!(mcp.contains("x-rollcall: 1"), "{mcp}");
    assert!(mcp.contains(ON_THE_LAN), "{mcp}");
    // uvicorn's access log names the client, not the socket.
    assert!(program.log().contains("127.0.0.1:"), "{}", program.log());
    program.wait_for_log("\"GET /mcp HTTP/1.1\" 403", 1);
}

/// Here 10.0.0.0/8 is the LAN, so the test, on 127.0.0.1, is a client from outside it.
#[test]
fn a_client_from_outside_cannot_pass_for_one_on_the_lan() {
    let program = Program::start_with(&ANY_PORT, &[("TRUSTED_NETWORKS", "10.0.0.0/8")]);
    program.wait_until_ready();

    for claim in [
        "",
        "X-RollCall-Peer: 10.0.0.1 1\r\n",
        "x-rollcall-peer: 10.0.0.1 1\r\nX-ROLLCALL-PEER: 10.0.0.1 1\r\n",
        "Connection: x-rollcall-peer\r\nX-RollCall-Peer: 10.0.0.1 1\r\n",
    ] {
        let mcp = ask_python(&program, claim);
        assert!(mcp.contains(OFF_THE_LAN), "{claim}: {mcp}");
    }
}

#[test]
fn a_client_on_the_lan_is_trusted() {
    let program = Program::start_with(&ANY_PORT, &[("TRUSTED_NETWORKS", "127.0.0.0/8")]);
    program.wait_until_ready();

    assert!(ask_python(&program, "").contains(ON_THE_LAN));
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
        let mcp = ask_python(&program, forwarded);
        assert!(mcp.contains(expected), "{forwarded}: {mcp}");
    }
}

#[test]
fn a_server_that_dies_is_started_again() {
    let program = Program::start();
    program.wait_until_ready();
    let first = program.python();

    kill(first, Signal::SIGKILL).unwrap();

    program.wait_for_log("was killed by SIGKILL; starting it again in 1 s", 1);
    assert!(ask_python(&program, "").starts_with("HTTP/1.1 502"));
    program.wait_for_log("the Python server is ready", 2);
    assert_ne!(program.python(), first);
    let health = program.get("/api/v1/health", "");
    assert!(health.starts_with("HTTP/1.1 200 OK"), "{health}");
}

#[test]
fn a_stop_signal_stops_both_processes_in_order() {
    for signal in [Signal::SIGTERM, Signal::SIGINT] {
        let mut program = Program::start();
        program.wait_until_ready();
        let python = program.python();
        // The front door opens the database too.
        let list = program.get("/api/v1/spools", "Authorization: Bearer rcm_unknown\r\n");
        assert!(list.starts_with("HTTP/1.1 401"), "{list}");

        program.signal(signal);

        assert_eq!(program.wait_for_exit().code(), Some(0), "{signal}");
        assert!(!is_running(python));
        // uvicorn's last words, once the app has stopped its own work.
        assert!(program.log().contains("Application shutdown complete"));
        // The database is one whole file again, so a copy of it misses nothing.
        let database = program.folder.path().join(DATABASE);
        assert!(database.exists());
        assert!(!database.with_extension("db-wal").exists(), "{signal}");
    }
}

/// The front door has made the database's tables by itself (tests/schema.rs).
#[test]
fn it_answers_its_own_routes_before_the_python_server_is_ready() {
    let slow = ["--listen", "127.0.0.1:0", "--", "sh", "-c", "sleep 60"];
    let program = Program::start_with(&slow, &[]);
    program.wait_for_log("listening on", 1);

    let token = "Authorization: Bearer rcm_unknown\r\n";
    let list = program.get("/api/v1/spools", token);
    let health = program.get("/api/v1/health", "");
    let page = program.get("/", "");
    let forwarded = program.get("/mcp", "");

    assert!(list.starts_with("HTTP/1.1 401"), "{list}");
    assert!(page.contains(WEB_PAGE), "{page}");
    // Health is that of both servers.
    assert!(health.starts_with("HTTP/1.1 502"), "{health}");
    assert!(forwarded.starts_with("HTTP/1.1 502"), "{forwarded}");
}

#[test]
fn a_server_that_will_not_stop_is_killed_before_docker_would() {
    let deaf = r#"trap "" TERM; echo "Started server process [$$]"; sleep 60"#;
    let mut program =
        Program::start_with(&["--listen", "127.0.0.1:0", "--", "sh", "-c", deaf], &[]);
    program.wait_for_log("Started server process", 1);
    let python = program.python();
    let start = Instant::now();

    program.signal(Signal::SIGTERM);

    assert_eq!(program.wait_for_exit().code(), Some(0));
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(!is_running(python));
}

#[test]
fn a_setting_the_python_server_refuses_ends_the_program() {
    let mut program = Program::start_with(&ANY_PORT, &[("HA_DISCOVERY_PREFIX", "a b")]);

    // Python's code for an error that nothing caught.
    assert_eq!(program.wait_for_exit().code(), Some(1));
    let log = program.log();
    assert!(log.contains("ha_discovery_prefix"), "{log}");
    assert!(
        log.contains("can't start: it exited with code 1 before it was ready"),
        "{log}"
    );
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
fn a_server_that_ends_before_it_is_ready_is_a_failure() {
    for (ending, code) in [("exit 0", 1), ("exit 7", 7), ("kill -9 $$", 1)] {
        let arguments = ["--listen", "127.0.0.1:0", "--", "sh", "-c", ending];
        let mut program = Program::start_with(&arguments, &[]);

        assert_eq!(program.wait_for_exit().code(), Some(code), "{ending}");
    }
}

#[test]
fn a_mistake_in_how_it_is_run_is_reported() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = taken.local_addr().unwrap().to_string();
    for (arguments, code, message) in [
        (vec!["sh"], 2, "unknown argument: sh"),
        (vec!["--listen", &taken], 1, "could not listen on"),
        (
            vec!["--listen", "127.0.0.1:0", "--", "/no/such/program"],
            1,
            "it could not be run: No such file",
        ),
    ] {
        let mut program = Program::start_with(&arguments, &[]);

        assert_eq!(program.wait_for_exit().code(), Some(code), "{message}");
        assert!(program.log().contains(message), "{}", program.log());
    }
}

#[test]
fn only_this_user_can_reach_the_socket() {
    // The front door gives the command `--uds <socket>`: $0 and $1 here.
    let look = r#"stat -c "mode %a" "$(dirname "$1")"; exit 1"#;
    let arguments = ["--listen", "127.0.0.1:0", "--", "sh", "-c", look];
    let mut program = Program::start_with(&arguments, &[]);
    program.wait_for_exit();

    assert!(program.log().contains("mode 700"), "{}", program.log());
}
