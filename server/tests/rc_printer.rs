//! `rc-printer check`, run as a process against a printer of the test's own.

mod support;

use std::fs;
use std::net::TcpListener;
use std::path::Path;

use insta::assert_snapshot;
use rollcall::decoder::{SyntheticTag, to_hex};
use serde_json::{Value, json};
use support::fake_broker::{ACCESS_CODE, FakeBroker, USER};
use support::saved::{SavedDatabase, settings_key};
use support::tool::{Ran, Tool, report};
use tempfile::TempDir;

const SERIAL: &str = "01P00A000000001";
const REPORTS: &str = "device/01P00A000000001/report";
const REQUESTS: &str = "device/01P00A000000001/request";

fn new_folder() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// A tool in `folder` that finds `broker` as the printer P1S in PRINTERS.
fn check(broker: &FakeBroker, folder: &TempDir, arguments: &[&str]) -> Tool {
    Tool::new("rc-printer", folder.path())
        .arguments(&[&["check"], arguments].concat())
        .set("PRINTERS", &broker.printers("P1S", SERIAL))
}

fn read(name: &str) -> String {
    fs::read_to_string(report(name)).unwrap()
}

/// What it printed, with what is new for each broker replaced.
fn summary(ran: &Ran, broker: &FakeBroker) -> String {
    ran.summary().replace(&broker.sha256[..16], "[certificate]")
}

fn write_dump(folder: &TempDir, name: &str, tag: &SyntheticTag) {
    fs::write(folder.path().join(name), tag.image(None).unwrap()).unwrap();
}

/// The messages that --save wrote.
fn saved(file: &Path) -> Vec<Value> {
    let text = fs::read_to_string(file).unwrap();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn it_shows_what_a_real_printer_reported() {
    let broker = FakeBroker::start();
    broker.answer_pushall(SERIAL, &read("p1s-pushall.json"));
    let folder = new_folder();

    let ran = check(&broker, &folder, &["--seconds", "0.5"]).run();

    assert_snapshot!(summary(&ran, &broker));
    // The first connection only looks at the certificate. The access code goes over the second.
    assert_eq!(broker.connections(), 2);
    let [client] = &broker.clients()[..] else {
        panic!("not one login")
    };
    assert_eq!(
        (client.user.as_str(), client.access_code.as_str()),
        (USER, ACCESS_CODE)
    );
    assert!(client.id.starts_with("rollcall-check-"), "{}", client.id);
    let [request] = &broker.on(REQUESTS)[..] else {
        panic!("not one request")
    };
    let request: Value = serde_json::from_str(request).unwrap();
    assert_eq!(request["pushing"]["command"], "pushall");
    // The check leaves nothing behind.
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

/// Each slot, what kind of ID it reports, and which tags are in it. No ID is printed.
#[tokio::test]
async fn it_says_which_tags_are_in_the_slots() {
    let folder = new_folder();
    let color = |color: &str| SyntheticTag {
        color_rgba: color.to_owned(),
        ..SyntheticTag::default()
    };
    let (in_slot, by_uid, elsewhere) = (color("000000FF"), color("FF0000FF"), color("00FF00FF"));
    write_dump(&folder, "a.bin", &in_slot);
    write_dump(&folder, "b.bin", &by_uid);
    write_dump(&folder, "c.bin", &elsewhere);
    let trays = json!([
        {"id": "0", "tray_type": "PLA", "tray_info_idx": "GFA00", "remain": 37,
         "tray_uuid": to_hex(&in_slot.tray_uid).to_lowercase(), "tag_uid": to_hex(&in_slot.tag_uid)},
        {"id": "1"},
        {"id": "2", "tray_type": "PETG", "remain": -1, "tray_uuid": "0".repeat(32), "tag_uid": ""},
        {"id": "3", "tray_uuid": "A".repeat(32), "tag_uid": to_hex(&by_uid.tag_uid),
         "tray_color": "ff0000", "tray_sub_brands": "PLA Basic"},
    ]);
    let full = json!({"print": {"ams": {"ams": [{"id": "0", "tray": trays}]}}});
    let broker = FakeBroker::start();
    broker.answer_pushall(SERIAL, &full.to_string());

    let ran = check(
        &broker,
        &folder,
        &["--dump", "a.bin", "b.bin", "c.bin", "--seconds", "0.5"],
    )
    .run();

    let output = summary(&ran, &broker);
    for id in [&in_slot, &by_uid, &elsewhere] {
        assert!(!output.contains(&to_hex(&id.tray_uid)), "{output}");
        assert!(!output.contains(&to_hex(&id.tag_uid)), "{output}");
    }
    assert_snapshot!(output);
}

/// Ctrl+C ends a long capture early, and what was heard until then is shown and saved.
#[tokio::test]
async fn what_was_heard_before_ctrl_c_is_kept() {
    let folder = new_folder();
    let broker = FakeBroker::start();
    broker.answer_pushall(SERIAL, &read("pushall.json"));
    let arguments = ["--seconds", "3600", "--save", "out/captures/p1s.jsonl"];
    let running = check(&broker, &folder, &arguments).start();
    broker.wait_for_messages(REPORTS, 1).await;

    // None of these is a report that can be used. The largest is too long.
    for other in ["not json", "", &format!("\"{}\"", "x".repeat(1_000_000))] {
        broker.publish(REPORTS, other);
    }
    broker.publish(REPORTS, &read("remain-delta.json"));
    broker.publish(REPORTS, "[1]");
    // Time for the last message to arrive.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let ran = running.interrupt();

    assert_snapshot!(summary(&ran, &broker));
    // "[1]" has nothing that is kept.
    let file = folder.path().join("out/captures/p1s.jsonl");
    assert_eq!(saved(&file).len(), 2);
}

/// A capture can be shared: only the AMS and the print job are in it, and nothing in it names a
/// tag, a device, a job, a file or an address.
#[tokio::test]
async fn a_capture_is_saved_without_what_identifies_anything() {
    let tray = "A1B2C3D4E5F60718293A4B5C6D7E8F90";
    let first = json!({"print": {
        "wifi_signal": "-40dBm",
        "net": {"ip": 1},
        "gcode_state": "RUNNING",
        "mc_percent": 42,
        "subtask_name": "Benchy for Sam",
        "gcode_file": "/data/Metadata/benchy_for_sam.gcode",
        "task_id": "123456789",
        "gcode_start_time": "1764400000",
        "command": "push_status",
        "ams": {
            "ams": [{"ams_id": "X1", "chip_id": "", "sn": null, "humidity": 1.50, "tray": [
                {"id": "0", "tray_uuid": tray}, {"id": "1", "tray_uuid": tray},
                {"id": "2", "tag_uid": "AABBCCDD11223344"},
            ]}],
            "note": format!("{SERIAL} at 192.168.1.40, version 1.2.3, Grün"),
        },
    }});
    let folder = new_folder();
    let broker = FakeBroker::start();
    broker.answer_pushall(SERIAL, &first.to_string());
    let running = check(
        &broker,
        &folder,
        &["--seconds", "3600", "--save", "p1s.jsonl"],
    )
    .start();
    broker.wait_for_messages(REPORTS, 1).await;
    for next in [
        json!({"print": {"command": "push_status", "wifi_signal": "-41dBm"}}),
        json!({"info": {"command": "get_version"}}),
        json!({"print": {"command": "push_status", "subtask_name": "Benchy for Sam"}}),
    ] {
        broker.publish(REPORTS, &next.to_string());
    }
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let ran = running.interrupt();
    assert_eq!(ran.code, 0, "{ran:?}");
    assert!(
        ran.stdout
            .ends_with("Saved the redacted messages to p1s.jsonl\n")
    );

    let text = fs::read_to_string(folder.path().join("p1s.jsonl")).unwrap();
    let messages = saved(&folder.path().join("p1s.jsonl"));
    let [first, last] = &messages[..] else {
        panic!("not two messages: {text}")
    };
    // Equal values stay equal, so the reports can still be compared with each other.
    let trays = &first["print"]["ams"]["ams"][0]["tray"];
    let ids = [
        &trays[0]["tray_uuid"],
        &trays[2]["tag_uid"],
        &first["print"]["subtask_name"],
        &first["print"]["gcode_file"],
        &first["print"]["ams"]["ams"][0]["ams_id"],
    ];
    assert_eq!(trays[0]["tray_uuid"], trays[1]["tray_uuid"]);
    assert_eq!(
        first["print"]["subtask_name"],
        last["print"]["subtask_name"]
    );

    let mut shown = text.clone();
    for (number, id) in ids.into_iter().enumerate() {
        let id = id.as_str().unwrap();
        let hash = id.strip_prefix("redacted-").unwrap();
        assert_eq!(hash.len(), 12);
        assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
        shown = shown.replace(id, &format!("redacted-{number}"));
    }
    assert_snapshot!(shown);
}

#[tokio::test]
async fn each_capture_has_its_own_stand_ins() {
    let folder = new_folder();
    let broker = FakeBroker::start();
    broker.answer_pushall(SERIAL, r#"{"print": {"subtask_name": "Benchy"}}"#);
    for file in ["a.jsonl", "b.jsonl"] {
        let ran = check(&broker, &folder, &["--seconds", "0.5", "--save", file]).run();
        assert_snapshot!("no_ams", summary(&ran, &broker).replace(file, "[file]"));
    }
    let name = |file| saved(&folder.path().join(file))[0]["print"]["subtask_name"].clone();
    assert_ne!(name("a.jsonl"), name("b.jsonl"));
}

#[tokio::test]
async fn a_printer_that_cannot_be_used_is_reported() {
    let folder = new_folder();
    let broker = FakeBroker::start();
    let printers = broker
        .printers("P1S", SERIAL)
        .replace(ACCESS_CODE, "a-secret-code");
    let run = |printers: &str| {
        Tool::new("rc-printer", folder.path())
            .arguments(&["check"])
            .set("PRINTERS", printers)
            .run()
    };

    let ran = run(&printers);
    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    --- stderr
    Cannot connect to P1S: [code:135] Not authorized
    ");

    // A port that was free a moment ago.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let port = port.unwrap().port().to_string();
    let ran = run(&printers.replace(&broker.port.to_string(), &port));
    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    --- stderr
    Cannot connect to P1S: [Errno 111] Connection refused
    ");
    let ran = run(&printers.replace("127.0.0.1", "nowhere.invalid"));
    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    --- stderr
    Cannot connect to P1S: [Errno -2] Name or service not known
    ");
}

#[tokio::test]
async fn a_connection_that_ends_early_is_reported() {
    let folder = new_folder();
    let broker = FakeBroker::start();
    let running = check(&broker, &folder, &["--save", "p1s.jsonl"]).start();
    broker.wait_for_messages(REQUESTS, 1).await;

    broker.hang_up();

    let ran = running.wait();
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    assert!(ran.stderr.starts_with("Cannot connect to P1S: "), "{ran:?}");
    assert!(!folder.path().join("p1s.jsonl").exists());
}

#[test]
fn it_needs_a_printer_and_readable_dumps() {
    let folder = new_folder();
    let run = |arguments: &[&str]| {
        let printers = json!([
            {"name": "P1S", "host": "127.0.0.1", "serial": "S1", "access_code": "c"},
        ]);
        Tool::new("rc-printer", folder.path())
            .arguments(&[&["check"], arguments].concat())
            .set("PRINTERS", &printers.to_string())
            .run()
    };
    let without = Tool::new("rc-printer", folder.path()).arguments(&["check"]);
    let without = without.run();
    assert_snapshot!(without.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    No such printer: add it on the Devices page, or in PRINTERS in server/.env.
    ");
    // The printer comes first, then the dumps.
    assert_eq!(run(&["--name", "X1C", "--dump", "bad.bin"]), without);

    fs::write(folder.path().join("bad.bin"), "x").unwrap();
    fs::write(folder.path().join("blank.bin"), [0; 1024]).unwrap();
    let ran = run(&["--dump", "bad.bin"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    Cannot read a dump: must be a 1024-byte tag image
    ");
    let ran = run(&["--name", "P1S", "--dump", "blank.bin"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    Cannot read a dump: tag has no material ID
    ");
    let ran = run(&["--dump", "missing.bin"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    Cannot read a dump: not a file
    ");
}

/// A mistake in PRINTERS is an error, and the access codes in it aren't shown.
#[test]
fn unusable_printers_are_refused_without_their_access_code() {
    let folder = new_folder();
    for printers in [
        r#"[{"name": "P", "access_code": "a-secret-code""#.to_owned(),
        json!([{"name": "P", "host": "h", "serial": "S 1", "access_code": "a-secret-code"}])
            .to_string(),
        json!([{"name": "P", "host": "h", "access_code": "a-secret-code"}]).to_string(),
        json!([
            {"name": "P", "host": "h", "serial": "S1", "access_code": "a-secret-code"},
            {"name": "Q", "host": "i", "serial": "S1", "access_code": "a-secret-code"},
        ])
        .to_string(),
    ] {
        let ran = Tool::new("rc-printer", folder.path())
            .arguments(&["check"])
            .set("PRINTERS", &printers)
            .run();
        assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{ran:?}");
        assert!(ran.stderr.to_uppercase().contains("PRINTERS"), "{ran:?}");
        assert!(!ran.stderr.contains("a-secret-code"), "{ran:?}");
    }
}

/// The printers saved in the app come first, then those that are only in PRINTERS.
#[tokio::test]
async fn it_finds_the_printers_saved_in_the_app() {
    let broker = FakeBroker::start();
    let database = SavedDatabase::new();
    for (id, name) in [(1, "Codeless"), (2, "Unusable"), (3, "Saved")] {
        database
            .save_printer(id, name, broker.port, ACCESS_CODE)
            .await;
    }
    database
        .sql("UPDATE printer SET access_code = NULL WHERE id = 1")
        .await;
    database
        .sql("UPDATE printer SET host = '' WHERE id = 2")
        .await;
    let run = |arguments: &[&str], serial: &str, key: &str| {
        let ran = database
            .tool("rc-printer")
            .arguments(&[&["check", "--seconds", "0.1"], arguments].concat())
            .set("PRINTERS", &broker.printers("EnvOnly", serial))
            .set("SETTINGS_KEY", key)
            .run();
        summary(&ran, &broker)
    };
    let key = settings_key();

    assert_snapshot!(run(&[], "ENV1", &key), @r"
    exit code 0
    --- stdout
    Saved: certificate [certificate]..., 0 messages
    No AMS in the report.
    --- stderr
    printer 2: saved values are not usable; not connecting
    ");
    assert_snapshot!(run(&["--name", "EnvOnly"], "ENV1", &key), @r"
    exit code 0
    --- stdout
    EnvOnly: certificate [certificate]..., 0 messages
    No AMS in the report.
    --- stderr
    printer 2: saved values are not usable; not connecting
    ");
    // Once a printer is saved in the app, what PRINTERS says about it doesn't count.
    assert_snapshot!(run(&["--name", "EnvOnly"], "SAVED3", &key), @r"
    exit code 2
    --- stdout
    --- stderr
    printer 2: saved values are not usable; not connecting
    No such printer: add it on the Devices page, or in PRINTERS in server/.env.
    ");
    // Without the key, the saved access codes can't be read.
    assert_snapshot!(run(&[], "ENV1", ""), @r"
    exit code 0
    --- stdout
    EnvOnly: certificate [certificate]..., 0 messages
    No AMS in the report.
    --- stderr
    ");
    assert!(!database.folder.path().join("settings.key").exists());
}

#[test]
fn help_and_mistakes_in_the_options_are_shown_as_before() {
    let folder = new_folder();
    let mut output = String::new();
    for arguments in [
        &[] as &[&str],
        &["-h"],
        &["check", "-h"],
        &["chek"],
        &["check", "P1S"],
        &["check", "--seconds", "soon"],
        &["check", "--s", "1"],
        &["check", "--name"],
    ] {
        let ran = Tool::new("rc-printer", folder.path())
            .arguments(arguments)
            .run();
        let arguments = arguments.join(" ");
        output += &format!("$ rc-printer {arguments}\n{}\n", ran.summary());
    }
    assert_snapshot!(output);
}
