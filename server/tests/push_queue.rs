//! The phone notifications that the server sends in the background: tried again when one fails,
//! and what that does to a phone's registration. It runs in the test's own process, with a
//! clock that the test moves; the test notification is in phone_notifications.rs.

mod support;

use std::time::Duration as Wait;

use insta::assert_snapshot;
use rollcall::push::{Outcome, PhoneNotification, Push};
use serde_json::Value;
use support::callers::new_user;
use support::fake_push::{FakePush, Reply};
use support::in_process::InProcess;
use support::phones::{FcmPhone, WebPushPhone};
use support::service_account::ServiceAccount;
use support::waiting::wait_until;
use time::Duration;

const MINUTE: Duration = Duration::minutes(1);
/// Long enough for a try that should not be made to show.
const A_MOMENT: Wait = Wait::from_millis(200);
const HISTORY: &str = "SELECT failures || ' ' || coalesce(failing_since, '-') || ' ' ||
                              coalesce(last_success_at, '-') FROM push_endpoint";

fn news(text: &str) -> PhoneNotification {
    PhoneNotification {
        kind: "low_stock".to_owned(),
        title: "Low stock".to_owned(),
        text: text.to_owned(),
        path: "/shopping-list".to_owned(),
        photo: None,
    }
}

fn push(phone: &str, text: &str) -> Push {
    Push {
        phone: phone.to_owned(),
        payload: news(text).payload(),
    }
}

/// A server with a user named alice, whose phones `ids` are registered for Web Push.
async fn with_phones<const COUNT: usize>(
    service: &FakePush,
    ids: [&str; COUNT],
) -> (InProcess, [WebPushPhone; COUNT]) {
    let app = InProcess::start().await;
    app.sql(&new_user("alice", "viewer")).await;
    let phones = ids.map(|id| WebPushPhone::new(id, service));
    for phone in &phones {
        app.sql(&phone.registration("alice")).await;
    }
    (app, phones)
}

async fn tried(service: &FakePush, times: usize) {
    wait_until("a try", || service.attempts() >= times).await;
    // What the server does after the answer.
    tokio::time::sleep(A_MOMENT).await;
    assert_eq!(service.attempts(), times);
}

fn read(payload: &str) -> Value {
    serde_json::from_str(payload).unwrap()
}

#[tokio::test]
async fn one_that_fails_is_tried_again_after_1_4_and_10_minutes() {
    let service = FakePush::start();
    service.reply(&[Reply::Status(500), Reply::Status(429), Reply::Status(503)]);
    let (app, [phone]) = with_phones(&service, ["pixel"]).await;
    app.sql("UPDATE push_endpoint SET failures = 2, failing_since = registered_at")
        .await;

    app.push.send_later([push("pixel", "One spool left.")]);

    for (tries, minutes) in [(1, 1), (2, 4), (3, 10)] {
        tried(&service, tries).await;
        app.clock.pass(MINUTE * minutes - Duration::seconds(1));
        tokio::time::sleep(A_MOMENT).await;
        assert_eq!(service.attempts(), tries, "too soon");
        app.clock.pass(Duration::seconds(1));
    }
    tried(&service, 4).await;
    let [message] = service.wait_for().await;
    assert_eq!(phone.decrypt(&message)["text"], "One spool left.");
    // The success ends the failures.
    let history = app.value(HISTORY).await;
    assert_eq!(history.as_deref(), Some("0 - 2026-11-01 09:15:00.000000"));
}

#[tokio::test]
async fn it_is_given_up_after_four_tries_and_the_next_one_does_not_wait() {
    let service = FakePush::start();
    service.reply(&[Reply::Status(500)]);
    let (app, [_, second]) = with_phones(&service, ["pixel", "tablet"]).await;

    app.push
        .send_later([push("pixel", "first"), push("tablet", "second")]);
    let [message] = service.wait_for().await;
    assert_eq!(second.decrypt(&message)["text"], "second");

    service.reply(&[Reply::Status(500); 3]);
    for (tries, minutes) in [(3, 1), (4, 4), (5, 10)] {
        tokio::time::sleep(A_MOMENT).await;
        app.clock.pass(MINUTE * minutes);
        tried(&service, tries).await;
    }
    app.clock.pass(Duration::days(1));
    tried(&service, 5).await;
    let of_pixel = format!("{HISTORY} WHERE device_id = 'pixel'");
    let history = app.value(&of_pixel).await;
    assert_eq!(history.as_deref(), Some("1 2026-11-01 09:15:00.000000 -"));

    // The next failure is counted, but the phone fails since the first.
    service.reply(&[Reply::Status(400)]);
    app.push.send_later([push("pixel", "third")]);
    tried(&service, 6).await;
    let history = app.value(&of_pixel).await;
    assert_eq!(history.as_deref(), Some("2 2026-11-01 09:15:00.000000 -"));
}

/// Another answer than those above won't change, so it isn't tried again. A redirect isn't
/// followed: a message goes only where the phone said.
#[tokio::test]
async fn one_that_is_refused_is_given_up_at_once() {
    for status in [302, 400, 403, 413] {
        let service = FakePush::start();
        service.reply(&[Reply::Status(status)]);
        let (app, _) = with_phones(&service, ["pixel"]).await;

        app.push.send_later([push("pixel", "first")]);

        tried(&service, 1).await;
        let history = app.value(HISTORY).await;
        assert_eq!(history.as_deref(), Some("1 2026-11-01 09:00:00.000000 -"));
        app.clock.pass(Duration::days(1));
        tried(&service, 1).await;
    }
}

#[tokio::test]
async fn a_phone_that_is_gone_is_forgotten() {
    let service = FakePush::start();
    service.reply(&[Reply::Status(410)]);
    let (app, _) = with_phones(&service, ["pixel"]).await;

    app.push
        .send_later([push("pixel", "first"), push("pixel", "second")]);

    tried(&service, 1).await;
    let left = "SELECT group_concat(device_id) FROM push_endpoint";
    assert_eq!(app.value(left).await, None);
}

/// It is looked at when a message is sent, not when it is put in the list.
#[tokio::test]
async fn only_a_user_s_phone_that_may_get_them_does() {
    let service = FakePush::start();
    let (app, _) = with_phones(&service, ["pixel"]).await;

    // Each begins before the last one ends, as the server may look between the two statements.
    for change in [
        "UPDATE device SET revoked_at = created_at",
        "UPDATE user SET disabled_at = created_at; UPDATE device SET revoked_at = NULL",
        "UPDATE device SET user_id = NULL; UPDATE user SET disabled_at = NULL",
        "DELETE FROM push_endpoint",
    ] {
        app.sql(change).await;
        app.push.send_later([push("pixel", "first")]);
        let outcome = app.push.send_now(&push("pixel", "first")).await;
        assert!(matches!(outcome, Outcome::NotRegistered), "{change}");
    }

    tokio::time::sleep(A_MOMENT).await;
    assert_eq!(service.attempts(), 0);
}

/// Nothing listens there, or it is no address, or the phone's key isn't on the curve.
#[tokio::test]
async fn a_registration_that_can_t_work_is_a_failure() {
    let service = FakePush::start();
    let (app, _) = with_phones(&service, ["pixel"]).await;
    let not_sent = "The phone notification couldn't be sent.";

    for (column, value, expected) in [
        (
            "endpoint",
            "http://127.0.0.1:1/up",
            "The push service couldn't be reached.",
        ),
        ("endpoint", "https:// ", not_sent),
        ("p256dh", &format!("B{}", "A".repeat(86)), not_sent),
    ] {
        app.sql(&format!("UPDATE push_endpoint SET {column} = '{value}'"))
            .await;
        match app.push.send_now(&push("pixel", "first")).await {
            Outcome::Failed(why) => assert_eq!(why, expected, "{value}"),
            _ => panic!("{value}"),
        }
    }
    assert_eq!(service.attempts(), 0);
}

#[tokio::test]
async fn stopping_finishes_the_one_that_is_being_sent() {
    let service = FakePush::start();
    service.reply(&[Reply::Status(500)]);
    let (app, _) = with_phones(&service, ["pixel"]).await;
    app.push.send_later([push("pixel", "first")]);
    tried(&service, 1).await;

    app.push.stop().await;
    app.push.send_later([push("pixel", "second")]);
    app.clock.pass(Duration::days(1));
    tokio::time::sleep(A_MOMENT).await;

    assert_eq!(service.attempts(), 1);
}

// --- FCM's access token ------------------------------------------------------------------------

#[tokio::test]
async fn an_access_token_is_kept_until_5_minutes_before_it_ends() {
    let service = FakePush::start();
    let account = ServiceAccount::new();
    let settings = [service.settings(), account.settings()].concat();
    let app = InProcess::start_with(&settings).await;
    app.sql(&new_user("alice", "viewer")).await;
    let phone = FcmPhone::new("pixel");
    app.sql(&phone.registration("alice")).await;
    let send = async || {
        let outcome = app.push.send_now(&push("pixel", "first")).await;
        assert!(matches!(outcome, Outcome::Sent));
        service.token_requests()
    };

    assert_eq!(send().await, 1);
    app.clock.pass(MINUTE * 55 - Duration::seconds(1));
    assert_eq!(send().await, 1);
    app.clock.pass(Duration::seconds(1));
    assert_eq!(send().await, 2);
    let used = service.messages();
    let used = used.iter().map(|message| message.header("Authorization"));
    let used: Vec<&str> = used.collect();
    let [first, second] = ["Bearer fake-access-token-1", "Bearer fake-access-token-2"];
    assert_eq!(used, [first, first, second]);
}

/// FCM refuses a token when Google ended it early. The next try has a new one.
#[tokio::test]
async fn an_access_token_that_fcm_refuses_is_not_used_again() {
    let service = FakePush::start();
    service.reply(&[Reply::Status(401)]);
    let account = ServiceAccount::new();
    let settings = [service.settings(), account.settings()].concat();
    let app = InProcess::start_with(&settings).await;
    app.sql(&new_user("alice", "viewer")).await;
    app.sql(&FcmPhone::new("pixel").registration("alice")).await;

    app.push.send_later([push("pixel", "first")]);
    tried(&service, 1).await;
    app.clock.pass(MINUTE);

    let [message] = service.wait_for().await;
    let token = message.header("Authorization");
    assert_eq!(token, "Bearer fake-access-token-2");
}

/// A Web Push service that answers 401 won't change its mind.
#[tokio::test]
async fn only_fcm_s_401_is_tried_again() {
    let service = FakePush::start();
    service.reply(&[Reply::Status(401)]);
    let (app, _) = with_phones(&service, ["pixel"]).await;

    let outcome = app.push.send_now(&push("pixel", "first")).await;

    assert!(matches!(outcome, Outcome::Refused(why) if why == "The push service answered 401."));
}

/// Another service account's token wouldn't do.
#[tokio::test]
async fn another_service_account_gets_its_own_access_token() {
    let service = FakePush::start();
    let (first, second) = (ServiceAccount::new(), ServiceAccount::new());
    let settings = [service.settings(), first.settings()].concat();
    let app = InProcess::start_with(&settings).await;
    app.sql(&new_user("alice", "viewer")).await;
    app.sql(&FcmPhone::new("pixel").registration("alice")).await;
    app.push.send_now(&push("pixel", "first")).await;

    let file = second.file.replace('\'', "''");
    app.sql(&format!(
        "INSERT INTO setting (key, value, secret, updated_at)
         VALUES ('firebase_service_account', '{file}', 0, '2026-11-01 08:00:00.000000')"
    ))
    .await;
    app.push.send_now(&push("pixel", "second")).await;

    let assertions = service.assertions();
    assert_eq!(assertions.len(), 2);
    first.claims(&assertions[0]);
    second.claims(&assertions[1]);
}

// --- Registrations that stopped working --------------------------------------------------------

/// SQL for the phone `id` of alice, with these times. One that fails missed something since.
fn registered(id: &str, at: &str, success: Option<&str>, fails: bool) -> String {
    let time = |time: &str| format!("'{time} 09:00:00.000000'");
    let success = success.map_or("NULL".to_owned(), time);
    let failing = if fails { time(at) } else { "NULL".to_owned() };
    format!(
        "INSERT INTO device (id, name, token_hash, created_at, user_id)
         VALUES ('{id}', 'Pixel 9', '{id}', {at}, 1);
         INSERT INTO push_endpoint
             (device_id, route, endpoint, registered_at, last_success_at, failures, failing_since)
         VALUES ('{id}', 'fcm', 'a', {at}, {success}, 0, {failing});",
        at = time(at),
    )
}

/// The server has looked this often for registrations to drop: after each time it waits for the
/// next. The first is when it starts.
async fn looked(app: &InProcess, times: usize) {
    wait_until("a look", || app.clock.waits() >= times).await;
    assert_eq!(app.clock.waits(), times);
}

/// The test's clock starts at 09:00 on November 1st, and the server looks every hour.
#[tokio::test]
async fn a_phone_that_fails_for_30_days_is_forgotten() {
    let app = InProcess::start().await;
    looked(&app, 1).await;
    app.sql(&new_user("alice", "viewer")).await;
    let long_ago = "2026-01-01";
    for phone in [
        registered("quiet", long_ago, None, false),
        registered("quiet-since", long_ago, Some("2026-02-01"), false),
        registered("worked-30-days-ago", long_ago, Some("2026-10-02"), true),
        registered("worked-29-days-ago", long_ago, Some("2026-10-03"), true),
        registered("30-days-old", "2026-10-02", None, true),
        registered("29-days-old", "2026-10-03", None, true),
    ] {
        app.sql(&phone).await;
    }
    let left = async || {
        app.value("SELECT group_concat(device_id, ' ' ORDER BY device_id) FROM push_endpoint")
            .await
            .unwrap()
    };
    let all = "29-days-old 30-days-old quiet quiet-since worked-29-days-ago worked-30-days-ago";
    app.clock.pass(MINUTE * 59);
    tokio::time::sleep(A_MOMENT).await;
    assert_eq!(left().await, all);

    app.clock.pass(MINUTE);
    looked(&app, 2).await;
    assert_eq!(
        left().await,
        "29-days-old quiet quiet-since worked-29-days-ago"
    );
    app.clock.pass(Duration::days(1));
    looked(&app, 3).await;
    assert_eq!(left().await, "quiet quiet-since");
}

/// Something wrong with the database doesn't end the looking.
#[tokio::test]
async fn it_looks_again_after_a_failure() {
    let app = InProcess::start().await;
    looked(&app, 1).await;
    app.sql(&new_user("alice", "viewer")).await;
    app.sql(&registered("pixel", "2026-01-01", None, true))
        .await;
    app.sql("ALTER TABLE push_endpoint RENAME TO elsewhere")
        .await;
    app.clock.pass(MINUTE * 60);
    looked(&app, 2).await;
    app.sql("ALTER TABLE elsewhere RENAME TO push_endpoint")
        .await;
    let left = "SELECT group_concat(device_id) FROM push_endpoint";
    assert_eq!(app.value(left).await.as_deref(), Some("pixel"));

    app.clock.pass(MINUTE * 60);
    looked(&app, 3).await;

    assert_eq!(app.value(left).await, None);
}

// --- What one says -----------------------------------------------------------------------------

#[test]
fn a_photo_is_named_only_if_there_is_one() {
    let mut with_photo = news("Größe \"M\" 黒 🔑\n</b>");
    with_photo.photo = Some("/api/v1/requests/7/photos/a".to_owned());

    let [with, without] = [with_photo, news("")].map(PhoneNotification::payload);
    assert_snapshot!(format!("{with}\n{without}"));
}

/// The text is cut, and only then the title. The snapshot was made by Python's
/// `phone_payload`: the size in bytes, and what is left of both.
#[test]
fn a_long_one_is_cut_to_fit() {
    let mut said = String::new();
    for (title, text) in [
        ("Title".to_owned(), "a".repeat(5000)),
        ("Title".to_owned(), "é黒🔑".repeat(500)),
        ("Title".to_owned(), "\"\n".repeat(2000)),
        ("t".repeat(5000), "Text".to_owned()),
        ("黒".repeat(1200), "🔑".repeat(1200)),
        ("t".repeat(3010), String::new()),
        ("t".repeat(3000), "Text".to_owned()),
    ] {
        let mut long = news(&text);
        long.title = title;
        let payload = long.payload();
        let read = read(&payload);
        let part = |name: &str| {
            let text = read[name].as_str().unwrap();
            let end: String = text.chars().rev().take(3).collect();
            format!("{name} {} {:?}", text.chars().count(), end)
        };
        said += &format!("{} {}, {}\n", payload.len(), part("title"), part("text"));
    }
    assert_snapshot!(said);
}
