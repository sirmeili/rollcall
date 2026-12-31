//! The emails that the server sends in the background: tried again when one fails, and what a
//! message with images is like. It runs in the test's own process, with a clock that the test
//! moves; the test email is in email.rs.

mod support;

use std::time::Duration as Wait;

use rollcall::mail::{Email, InlineImage};
use support::fake_mail::{FakeMail, Refuse};
use support::in_process::InProcess;
use support::waiting::wait_until;
use time::Duration;

const MINUTE: Duration = Duration::minutes(1);
/// Long enough for a try that should not be made to show.
const A_MOMENT: Wait = Wait::from_millis(200);

fn email(to: &str) -> Email {
    Email {
        to: to.to_owned(),
        subject: "Low stock".to_owned(),
        text: "One spool left.\n".to_owned(),
        html: "<p>One spool left.</p>".to_owned(),
        images: Vec::new(),
    }
}

async fn tried(mail: &FakeMail, times: usize) {
    wait_until("a try", || mail.attempts() >= times).await;
    assert_eq!(mail.attempts(), times);
}

#[tokio::test]
async fn a_failed_email_is_tried_again_after_1_4_and_10_minutes() {
    let mail = FakeMail::start();
    mail.refuse(Refuse::Email, 3);
    let app = InProcess::start_with(&mail.settings()).await;

    app.mail.send_later([email("a@example.com")]);

    for (tries, minutes) in [(1, 1), (2, 4), (3, 10)] {
        tried(&mail, tries).await;
        tokio::time::sleep(A_MOMENT).await;
        app.clock.pass(MINUTE * minutes - Duration::seconds(1));
        tokio::time::sleep(A_MOMENT).await;
        assert_eq!(mail.attempts(), tries, "too soon");
        app.clock.pass(Duration::seconds(1));
    }
    let [sent] = mail.wait_for().await;
    assert_eq!(sent.to, ["a@example.com"]);
}

#[tokio::test]
async fn it_is_dropped_after_four_tries_and_the_next_one_does_not_wait() {
    let mail = FakeMail::start();
    mail.refuse(Refuse::Recipient, 1);
    let app = InProcess::start_with(&mail.settings()).await;

    app.mail
        .send_later([email("a@example.com"), email("b@example.com")]);
    let [second] = mail.wait_for().await;
    assert_eq!(second.to, ["b@example.com"]);

    mail.refuse(Refuse::Recipient, 3);
    for (tries, minutes) in [(3, 1), (4, 4), (5, 10)] {
        tokio::time::sleep(A_MOMENT).await;
        app.clock.pass(MINUTE * minutes);
        tried(&mail, tries).await;
    }
    tokio::time::sleep(A_MOMENT).await;
    app.clock.pass(Duration::days(1));
    app.mail.send_later([email("c@example.com")]);
    let [_, third] = mail.wait_for().await;
    assert_eq!(third.to, ["c@example.com"]);
    assert_eq!(mail.attempts(), 6);
}

/// The settings are read for each email, so one that waits is sent with what is saved by then.
#[tokio::test]
async fn an_email_is_dropped_once_email_is_off() {
    let mail = FakeMail::start();
    mail.refuse(Refuse::Sender, 1);
    let app = InProcess::start_with(&mail.settings()).await;
    app.mail.send_later([email("a@example.com")]);
    tried(&mail, 1).await;
    tokio::time::sleep(A_MOMENT).await;
    let host = |value: &str| {
        format!(
            "INSERT OR REPLACE INTO setting (key, value, secret, updated_at)
             VALUES ('smtp_host', '{value}', 0, '2026-11-01 08:00:00.000000')"
        )
    };

    app.sql(&host("")).await;
    app.clock.pass(MINUTE);
    tokio::time::sleep(A_MOMENT).await;
    app.sql(&host("127.0.0.1")).await;
    app.clock.pass(Duration::days(1));
    app.mail.send_later([email("b@example.com")]);

    let [sent] = mail.wait_for().await;
    assert_eq!(sent.to, ["b@example.com"]);
}

#[tokio::test]
async fn stopping_finishes_the_email_that_is_being_sent() {
    let mail = FakeMail::start();
    let app = InProcess::start_with(&mail.settings()).await;
    mail.refuse(Refuse::Email, 1);
    app.mail
        .send_later([email("a@example.com"), email("b@example.com")]);
    wait_until("a try", || mail.attempts() >= 1).await;

    app.mail.stop().await;
    app.mail.send_later([email("c@example.com")]);
    app.clock.pass(Duration::days(1));
    tokio::time::sleep(A_MOMENT).await;

    assert!(mail.attempts() <= 2, "{}", mail.attempts());
    assert!(
        mail.emails()
            .iter()
            .all(|sent| sent.to != ["c@example.com"])
    );
}

#[tokio::test]
async fn a_message_has_its_images_inside_it() {
    let mail = FakeMail::start();
    let app = InProcess::start_with(&mail.settings()).await;
    let jpeg: Vec<u8> = (0..=255).cycle().take(5000).collect();
    let words = "Ünïcode 🔑 ".repeat(20);
    let text = format!("é\n.a line with a dot\n{}\n", "long ".repeat(400));
    let mut with_image = email("a@example.com");
    with_image.subject.clone_from(&words);
    with_image.text.clone_from(&text);
    with_image.html = r#"<p>é</p><img src="cid:photo-1">"#.to_owned();
    with_image.images = vec![InlineImage {
        id: "photo-1".to_owned(),
        jpeg: jpeg.clone(),
    }];

    app.mail.send_now(&with_image).await.unwrap();

    let [sent] = mail.wait_for().await;
    assert!(sent.raw.is_ascii());
    assert!(sent.raw.lines().all(|line| line.len() <= 998));
    let message = sent.message();
    assert_eq!(message.subject(), Some(words.trim_end()));
    let plain = message.body_text(0).unwrap().replace("\r\n", "\n");
    assert_eq!(plain.trim_end(), text.trim_end());
    let html = message.body_html(0).unwrap();
    assert_eq!(html.trim_end(), with_image.html);
    let image = message.attachments().next().unwrap();
    assert_eq!(image.content_id(), Some("photo-1"));
    assert!(image.is_content_type("image", "jpeg"));
    assert!(image.is_inline());
    assert_eq!(image.decoded(), jpeg);
}

/// Someone who may name a request can't add headers to the emails about it.
#[tokio::test]
async fn a_line_break_in_the_subject_is_refused() {
    let mail = FakeMail::start();
    let app = InProcess::start_with(&mail.settings()).await;
    let mut two_lines = email("a@example.com");
    two_lines.subject = "A lamp\r\nBcc: b@example.com".to_owned();

    let refused = app.mail.send_now(&two_lines).await.unwrap_err();

    assert_eq!(refused.to_string(), "The email couldn't be sent.");
    assert_eq!(mail.attempts(), 0);
}
