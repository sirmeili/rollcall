//! The settings that Admins change in the app, `/api/v1/settings/{group}` (ADR-0007): what is
//! shown, which values are taken, and that a secret never comes back. Home Assistant's are the
//! Python server's. The test email is in email.rs, and who may do this in writing.rs.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::program::{ADMIN_TOKEN, DATABASE};
use support::saved::{seal, settings_key};
use support::server::Server;
use support::service_account::ServiceAccount;

const GROUPS: [&str; 5] = [
    "general",
    "scanners",
    "catalog",
    "email",
    "phone-notifications",
];
const SALT: &str = "00112233445566778899aabbccddeeff";
const ACCESS_ID: &str = "0123456789abcdef0123456789abcdef.access";
const ACCESS_SECRET: &str = "ffffffffffffffffffffffff0123456789abcdef0123456789abcdefeeeeeeee";
const PASSWORD: &str = "smtp-password-value-1234";

fn path(group: &str) -> String {
    format!("/api/v1/settings/{group}")
}

async fn read(server: &Server, group: &str) -> Answer {
    send(server.get(&path(group)).bearer_auth(ADMIN_TOKEN)).await
}

async fn put(server: &Server, group: &str, body: &Value) -> Answer {
    let request = server.request(Method::PUT, &path(group));
    send(request.bearer_auth(ADMIN_TOKEN).json(body)).await
}

async fn save(server: &Server, group: &str, values: Value) -> Answer {
    put(server, group, &json!({"values": values})).await
}

/// Forget what is saved in the app, so that `.env` or the default counts again.
async fn reset(server: &Server, group: &str, key: &str) -> Answer {
    let request = server.request(Method::DELETE, &format!("{}/{key}", path(group)));
    send(request.bearer_auth(ADMIN_TOKEN)).await
}

/// One setting in an answer.
fn setting(answer: &Answer, key: &str) -> Value {
    assert_eq!(answer.status, 200, "{}", answer.text);
    let settings = answer.json()["settings"].clone();
    let mut settings = settings.as_array().unwrap().iter();
    settings.find(|it| it["key"] == key).unwrap().clone()
}

/// The value and where it comes from, such as `"UTC" default`, or `set app` for a secret.
fn shown(answer: &Answer, key: &str) -> String {
    let setting = setting(answer, key);
    let value = match (&setting["value"], setting["set"] == true) {
        (Value::Null, true) => "set".to_owned(),
        (Value::Null, false) => "-".to_owned(),
        (value, _) => value.to_string(),
    };
    format!("{value} {}", setting["source"].as_str().unwrap())
}

// --- What is shown -----------------------------------------------------------------------------

#[rstest]
#[case::general("general")]
#[case::scanners("scanners")]
#[case::catalog("catalog")]
#[case::email("email")]
#[case::phone_notifications("phone-notifications")]
#[tokio::test]
async fn a_new_server_shows_the_defaults(#[case] group: &str) {
    let server = Server::start_with(&[("CATALOG_SYNC", "daily")]);
    let answer = read(&server, group).await;
    assert_eq!(answer.status, 200);
    assert_json_snapshot!(format!("defaults_{group}"), answer.json());
}

/// The environment's values are the starting ones, tidied as a saved one is.
#[tokio::test]
async fn settings_start_as_the_environment_has_them() {
    let firebase = ServiceAccount::new();
    let mut settings = vec![
        ("TZ", " America/Chicago "),
        ("SESSION_DAYS", " 007 "),
        ("CURRENCY", " eur "),
        ("BAMBU_KDF_SALT", SALT),
        ("CF_ACCESS_CLIENT_ID", ACCESS_ID),
        ("CF_ACCESS_CLIENT_SECRET", ACCESS_SECRET),
        ("CATALOG_SYNC", "weekly"),
        ("SIMILARITY_CUTOFF", "2.50"),
        ("STORE_ADDRESS", " https://eu.store.bambulab.com/ "),
        ("SMTP_HOST", " smtp.example.com "),
        ("SMTP_PORT", "0465"),
        ("SMTP_SECURITY", "tls"),
        ("SMTP_USER", " rollcall "),
        ("SMTP_PASSWORD", PASSWORD),
        ("SMTP_FROM", " RollCall <rollcall@example.com> "),
        ("PUBLIC_URL", " https://rollcall.example.com/ "),
    ];
    settings.extend(firebase.settings());
    let server = Server::start_with(&settings);

    let mut said = String::new();
    for group in GROUPS {
        let answer = read(&server, group).await;
        for setting in answer.json()["settings"].as_array().unwrap() {
            let key = setting["key"].as_str().unwrap();
            assert_eq!(setting["has_env"], true, "{key}");
            said += &format!("{key}: {}\n", shown(&answer, key));
        }
        for secret in [SALT, ACCESS_SECRET, PASSWORD, "PRIVATE KEY"] {
            let text = answer.text.to_lowercase();
            assert!(!text.contains(&secret.to_lowercase()), "{}", answer.text);
        }
    }
    assert_snapshot!(said);
}

/// Set but empty isn't set at all, except for the time zone.
#[tokio::test]
async fn an_empty_value_in_the_environment_is_none() {
    let server = Server::start_with(&[
        ("TZ", " "),
        ("BAMBU_KDF_SALT", " "),
        ("CF_ACCESS_CLIENT_ID", ""),
        ("CF_ACCESS_CLIENT_SECRET", ""),
        ("SMTP_HOST", " "),
        ("SMTP_USER", " "),
        ("SMTP_PASSWORD", ""),
        ("SMTP_FROM", " "),
        ("PUBLIC_URL", " "),
        ("FIREBASE_PROJECT_ID", ""),
        ("FIREBASE_SERVICE_ACCOUNT", ""),
    ]);

    let mut said = String::new();
    for group in ["general", "scanners", "email", "phone-notifications"] {
        let answer = read(&server, group).await;
        for setting in answer.json()["settings"].as_array().unwrap() {
            let key = setting["key"].as_str().unwrap();
            let (now, has_env) = (shown(&answer, key), &setting["has_env"]);
            said += &format!("{key}: {now} {has_env}\n");
        }
    }
    assert_snapshot!(said);
}

// --- Saving ------------------------------------------------------------------------------------

#[tokio::test]
async fn a_saved_value_wins_until_it_is_reset() {
    let server = Server::start_with(&[("SMTP_HOST", "env.example.com")]);
    let host = async || shown(&read(&server, "email").await, "smtp_host");
    assert_eq!(host().await, r#""env.example.com" env"#);

    let saved = save(&server, "email", json!({"smtp_host": " app.example.com\n"})).await;
    assert_eq!(shown(&saved, "smtp_host"), r#""app.example.com" app"#);
    assert_eq!(saved.text, read(&server, "email").await.text);
    // The others in the group stay as they were.
    assert_eq!(shown(&saved, "smtp_port"), r#""587" default"#);

    // Turned off in the app, also if the environment sets it.
    let off = save(&server, "email", json!({"smtp_host": "  "})).await;
    assert_eq!(shown(&off, "smtp_host"), "- app");
    assert_eq!(setting(&off, "smtp_host")["has_env"], true);

    // Again when nothing is saved any more: still fine.
    for _ in 0..2 {
        let reset = reset(&server, "email", "smtp_host").await;
        assert_eq!((reset.status, &*reset.text), (204, ""));
        assert_eq!(host().await, r#""env.example.com" env"#);
    }
}

#[tokio::test]
async fn a_secret_is_stored_sealed_and_never_shown_or_logged() {
    let server = Server::start();
    let firebase = ServiceAccount::new();
    let stored = async |key: &str| {
        let row = format!("SELECT secret || ' ' || value FROM setting WHERE key = '{key}'");
        server.value(&row).await.unwrap()
    };

    for (group, key, value) in [
        ("scanners", "bambu_kdf_salt", SALT),
        ("scanners", "cf_access_client_secret", ACCESS_SECRET),
        ("email", "smtp_password", PASSWORD),
        (
            "phone-notifications",
            "firebase_service_account",
            &firebase.file,
        ),
    ] {
        let saved = save(&server, group, json!({key: value})).await;
        assert_eq!(shown(&saved, key), "set app");
        assert_eq!(setting(&saved, key)["secret"], true);
        let row = stored(key).await;
        assert!(row.starts_with("1 v1:"), "{row}");
        // What would show if any part of it did.
        let part = if value == firebase.file {
            "PRIVATE KEY"
        } else {
            value
        };
        for text in [&saved.text, &row, &server.program.log()] {
            assert!(!text.to_lowercase().contains(&part.to_lowercase()), "{key}");
        }
    }
    // One that isn't a secret is stored as it is.
    save(&server, "email", json!({"smtp_user": "me"})).await;
    assert_eq!(stored("smtp_user").await, "0 me");
}

/// Without SETTINGS_KEY, the server makes a key of its own, which must be kept with the database.
#[tokio::test]
async fn a_new_server_makes_a_key_and_keeps_it() {
    let first = Server::start();
    let folder = first.program.folder.path().to_owned();
    let key_file = folder.join("settings.key");
    let key = fs::read_to_string(&key_file).unwrap();
    let mode = fs::metadata(&key_file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    save(&first, "email", json!({"smtp_password": PASSWORD})).await;
    first.sql("PRAGMA wal_checkpoint(TRUNCATE)").await;

    let moved = tempfile::tempdir().unwrap();
    for file in [DATABASE, "settings.key"] {
        fs::copy(folder.join(file), moved.path().join(file)).unwrap();
    }
    let second = Server::start_in(moved, &[]);

    let password = setting(&read(&second, "email").await, "smtp_password");
    assert_eq!(password["set"], true, "{password}");
    let kept = second.program.folder.path().join("settings.key");
    assert_eq!(fs::read_to_string(kept).unwrap(), key);
    assert!(!second.program.log().contains(key.trim()));
    // With one in the environment, there is no file.
    let given = Server::start_with(&[("SETTINGS_KEY", &settings_key())]);
    assert!(!given.program.folder.path().join("settings.key").exists());
}

#[tokio::test]
async fn a_blank_secret_stays_and_a_cleared_one_goes() {
    let server = Server::start_with(&[("SMTP_PASSWORD", "from the environment")]);
    let stored = async || {
        let row = "SELECT max(value) FROM setting WHERE key = 'smtp_password'";
        server.value(row).await
    };
    save(&server, "email", json!({"smtp_password": PASSWORD})).await;
    let first = stored().await;

    let blank = save(&server, "email", json!({"smtp_password": " "})).await;
    assert_eq!(shown(&blank, "smtp_password"), "set app");
    assert_eq!(stored().await, first);

    // Clearing wins over a value sent with it.
    let body = json!({"values": {"smtp_password": "ignored"}, "clear": ["smtp_password"]});
    let cleared = put(&server, "email", &body).await;
    assert_eq!(shown(&cleared, "smtp_password"), "- app");
    assert_eq!(stored().await.as_deref(), Some(""));

    // A setting that isn't secret can be cleared too.
    save(&server, "email", json!({"smtp_user": "me"})).await;
    let body = json!({"values": {"smtp_user": "ignored"}, "clear": ["smtp_user", "smtp_user"]});
    let cleared = put(&server, "email", &body).await;
    assert_eq!(shown(&cleared, "smtp_user"), "- app");

    reset(&server, "email", "smtp_password").await;
    let back = read(&server, "email").await;
    assert_eq!(shown(&back, "smtp_password"), "set env");
}

/// The database was restored without its key, so the secret has to be entered again.
#[tokio::test]
async fn a_secret_that_another_key_sealed_is_unreadable() {
    let server = Server::start_with(&[("SETTINGS_KEY", &settings_key())]);
    let set = async |sealed: &str| {
        server
            .sql(&format!(
                "INSERT OR REPLACE INTO setting (key, value, secret, updated_at)
                 VALUES ('smtp_password', '{sealed}', 1, '2026-11-01 08:00:00.000000')"
            ))
            .await;
        setting(&read(&server, "email").await, "smtp_password")
    };

    let readable = set(&seal("smtp_password", PASSWORD)).await;
    assert_eq!(
        (&readable["set"], &readable["unreadable"]),
        (&json!(true), &json!(false))
    );
    for sealed in [
        // As another setting's, which can't be moved here.
        seal("ha_token", PASSWORD),
        seal("smtp_password", PASSWORD).replace("v1:", "v2:"),
        seal("smtp_password", PASSWORD).replacen("v1:CQ", "v1:CA", 1),
        "v1:".to_owned(),
        "plain".to_owned(),
    ] {
        assert_json_snapshot!("unreadable", set(&sealed).await);
    }
}

#[tokio::test]
async fn nothing_is_saved_if_one_value_is_refused() {
    let server = Server::start();
    let body = json!({"smtp_host": "ok.example.com", "smtp_port": "0", "tz": "UTC", "nobody": "x"});

    let refused = save(&server, "email", body).await;

    assert_eq!(refused.status, 422);
    assert_snapshot!(refused.text);
    let clear = json!({"values": {"smtp_port": "0"}, "clear": ["ha_token", "smtp_user", "x"]});
    let refused = put(&server, "email", &clear).await;
    assert_eq!(refused.status, 422);
    let problems = refused.json()["detail"]["problems"].clone();
    // Python says them in any order.
    let other = "not a setting here";
    assert_eq!(problems, json!({"ha_token": other, "x": other}));
    assert_eq!(server.count("SELECT count(*) FROM setting").await, 0);
}

#[tokio::test]
async fn who_saved_a_setting_is_kept() {
    let server = Server::start();
    let session = server.session("admin").await;
    let machine = server.machine_token("admin").await;
    let saved_by = async || {
        let row = "SELECT ifnull(updated_by, '-') || ' ' || ifnull(updated_by_token_id, '-')
                   || ' ' || (updated_at LIKE '20__-__-__ __:__:__.______') FROM setting";
        server.value(row).await.unwrap()
    };
    let body = json!({"values": {"currency": "EUR"}});

    let by_user = server.write(Method::PUT, &path("general"), &session);
    assert_eq!(send(by_user.json(&body)).await.status, 200);
    assert_eq!(saved_by().await, "1 - 1");
    let by_machine = server.request(Method::PUT, &path("general"));
    let by_machine = by_machine.bearer_auth(&machine).json(&body);
    assert_eq!(send(by_machine).await.status, 200);
    assert_eq!(saved_by().await, "- 1 1");
    put(&server, "general", &body).await;
    assert_eq!(saved_by().await, "- - 1");
}

/// A session works from anywhere, as for every other page. A token doesn't.
#[tokio::test]
async fn an_admin_changes_settings_away_from_home_too() {
    let server = Server::start();
    let session = server.session("admin").await;

    let request = server.write(Method::PUT, &path("general"), &session);
    let request = request.header("X-Forwarded-For", "203.0.113.7");
    let answer = send(request.json(&json!({"values": {"currency": "EUR"}}))).await;

    assert_eq!(shown(&answer, "currency"), r#""EUR" app"#);
}

// --- Which values are taken --------------------------------------------------------------------

/// What each setting makes of a value: what is stored, or what is wrong with it.
async fn taken(group: &str, key: &str, values: &[&str]) -> String {
    let server = Server::start();
    let mut said = String::new();
    for value in values {
        reset(&server, group, key).await;
        let answer = save(&server, group, json!({key: value})).await;
        let result = if answer.status == 200 {
            shown(&answer, key)
        } else {
            assert_eq!(answer.status, 422, "{}", answer.text);
            let problems = answer.json()["detail"]["problems"].clone();
            assert_eq!(problems.as_object().unwrap().len(), 1);
            format!("refused: {}", problems[key].as_str().unwrap())
        };
        let mut value = format!("{value:?}");
        if value.len() > 90 {
            value = format!("({} characters)", value.chars().count() - 2);
        }
        said += &format!("{value}\n    {result}\n");
    }
    said
}

#[tokio::test]
async fn general_values() {
    let mut said = String::new();
    for (key, values) in [
        (
            "tz",
            &[
                "Europe/Berlin",
                " UTC ",
                "Etc/GMT+5",
                "EST5EDT",
                "US/Pacific",
                "",
                "Mars/Olympus",
                "europe/berlin",
                "posixrules",
                "localtime",
                "Factory",
                "Europe",
                "UTC0",
            ][..],
        ),
        (
            "session_days",
            &[
                "1",
                "365",
                " 07 ",
                "+7",
                "1_0",
                "٣٠",
                "0",
                "366",
                "-7",
                "7.0",
                "7 0",
                "1__0",
                "x",
                "",
                "99999999999999999999999",
            ],
        ),
        (
            "currency",
            &[
                "eur", " Usd ", "XXX", "", "US", "US$", "DOLLARS", "ÄÖÜ", "ſſſ",
            ],
        ),
    ] {
        said += &format!("--- {key}\n{}", taken("general", key, values).await);
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn scanner_values() {
    let long = "a".repeat(129);
    let new_secret = format!("cfast_{}xZz09Zz09", "Ab3".repeat(13));
    let mut said = String::new();
    for (key, values) in [
        (
            "bambu_kdf_salt",
            vec![
                "00ff",
                " 00FF ",
                &long[..128],
                &long[..126],
                "",
                "0",
                "0g",
                &long,
                "00 ff",
            ],
        ),
        (
            "cf_access_client_id",
            vec![
                ACCESS_ID,
                "",
                "0123456789abcdef.access",
                &ACCESS_ID[1..],
                "short.access",
                &ACCESS_ID[..32],
                "0123456789abcdef.ACCESS",
                "0123456789abcdef.access extra",
                "0123456789abcdé.access",
            ],
        ),
        (
            "cf_access_client_secret",
            vec![
                ACCESS_SECRET,
                &new_secret,
                &long[..32],
                &long[..128],
                "",
                &long[..31],
                &long,
                &new_secret[..53],
                "cfat_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "CF-Access-Client-Secret: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ],
        ),
    ] {
        said += &format!("--- {key}\n{}", taken("scanners", key, &values).await);
    }
    assert_snapshot!(said);
}

const ADDRESSES: [&str; 40] = [
    "https://eu.example.com",
    "https://eu.example.com/",
    " https://eu.example.com ",
    "HTTPS://EU.example.com",
    "https://eu.example.com:8443",
    "https://eu.example.com:8443/",
    "https://eu.example.com:",
    "https://[::1]:8443",
    "https://bücher.example",
    "https://a b",
    "https://a\\b",
    "https://a%2Fb",
    "https://example.com:٨",
    "https://a\tb",
    "",
    "http://eu.example.com",
    "eu.example.com",
    "https:eu.example.com",
    "https:/eu.example.com",
    "https://",
    "https:///",
    "https://:443",
    "https://eu.example.com//",
    "https://eu.example.com/search",
    "https://eu.example.com?",
    "https://eu.example.com?q=1",
    "https://eu.example.com#",
    "https://eu.example.com#top",
    "https://me@eu.example.com",
    "https://me:pw@eu.example.com",
    "https://eu.example.com:0",
    "https://eu.example.com:65535",
    "https://eu.example.com:65536",
    "https://eu.example.com:x",
    "https://eu.example.com:-1",
    "https://eu.example.com:1:2",
    "https://[::1",
    "https://::1]",
    "https://[nope]",
    "https://a℀b",
];

#[tokio::test]
async fn catalog_values() {
    let mut said = String::new();
    for (key, values) in [
        (
            "catalog_sync",
            &["off", " daily ", "weekly", "", "Daily", "hourly"][..],
        ),
        (
            "similarity_cutoff",
            &[
                "10",
                "10.0",
                "0.5",
                "50",
                " 2.50 ",
                "+3",
                ".75",
                "7.",
                "1e1",
                "5E-1",
                "1_0.2_5",
                "12.3456789",
                "9.9999999",
                "0.50000049",
                "٧.٥",
                "",
                "0.49",
                "50.01",
                "-1",
                "nan",
                "inf",
                "1_",
                "1e",
                "1__0",
                "0x7",
                "ten",
                "1,5",
            ],
        ),
        ("store_address", &ADDRESSES),
    ] {
        said += &format!("--- {key}\n{}", taken("catalog", key, values).await);
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn email_values() {
    let long = "x".repeat(1025);
    let mut said = String::new();
    for (key, values) in [
        (
            "smtp_host",
            vec![
                "smtp.example.com",
                "192.168.1.2",
                " mail ",
                "[::1]",
                "[::ffff:10.0.0.1]",
                "",
                "a_b",
                "smtp example com",
                "smtp.example.com:25",
                "https://mail",
                "::1",
                "[]",
                "bücher.example",
                &long[..253],
                &long[..254],
                &long,
            ],
        ),
        (
            "smtp_port",
            vec![
                "25", " 0465 ", "65535", "+25", "2_5", "", "0", "65536", "-25", "25.0", "smtp",
            ],
        ),
        (
            "smtp_security",
            vec!["starttls", " tls ", "none", "", "ssl", "TLS"],
        ),
        ("smtp_user", vec!["me", " a b ", "", &long[..1024], &long]),
        ("smtp_password", vec![" a b ", &long[..1024], &long]),
        ("public_url", ADDRESSES.to_vec()),
    ] {
        said += &format!("--- {key}\n{}", taken("email", key, &values).await);
    }
    assert_snapshot!(said);
}

/// The From address may have a name, written in any of the ways that email has.
#[tokio::test]
async fn from_addresses() {
    let long = format!("{}@example.com", "x".repeat(243));
    let values = [
        "rollcall@example.com",
        " RollCall <rollcall@example.com> ",
        "<rollcall@example.com>",
        "RollCall<rollcall@example.com>",
        "Roll Call Server <rollcall@example.com>",
        "\"Roll, Call\" <rollcall@example.com>",
        "\"Roll \\\"Call\\\"\" <rollcall@example.com>",
        "Röll Cäll <rollcall@example.com>",
        "Roll. Call <rollcall@example.com>",
        "Roll-Call's 3D <rollcall@example.com>",
        "rollcall@example.com (RollCall)",
        "(RollCall) rollcall@example.com",
        "Roll (the server) Call <rollcall@example.com>",
        "roll.call+x@example.com",
        "röll@example.com",
        "rollcall@bücher.example",
        "a..b@example.com",
        "\"a b\"@example.com",
        "\"ab\"@example.com",
        "rollcall @ example.com",
        "rollcall@example.com.",
        "rollcall@example",
        "rollcall@[127.0.0.1]",
        "rollcall@example..com",
        "rollcall@@example.com",
        "a@b@example.com",
        "rollcall",
        "RollCall",
        "RollCall rollcall@example.com",
        "RollCall <rollcall@example.com",
        "RollCall rollcall@example.com>",
        "RollCall <rollcall@example.com> x",
        "RollCall <<rollcall@example.com>>",
        "RollCall <>",
        "<>",
        "a@example.com, b@example.com",
        "a@example.com; b@example.com",
        "Roll, Call <rollcall@example.com>",
        "Group: a@example.com;",
        "Roll: Call <rollcall@example.com>",
        "Roll [Call] <rollcall@example.com>",
        "Roll @ Call <rollcall@example.com>",
        "\"Roll Call <rollcall@example.com>",
        "Roll\" Call <rollcall@example.com>",
        "Roll (Call <rollcall@example.com>",
        "Roll) Call <rollcall@example.com>",
        "Roll\\ Call <rollcall@example.com>",
        "Roll\nCall <rollcall@example.com>",
        "Roll\r\nBcc: x@example.com\r\n <rollcall@example.com>",
        "<@relay.example.com:rollcall@example.com>",
        &long[..254],
        &long,
        "",
    ];
    assert_snapshot!(taken("email", "smtp_from", &values).await);
}

#[tokio::test]
async fn firebase_values() {
    let long = "a".repeat(101);
    let mut said = String::new();
    for (key, values) in [
        (
            "firebase_project_id",
            vec![
                "rollcall-12345",
                " rollcall ",
                "",
                "abcde",
                "Rollcall",
                "rollcall-",
                "1rollcall",
                &long[..31],
            ],
        ),
        (
            "firebase_app_id",
            vec![
                "1:1234:android:abcd",
                "",
                "2:1234:android:abcd",
                "1:1234:ios:abcd",
                "1:1234:android:ABCD",
                "app",
            ],
        ),
        (
            "firebase_api_key",
            vec![
                &long[..20],
                &long[..100],
                "",
                &long[..19],
                &long,
                "key with spaces, and more",
            ],
        ),
        (
            "firebase_sender_id",
            vec!["1234", "", "12ab", "123456789012345678901", "١٢"],
        ),
    ] {
        said += &format!(
            "--- {key}\n{}",
            taken("phone-notifications", key, &values).await
        );
    }
    assert_snapshot!(said);
}

/// The file that Firebase gives, with some things wrong with it.
#[tokio::test]
async fn a_firebase_key_must_be_a_service_account_s() {
    use openssl::ec::{EcGroup, EcKey};
    use openssl::nid::Nid;
    use openssl::pkey::PKey;
    use openssl::rsa::Rsa;
    use openssl::symm::Cipher;

    let text = |pem: Vec<u8>| String::from_utf8(pem).unwrap();
    let rsa = Rsa::generate(2048).unwrap();
    let pkey = PKey::from_rsa(rsa.clone()).unwrap();
    let curve = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    let elliptic = PKey::from_ec_key(EcKey::generate(&curve).unwrap()).unwrap();
    let whole = text(pkey.private_key_to_pem_pkcs8().unwrap());
    let locked = pkey.private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), b"secret");
    let file = |key: &str| json!({"type": "service_account", "client_email": "a@example.com", "private_key": key});
    let with = |name: &str, value: Value| {
        let mut file = file(&whole);
        file[name] = value;
        file.to_string()
    };
    let server = Server::start();

    let mut said = String::new();
    for (what, value) in [
        ("as it is", file(&whole).to_string()),
        ("spaces around it", format!("\n {}\n", file(&whole))),
        (
            "the older form",
            file(&text(rsa.private_key_to_pem().unwrap())).to_string(),
        ),
        (
            "text around the key",
            file(&format!("a key:\n{whole}\nthe end")).to_string(),
        ),
        (
            "Python's NaN in it",
            with("x", json!(1)).replace(":1}", ":NaN}"),
        ),
        (
            "two emails",
            with("client_email", json!(1)).replacen('{', "{\"client_email\":\"a\",", 1),
        ),
        ("nothing", String::new()),
        ("no JSON", "not-a-key-but-secret-text".to_owned()),
        ("a list", "[]".to_owned()),
        ("a number", "1".to_owned()),
        ("only the type", r#"{"type": "service_account"}"#.to_owned()),
        ("another type", with("type", json!("authorized_user"))),
        ("no type", with("type", json!(null))),
        ("no email", with("client_email", json!(""))),
        (
            "an email that is no text",
            with("client_email", json!(["a"])),
        ),
        ("a key that is no text", with("private_key", json!(1))),
        ("half a key", file(&whole[..800]).to_string()),
        (
            "a public key",
            file(&text(pkey.public_key_to_pem().unwrap())).to_string(),
        ),
        (
            "an elliptic key",
            file(&text(elliptic.private_key_to_pem_pkcs8().unwrap())).to_string(),
        ),
        (
            "a key with a password",
            file(&text(locked.unwrap())).to_string(),
        ),
        ("too long", with("x", json!("x".repeat(8192)))),
    ] {
        reset(&server, "phone-notifications", "firebase_service_account").await;
        let values = json!({"firebase_service_account": value});
        let answer = save(&server, "phone-notifications", values).await;
        assert!(!answer.text.contains("secret-text") && !answer.text.contains("PRIVATE"));
        let result = if answer.status == 200 {
            shown(&answer, "firebase_service_account")
        } else {
            answer.text
        };
        said += &format!("{what}: {result}\n");
    }
    assert_snapshot!(said);
    assert!(!server.program.log().contains("PRIVATE KEY"));
}

// --- The request -------------------------------------------------------------------------------

/// What is wrong with the request itself: a group, a key or a body that nobody means.
#[tokio::test]
async fn a_request_that_makes_no_sense_is_refused() {
    let server = Server::start();
    let many: Value = (0..33).map(|n| (n.to_string(), json!("x"))).collect();
    let mut said = String::new();
    for body in [
        json!({"values": null, "clear": null, "extra": 1}),
        json!({"values": [], "clear": {}}),
        json!({"values": "x", "clear": "x"}),
        json!({"values": {"smtp_host": null, "b": 1, "c": "x", "d": ["secret-text"]}}),
        json!({"clear": ["smtp_user", 1, null, ["x"]]}),
        json!({"values": many, "clear": vec!["x"; 33]}),
        json!({"values": {}, "clear": vec![1; 33]}),
        json!([]),
    ] {
        let answer = put(&server, "email", &body).await;
        assert_eq!(answer.status, 422);
        assert!(!answer.text.contains("secret-text"));
        let sent: String = body.to_string().chars().take(80).collect();
        said += &format!("{sent}\n    {}\n", answer.text);
    }
    let long = "x".repeat(65);
    for (method, path) in [
        (Method::GET, "nope"),
        (Method::PUT, "nope"),
        (Method::DELETE, "nope/smtp_host"),
        (Method::GET, "Email"),
        (Method::GET, "%65mail"),
        (Method::GET, "e%20mail"),
        (Method::DELETE, "email/tz"),
        (Method::DELETE, "email/nope"),
        (Method::DELETE, "email/status"),
        (Method::DELETE, "email/test"),
        (Method::DELETE, "email/smtp%5Fhost"),
        (Method::GET, &long),
        (Method::GET, &long[..64]),
        (Method::DELETE, &format!("{long}/{long}")),
        (Method::DELETE, &format!("email/{long}")),
        (Method::PUT, &long),
    ] {
        let request = server.request(method.clone(), &format!("/api/v1/settings/{path}"));
        // Nothing to save is fine, also for a group that isn't there.
        let body = if path == long {
            json!({"x": 1})
        } else {
            json!({})
        };
        let answer = send(request.bearer_auth(ADMIN_TOKEN).json(&body)).await;
        let text: String = answer.text.chars().take(300).collect();
        said += &format!("{method} {path}: {} {text}\n", answer.status);
    }
    assert_snapshot!(said);
}
