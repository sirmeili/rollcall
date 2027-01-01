//! The upgrade from one image to another (docs/testing.md): in place, by changing the image's tag,
//! and as a test server does it, with a backup that `prepare` restores and scrubs
//! (deploy/candidate/compose.yaml).
//!
//! It is only run on request (README.md, Tests of the image). PREVIOUS_IMAGE is upgraded from, and
//! ROLLCALL_IMAGE to. ROLLCALL_EXPECTED_VERSION is the version that ROLLCALL_IMAGE reports.

mod support;

use reqwest::Method;
use serde_json::{Value, json};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{Connection, query_scalar};
use support::answer::send;
use support::compose::{Session, Stack, given};
use support::program::DATABASE;
use support::tool::Tool;

const PASSWORD: &str = "correct horse battery";
const PREVIOUS: &str = "rollcall";
const CANDIDATE: &str = "candidate";
const PREVIOUS_PORT: u16 = 18010;
const CANDIDATE_PORT: u16 = 18011;
/// 32 bytes in base64.
const SETTINGS_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// What the previous image handed out.
struct Tokens {
    scanner: String,
    machine: String,
    phone: String,
}

fn token(made: &Value) -> String {
    made["token"].as_str().unwrap().to_owned()
}

async fn save(stack: &Stack, who: &Session, group: &str, values: Value) {
    let path = format!("/settings/{group}");
    let body = json!({"values": values});
    stack.ask(who, Method::PUT, &path, body).await;
}

async fn setting(stack: &Stack, who: &Session, group: &str, key: &str) -> Value {
    let answer = stack.read(who, &format!("/settings/{group}")).await;
    let settings = answer["settings"].as_array().unwrap();
    let found = settings.iter().find(|setting| setting["key"] == key);
    found.unwrap().clone()
}

/// A scanner receives and opens a spool.
fn scan_a_spool(stack: &Stack, token: &str) {
    let folder = tempfile::tempdir().unwrap();
    let simulate = |arguments: &[&str]| {
        let tool = Tool::new("rc-sim", folder.path()).arguments(arguments);
        let tool = tool
            .set("RC_TOKEN", token)
            .set("RC_DEVICE_ID", "upgrade-sim");
        let ran = tool.run();
        assert_eq!(ran.code, 0, "{ran:?}");
    };
    simulate(&["generate", "spool.bin"]);
    for action in ["received", "opened"] {
        let server = stack.address();
        simulate(&["scan", "spool.bin", "--server", &server, "--action", action]);
    }
}

/// Add data of every kind through the previous image's API.
async fn use_the_previous_image(stack: &Stack) -> Tokens {
    stack.up(PREVIOUS).await;
    let frank = stack.set_up(PREVIOUS, PASSWORD).await;
    let add = async |path: &str, body: Value| stack.ask(&frank, Method::POST, path, body).await;

    let rita = json!({"username": "rita", "password": PASSWORD, "role": "viewer",
                      "requester": true});
    add("/users", rita).await;
    let scanner = add(
        "/devices",
        json!({"id": "upgrade-sim", "name": "Upgrade test"}),
    );
    let scanner = token(&scanner.await);
    scan_a_spool(stack, &scanner);
    let products = stack.read(&frank, "/products").await;

    // Rita's print request, and her phone, which gets phone notifications.
    let rita = stack.sign_in("rita", PASSWORD).await;
    let request = json!({
        "title": "Upgrade test lamp shade", "notes": "", "quantity": 1, "needed_by": null,
        "priority": "normal", "link": "https://makerworld.com/en/models/412877",
        "choices": [{"product_id": products[0]["id"], "note": ""}],
    });
    stack.ask(&rita, Method::POST, "/requests", request).await;
    let phone = json!({"name": "Rita's phone"});
    let phone = stack.ask(&rita, Method::POST, "/devices/mine", phone).await;
    let path = format!("/push/devices/{}", phone["id"].as_str().unwrap());
    let fcm = json!({"route": "fcm", "endpoint": "upgrade-test-fcm-token"});
    stack.ask(&rita, Method::PUT, &path, fcm).await;

    let machine = json!({"name": "Home Assistant", "role": "viewer"});
    let machine = token(&add("/tokens", machine).await);
    let printer = json!({"name": "P1S", "host": "192.0.2.40", "serial": "01P00A000000000",
                         "access_code": "12345678"});
    add("/printers", printer).await;
    let email = json!({"smtp_host": "smtp.example.com", "smtp_password": "a secret",
                       "smtp_from": "RollCall <rollcall@example.com>"});
    save(stack, &frank, "email", email).await;
    let home = json!({"mqtt_url": "mqtt://broker:1883", "ha_url": "http://192.0.2.10:8123"});
    save(stack, &frank, "home-assistant", home).await;
    let firebase = json!({"firebase_project_id": "rollcall-upgrade"});
    save(stack, &frank, "phone-notifications", firebase).await;

    let said = stack.run(PREVIOUS, &["rc-admin", "backup"]);
    assert!(
        said.contains("backup written: /backups/rollcall-"),
        "{said}"
    );
    Tokens {
        scanner,
        machine,
        phone: token(&phone),
    }
}

/// What both upgrades keep.
async fn assert_all_is_there(stack: &Stack) -> Session {
    let health = send(stack.get("/health")).await.json();
    assert_eq!(health["version"], given("ROLLCALL_EXPECTED_VERSION", "dev"));
    assert_eq!(send(stack.get("/setup")).await.json()["open"], false);
    let frank = stack.sign_in("frank", PASSWORD).await;
    let users = stack.read(&frank, "/users").await;
    let mut names: Vec<_> = users.as_array().unwrap().iter().collect();
    names.sort_by_key(|user| user["username"].as_str());
    assert_eq!(names.len(), 2);
    assert_eq!(
        (&names[0]["username"], &names[1]["username"]),
        (&json!("frank"), &json!("rita"))
    );
    let spools = stack.read(&frank, "/spools").await;
    assert_eq!(spools["total"], 1);
    assert_eq!(spools["items"][0]["state"], "open");
    let requests = stack.read(&frank, "/requests").await;
    assert_eq!(requests.as_array().unwrap().len(), 1);
    assert_eq!(requests[0]["title"], "Upgrade test lamp shade");
    let firebase = setting(stack, &frank, "phone-notifications", "firebase_project_id").await;
    assert_eq!(firebase["value"], "rollcall-upgrade");
    frank
}

async fn status_for(stack: &Stack, token: &str) -> u16 {
    send(stack.get("/spools").bearer_auth(token)).await.status
}

async fn phones_registered(stack: &Stack) -> i64 {
    let folder = tempfile::tempdir().unwrap();
    // With the -wal file, which may hold the latest changes.
    let copy = folder.path().to_str().unwrap();
    stack.compose(&["cp", &format!("{CANDIDATE}:/data/."), copy]);
    let options = SqliteConnectOptions::new().filename(folder.path().join(DATABASE));
    let mut database = SqliteConnection::connect_with(&options).await.unwrap();
    let count = query_scalar("SELECT count(*) FROM push_endpoint");
    count.fetch_one(&mut database).await.unwrap()
}

#[tokio::test]
#[ignore = "it runs two images in Docker"]
async fn the_new_image_takes_over_the_previous_one_s_data() {
    let new = given("ROLLCALL_IMAGE", "rollcall:test");
    let settings = vec![
        ("ROLLCALL_IMAGE", given("PREVIOUS_IMAGE", &new)),
        ("TEST_PORT", PREVIOUS_PORT.to_string()),
        ("TEST_BROKER_PORT", "21893".to_owned()),
    ];
    let project = "rollcall-upgrade-previous";
    let mut live = Stack::new("test/compose.yaml", project, PREVIOUS_PORT, settings);
    let tokens = use_the_previous_image(&live).await;

    // In place: the same volumes, and another tag.
    live.set("ROLLCALL_IMAGE", &new);
    live.up(PREVIOUS).await;
    let frank = assert_all_is_there(&live).await;
    assert_eq!(status_for(&live, &tokens.machine).await, 200);
    // These are known, and may not read the list.
    assert_eq!(status_for(&live, &tokens.scanner).await, 403);
    assert_eq!(status_for(&live, &tokens.phone).await, 403);
    assert_eq!(live.read(&frank, "/printers").await[0]["name"], "P1S");
    let password = setting(&live, &frank, "email", "smtp_password").await;
    assert_eq!(password["set"], true);
    live.compose(&["stop"]);

    // The test server, which reads that server's backups.
    let settings = vec![
        ("CANDIDATE_IMAGE", new.clone()),
        ("ROLLCALL_IMAGE", new),
        ("LIVE_BACKUPS_VOLUME", format!("{project}_backups")),
        ("CANDIDATE_PORT", CANDIDATE_PORT.to_string()),
        ("SETTINGS_KEY", SETTINGS_KEY.to_owned()),
        ("COOKIE_SECURE", "false".to_owned()),
        ("CATALOG_SYNC", "off".to_owned()),
        ("TZ", "America/Chicago".to_owned()),
        ("RESTORE", "1".to_owned()),
    ];
    let project = "rollcall-upgrade-candidate";
    let mut candidate = Stack::new("candidate/compose.yaml", project, CANDIDATE_PORT, settings);
    candidate.up(CANDIDATE).await;
    let prepared = candidate.logs("prepare");
    assert!(prepared.contains("restored rollcall-"), "{prepared}");
    let frank = assert_all_is_there(&candidate).await;

    // Nothing it holds can reach the household: no device or machine token works, no phone is
    // registered, and email, Home Assistant and printers are off.
    let devices = candidate.read(&frank, "/devices").await;
    assert_eq!(devices.as_array().unwrap().len(), 1);
    assert_eq!(devices[0]["id"], "upgrade-sim");
    assert_eq!(devices[0]["revoked"], true);
    for token in [&tokens.scanner, &tokens.machine, &tokens.phone] {
        assert_eq!(status_for(&candidate, token).await, 401);
    }
    assert_eq!(candidate.read(&frank, "/tokens").await, json!([]));
    assert_eq!(phones_registered(&candidate).await, 0);
    assert_eq!(candidate.read(&frank, "/printers").await, json!([]));
    for (group, key) in [
        ("email", "smtp_host"),
        ("email", "smtp_from"),
        ("home-assistant", "mqtt_url"),
        ("home-assistant", "ha_url"),
    ] {
        let found = setting(&candidate, &frank, group, key).await;
        assert_eq!(found["set"], false, "{key}");
    }

    // It makes no backups.
    let environment = candidate.inspect(CANDIDATE, "{{.Config.Env}}");
    assert!(environment.contains("DATABASE_URL="), "{environment}");
    // Without a value, it takes the image's own away.
    assert!(!environment.contains("BACKUP_DIR="), "{environment}");
    assert!(!candidate.logs(CANDIDATE).contains("nightly backups"));

    // With RESTORE=0 nothing is restored again: a scanner added since stays.
    let scanner = json!({"id": "after-upgrade", "name": "After the upgrade"});
    candidate
        .ask(&frank, Method::POST, "/devices", scanner)
        .await;
    candidate.set("RESTORE", "0");
    candidate.up(CANDIDATE).await;
    let frank = candidate.sign_in("frank", PASSWORD).await;
    let devices = candidate.read(&frank, "/devices").await;
    let ids: Vec<_> = (devices.as_array().unwrap().iter())
        .map(|device| device["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["after-upgrade", "upgrade-sim"]);
}
