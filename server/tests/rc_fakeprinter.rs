//! `rc-fakeprinter`, run as a process against a broker of the test's own.

mod support;

use std::fs;
use std::net::TcpListener;

use insta::assert_snapshot;
use support::fake_broker::{ACCESS_CODE, FakeBroker, Message, USER};
use support::tool::{Ran, Running, Tool, report};
use tempfile::TempDir;

const REPORTS: &str = "device/FAKE01/report";
const REQUESTS: &str = "device/FAKE01/request";
const PUSHALL: &str = r#"{"pushing": {"sequence_id": "0", "command": "pushall"}}"#;

fn new_folder() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// Play FAKE01 on the broker, with some more arguments.
fn play(broker: &FakeBroker, folder: &TempDir, more: &[&str]) -> Running {
    player(broker, folder, more).start()
}

/// FAKE01 on the broker, with some more arguments, to be started.
fn player(broker: &FakeBroker, folder: &TempDir, more: &[&str]) -> Tool {
    let (port, full) = (broker.port.to_string(), report("pushall.json"));
    let arguments = [
        "--port",
        &port,
        "--serial",
        "FAKE01",
        "--report",
        full.to_str().unwrap(),
    ];
    Tool::new("rc-fakeprinter", folder.path())
        .arguments(&[&arguments, more].concat())
        .set("RC_ACCESS_CODE", ACCESS_CODE)
}

/// Run it to its end, with an access code.
fn run(folder: &TempDir, arguments: &[&str]) -> Ran {
    Tool::new("rc-fakeprinter", folder.path())
        .arguments(arguments)
        .set("RC_ACCESS_CODE", "a-secret-code")
        .run()
}

#[tokio::test]
async fn it_publishes_its_report_then_each_change() {
    let broker = FakeBroker::start();
    let folder = new_folder();
    let captured = "{\"print\": {\"n\": 1}}\r\n\n  \n{\"print\": {\"n\": 2}}\n";
    fs::write(folder.path().join("job.jsonl"), captured).unwrap();
    let change = report("remain-delta.json");

    let changes = [
        "--then",
        change.to_str().unwrap(),
        "job.jsonl",
        "--interval",
        "0.1",
    ];
    let printer = play(&broker, &folder, &changes);

    let published = broker.wait_for_messages(REPORTS, 4).await;
    let read = |name| {
        fs::read_to_string(report(name))
            .unwrap()
            .replace("\r\n", "\n")
    };
    assert_eq!(published[0].replace("\r\n", "\n"), read("pushall.json"));
    assert_eq!(
        published[1].replace("\r\n", "\n"),
        read("remain-delta.json")
    );
    assert_eq!(
        published[2..],
        [r#"{"print": {"n": 1}}"#, r#"{"print": {"n": 2}}"#]
    );
    let clients = broker.clients();
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].user, USER);

    let ran = printer.interrupt();
    let output = ran.summary().replace(&broker.port.to_string(), "[port]");
    assert_snapshot!(output, @r"
    exit code 0
    --- stdout
    --- stderr
    playing printer FAKE01 on 127.0.0.1:[port]
    published a change
    published a change
    published a change
    ");
}

/// A whole captured print is played back as it was, one report per line.
#[tokio::test]
async fn it_plays_back_a_captured_print() {
    let broker = FakeBroker::start();
    let folder = new_folder();
    let capture = report("p1s-print-paused.jsonl");
    let arguments = ["--then", capture.to_str().unwrap(), "--interval", "0"];
    // It runs until the test ends.
    let _printer = player(&broker, &folder, &arguments)
        .killed_on_purpose()
        .start();

    let text = fs::read_to_string(capture).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let published = broker.wait_for_messages(REPORTS, lines.len() + 1).await;

    assert!(lines.len() > 1);
    assert_eq!(published[1..], lines);
}

#[tokio::test]
async fn it_answers_each_pushall_and_nothing_else() {
    let broker = FakeBroker::start();
    let folder = new_folder();
    let mut printer = play(&broker, &folder, &["--then", "--interval", "60"]);
    broker.wait_for_messages(REPORTS, 1).await;

    for other in [
        r#"{"pushing": {"command": "start"}}"#,
        r#"{"print": {}}"#,
        "[1]",
        "7",
        "no",
    ] {
        broker.publish(REQUESTS, other);
    }
    broker.publish(REQUESTS, PUSHALL);
    printer.wait_for_line("answered pushall");
    broker.wait_for_messages(REPORTS, 2).await;
    broker.publish(REQUESTS, PUSHALL);
    let reports = broker.wait_for_messages(REPORTS, 3).await;

    assert_eq!(reports.len(), 3);
    assert_eq!(reports[0], reports[1]);
    assert_eq!(reports[0], reports[2]);
    let last: Vec<Message> = broker.messages().split_off(6);
    let topics: Vec<&str> = last.iter().map(|message| message.topic.as_str()).collect();
    assert_eq!(topics, [REQUESTS, REPORTS, REQUESTS, REPORTS]);

    let ran = printer.interrupt();
    assert_eq!((ran.code, ran.stdout.as_str()), (0, ""));
}

#[tokio::test]
async fn it_ends_when_the_broker_does() {
    let broker = FakeBroker::start();
    let folder = new_folder();
    let printer = play(&broker, &folder, &[]);
    broker.wait_for_messages(REPORTS, 1).await;

    broker.hang_up();

    let ran = printer.wait();
    assert_eq!(ran.code, 1);
    assert!(ran.stderr.contains("Cannot reach the broker: "), "{ran:?}");
}

#[tokio::test]
async fn a_wrong_access_code_is_reported_and_not_shown() {
    let broker = FakeBroker::start();
    let folder = new_folder();
    fs::write(folder.path().join("full.json"), "{}").unwrap();
    let port = broker.port.to_string();

    let ran = run(
        &folder,
        &["--port", &port, "--serial", "S", "--report", "full.json"],
    );

    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    --- stderr
    Cannot reach the broker: [code:135] Not authorized
    ");
    assert_eq!(broker.clients()[0].access_code, "a-secret-code");
    assert!(broker.messages().is_empty());
}

#[test]
fn a_broker_that_cannot_be_reached_is_reported() {
    let folder = new_folder();
    fs::write(folder.path().join("full.json"), "{}").unwrap();
    // A port that was free a moment ago.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let port = port.unwrap().port().to_string();

    let common = ["--serial", "S", "--report", "full.json"];
    let ran = run(&folder, &[&["--port", &port], &common[..]].concat());
    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    --- stderr
    Cannot reach the broker: [Errno 111] Connection refused
    ");
    let ran = run(
        &folder,
        &[&["--host", "nowhere.invalid"], &common[..]].concat(),
    );
    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    --- stderr
    Cannot reach the broker: [Errno -2] Name or service not known
    ");
}

#[test]
fn it_needs_an_access_code() {
    let folder = new_folder();
    let arguments = ["--serial", "FAKE01", "--report", "missing.json"];
    let tool = || Tool::new("rc-fakeprinter", folder.path()).arguments(&arguments);

    let without = tool().run();
    assert_snapshot!(without.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    Set RC_ACCESS_CODE to the broker's access code.
    ");
    assert_eq!(tool().set("RC_ACCESS_CODE", "").run(), without);
}

#[test]
fn files_that_cannot_be_read_are_refused_before_connecting() {
    let folder = new_folder();
    fs::write(folder.path().join("full.json"), "{}").unwrap();
    fs::write(folder.path().join("broken.json"), "{").unwrap();
    fs::write(folder.path().join("job.jsonl"), "{\"print\": {}}\n{\n").unwrap();

    let ran = run(&folder, &["--serial", "S", "--report", "missing.json"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    Cannot read a report file: [Errno 2] No such file or directory: 'missing.json'
    ");
    for files in [
        &["broken.json"] as &[&str],
        &["full.json", "--then", "full.json", "broken.json"],
        &["full.json", "--then", "job.jsonl"],
    ] {
        let ran = run(&folder, &[&["--serial", "S", "--report"], files].concat());
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
        // The rest is each language's own words.
        assert!(
            ran.stderr.starts_with("Cannot read a report file: "),
            "{ran:?}"
        );
        assert_eq!(ran.stderr.lines().count(), 1, "{ran:?}");
    }
}

#[test]
fn help_and_mistakes_in_the_options_are_shown_as_before() {
    let folder = new_folder();
    let mut output = String::new();
    for arguments in [
        &["--help"] as &[&str],
        &[],
        &["--serial", "S"],
        &["--serial", "S", "--report", "r", "--port", "x"],
        &["--serial", "S", "--report", "r", "--interval", "soon"],
        &[
            "--serial", "S", "--report", "r", "extra", "--then", "a", "b",
        ],
    ] {
        let ran = run(&folder, arguments);
        let arguments = arguments.join(" ");
        output += &format!("$ rc-fakeprinter {arguments}\n{}\n", ran.summary());
    }
    assert_snapshot!(output);
}
