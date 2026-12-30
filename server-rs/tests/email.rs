//! Sending email, checked at the mail server that receives it: the test email.

mod support;

use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::fake_mail::{FakeMail, PASSWORD, REFUSAL, Refuse, USER};
use support::server::Server;

const TEST: &str = "/api/v1/settings/email/test";
const STATUS: &str = "/api/v1/settings/email/status";

/// A signed-in Admin with an email address.
async fn boss(server: &Server) -> String {
    let session = server.session("admin").await;
    server
        .sql("UPDATE user SET email = 'boss@example.com' WHERE username = 'admin'")
        .await;
    session
}

async fn send_test_email(server: &Server, session: &str) -> Answer {
    let request = server
        .request(reqwest::Method::POST, TEST)
        .header("Cookie", cookie(session))
        .header("X-Requested-With", "rollcall");
    send(request).await
}

async fn status(server: &Server, session: &str) -> Value {
    let request = server.get(STATUS).header("Cookie", cookie(session));
    send(request).await.json()
}

#[tokio::test]
async fn a_test_email_goes_to_the_signed_in_admin() {
    let mail = FakeMail::start();
    let server = Server::start_with(&mail.settings());
    let boss = boss(&server).await;

    let answer = send_test_email(&server, &boss).await;

    assert_eq!(answer.status, 200);
    assert_eq!(
        answer.json(),
        json!({"ok": true, "message": "Sent a test email to boss@example.com."})
    );
    let [email] = mail.wait_for().await;
    assert_eq!(email.from, "rollcall@example.com");
    assert_eq!(email.to, ["boss@example.com"]);
    assert_eq!(email.login, Some((USER.to_owned(), PASSWORD.to_owned())));
    assert!(
        email
            .raw
            .contains("From: RollCall <rollcall@example.com>\r\n")
    );
    assert!(email.raw.contains("To: boss@example.com\r\n"));
    assert_eq!(email.subject(), "RollCall test email");
    let sentence = "This is a test email from RollCall. Email is set up and working.";
    assert_eq!(email.text().trim_end(), sentence);
    assert!(email.html().contains(&format!("<p>{sentence}</p>")));

    let status = status(&server, &boss).await;
    assert_eq!(status["on"], true);
    assert!(status["last_success"].is_string(), "{status}");
    assert_eq!(status["last_failure"], Value::Null);
    assert!(!server.program.log().contains(PASSWORD));
}

#[rstest]
#[case(Refuse::Login, "The mail server refused the user name or password.")]
#[case(Refuse::Sender, "The mail server refused the from address.")]
#[case(Refuse::Recipient, "The mail server refused the recipient's address.")]
#[case(Refuse::Email, "The mail server answered with an error (554).")]
#[case(Refuse::HangUp, "The mail server closed the connection.")]
#[tokio::test]
async fn a_test_email_that_is_refused_says_why(#[case] refuse: Refuse, #[case] message: &str) {
    let mail = FakeMail::start();
    mail.refuse(refuse, 1);
    let server = Server::start_with(&mail.settings());
    let boss = boss(&server).await;

    let answer = send_test_email(&server, &boss).await;

    assert_eq!(answer.status, 200);
    assert_eq!(answer.json(), json!({"ok": false, "message": message}));
    // It waits for the one result: no retries.
    assert_eq!(mail.attempts(), 1);
    assert!(mail.emails().is_empty());

    let status = status(&server, &boss).await;
    assert_eq!(status["last_success"], Value::Null);
    assert_eq!(status["last_failure"]["message"], message);
    let log = server.program.log();
    assert!(!log.contains(PASSWORD) && !log.contains(REFUSAL), "{log}");
}
