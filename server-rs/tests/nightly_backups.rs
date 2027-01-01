//! The nightly backups, and who is told when one fails. Each test here waits for a real 03:00, in
//! a time zone made for it where that comes in some seconds. What happens over several nights is
//! in backup_schedule.rs.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::json;
use sqlx::ConnectOptions;
use sqlx::sqlite::SqliteConnectOptions;
use support::fake_mail::FakeMail;
use support::fake_push::FakePush;
use support::phones::WebPushPhone;
use support::server::Server;
use support::waiting::wait_until;
use tempfile::TempDir;

/// How long after the time zone is made it is 03:00 there: longer than the server needs to start.
const SOON: i64 = 15;
/// Every user has an address, and Admins chose to be emailed about a failed backup. So did Dee,
/// whose account is disabled since, and Ned, who has no address.
const TOLD: &str = r#"
    INSERT INTO user (username, password_hash, role, password_changed_at, created_at, disabled_at)
    VALUES ('dee', 'none', 'admin', '2026-10-01 08:00:00', '2026-10-01 08:00:00',
            '2026-10-02 08:00:00'),
           ('ned', 'none', 'admin', '2026-10-01 08:00:00', '2026-10-01 08:00:00', NULL);
    UPDATE user SET email = username || '@example.com' WHERE username != 'ned';
    INSERT INTO notification_choice (user_id, kind, channel, "on")
    SELECT id, 'backup_failed', 'email', 1 FROM user"#;
/// Any zone that both the server and its tests know. Its file is replaced.
const ZONE: &str = "Pacific/Nauru";

/// A folder of time zones in which it is almost 03:00 in `ZONE`.
fn almost_three() -> TempDir {
    const DAY: i64 = 24 * 3600;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = now.as_secs().cast_signed();
    // How far its clocks are ahead of UTC: from -12 to 12 hours.
    let ahead = (3 * 3600 - SOON - now).rem_euclid(DAY);
    let ahead = if ahead > DAY / 2 { ahead - DAY } else { ahead };

    // RFC 9636: a zone that never changes, in the old form and the new, and then as a rule.
    let count = |number: u32| number.to_be_bytes();
    let counts = [0, 0, 0, 0, 1, 4].map(count).concat();
    let offset = i32::try_from(ahead).unwrap().to_be_bytes();
    let block = [
        b"TZif2".as_slice(),
        &[0; 15],
        &counts,
        &offset,
        &[0, 0],
        b"NOW\0",
    ]
    .concat();
    // The rule says how far UTC is ahead of it.
    let (sign, far) = (if ahead > 0 { "-" } else { "" }, ahead.abs());
    let (hours, minutes, seconds) = (far / 3600, far / 60 % 60, far % 60);
    let rule = format!("\nNOW{sign}{hours}:{minutes:02}:{seconds:02}\n");

    let zones = tempfile::tempdir().unwrap();
    let file = zones.path().join(ZONE);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, [&block, &block, rule.as_bytes()].concat()).unwrap();
    zones
}

/// Start the server again just before 03:00, and wait for that.
async fn at_night(server: Server, settings: &[(&str, &str)], backups: &Path) -> Server {
    let three = Instant::now() + Duration::from_secs(SOON.unsigned_abs());
    let zones = almost_three();
    let zones = zones.path().to_str().unwrap();
    let mut settings = settings.to_vec();
    settings.extend([
        ("TZ", ZONE),
        // Where the server looks for them, and where the Python server does.
        ("TZDIR", zones),
        ("PYTHONTZPATH", zones),
        ("BACKUP_DIR", backups.to_str().unwrap()),
    ]);
    let server = server.start_again(&settings);
    assert!(Instant::now() < three, "the server started too late");
    tokio::time::sleep_until(three.into()).await;
    server
}

fn names(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

/// A second backup, by the other process or a moment later, would be there by now.
async fn a_moment() {
    tokio::time::sleep(Duration::from_secs(3)).await;
}

#[tokio::test]
async fn a_backup_is_taken_at_three() {
    let mail = FakeMail::start();
    let server = Server::start();
    server.session("admin").await;
    server.sql(TOLD).await;
    let folder = tempfile::tempdir().unwrap();
    let old: Vec<String> = (10..24)
        .map(|day| format!("rollcall-202610{day}T030000Z.db"))
        .collect();
    for name in &old {
        fs::write(folder.path().join(name), "x").unwrap();
    }

    let _server = at_night(server, &mail.settings(), folder.path()).await;
    wait_until("the backup", || names(folder.path())[0] != old[0]).await;
    a_moment().await;

    // One more, and the oldest is gone. The settings key isn't there.
    let mut names = names(folder.path());
    let backup = names.pop().unwrap();
    assert_eq!(names, old[1..]);
    let name = Regex::new(r"^rollcall-\d{8}T\d{6}Z\.db$").unwrap();
    assert!(name.is_match(&backup), "{backup}");
    let backup = folder.path().join(backup);
    let mode = fs::metadata(&backup).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let users = "SELECT group_concat(username) FROM user";
    let options = SqliteConnectOptions::new().filename(&backup);
    let mut copy = options.connect().await.unwrap();
    let users: String = sqlx::query_scalar(users)
        .fetch_one(&mut copy)
        .await
        .unwrap();
    assert_eq!(users, "admin,dee,ned");
    assert!(mail.emails().is_empty());
}

/// Without a backup, the Admins who want to know are told why, once.
#[tokio::test]
async fn a_failed_backup_is_told_to_the_admins() {
    let (mail, push) = (FakeMail::start(), FakePush::start());
    let mut settings = mail.settings();
    settings.extend(push.settings());
    settings.push(("PUBLIC_URL", "https://rollcall.example.com"));
    let server = Server::start_with(&settings);
    for role in ["admin", "editor"] {
        server.session(role).await;
    }
    server.sql(TOLD).await;
    // On by default.
    let phone = WebPushPhone::new("pixel", &push);
    phone.register(&server, "admin").await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("backups");
    fs::write(&file, "a file where the folder should be").unwrap();

    let _server = at_night(server, &settings, &file).await;
    wait_until("the email", || !mail.emails().is_empty()).await;
    a_moment().await;

    let [email] = mail.wait_for().await;
    assert_eq!(email.to, ["admin@example.com"]);
    assert_eq!(email.subject(), "Backup failed");
    let why = format!(
        "Last night's backup failed: [Errno 17] File exists: '{}'.",
        file.display()
    );
    let link = "https://rollcall.example.com/settings";
    assert_eq!(
        email.text().replace('\r', ""),
        format!("{why}\n\nOpen Settings: {link}\n\nYou can change these on your Account page.\n")
    );
    let html = email.html();
    assert!(
        html.contains(&format!(r#"<a href="{link}">Open Settings</a>"#)),
        "{html}"
    );
    let [message] = push.wait_for().await;
    assert_eq!(
        phone.decrypt(&message),
        json!({
            "kind": "backup_failed",
            "title": "Backup failed",
            "text": why,
            "path": "/settings",
        })
    );
}
