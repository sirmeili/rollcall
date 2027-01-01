//! Sending email, checked at the mail server that receives it: the test email, and what Settings
//! shows about the last ones.

mod support;

use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::fake_mail::{FakeMail, PASSWORD, REFUSAL, Refuse, SIGNED, Security, USER};
use support::program::ADMIN_TOKEN;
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

    let message = email.message();
    assert!(message.date().is_some());
    let id = message.message_id().unwrap();
    assert!(id.ends_with("@example.com"), "{id}");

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
#[case(Refuse::Silence, "The mail server closed the connection.")]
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

// --- The connection ----------------------------------------------------------------------------

/// The user's name and password are only sent once the connection is encrypted.
#[rstest]
#[case::starttls(Security::StartTls, true)]
#[case::tls(Security::Tls, true)]
#[case::none(Security::None, false)]
#[tokio::test]
async fn it_encrypts_the_connection_as_the_settings_say(
    #[case] security: Security,
    #[case] encrypted: bool,
) {
    let mail = FakeMail::start_with(security, "AUTH LOGIN PLAIN");
    let mut settings = mail.settings();
    settings.push(mail.trust());
    let server = Server::start_with(&settings);
    let boss = boss(&server).await;

    let answer = send_test_email(&server, &boss).await;

    assert_eq!(answer.json()["ok"], true, "{}", answer.text);
    let [email] = mail.wait_for().await;
    assert_eq!(email.encrypted, encrypted);
    assert_eq!(email.login, Some((USER.to_owned(), PASSWORD.to_owned())));
}

const TLS_FAILED: &str = "Couldn't make a secure connection to the mail server.";
const UNREACHABLE: &str = "Can't reach the mail server. Check the host and port.";

/// What can't be done in the way that the settings say isn't done in another way.
#[rstest]
#[case::an_untrusted_certificate(Security::Tls, &[], TLS_FAILED)]
#[case::an_untrusted_certificate_later(Security::StartTls, &[], TLS_FAILED)]
#[case::no_tls(Security::None, &[("SMTP_SECURITY", "tls")], TLS_FAILED)]
#[case::no_starttls(
    Security::None,
    &[("SMTP_SECURITY", "starttls")],
    "The mail server doesn't offer STARTTLS. Try tls or none."
)]
#[case::another_name_in_the_certificate(Security::Tls, &[("SMTP_HOST", "localhost")], TLS_FAILED)]
#[case::nobody_there(Security::None, &[("SMTP_PORT", "1")], UNREACHABLE)]
#[case::no_such_host(Security::None, &[("SMTP_HOST", "no-such-host.invalid")], UNREACHABLE)]
#[case::an_ip_address_in_brackets(Security::None, &[("SMTP_HOST", "[::1]")], UNREACHABLE)]
#[case::no_from(Security::None, &[("SMTP_FROM", "")], "No from address is set.")]
#[tokio::test]
async fn a_test_email_that_cannot_be_sent_says_why(
    #[case] security: Security,
    #[case] settings: &[(&str, &str)],
    #[case] message: &str,
) {
    let mail = FakeMail::start_with(security, "AUTH PLAIN");
    let mut all = mail.settings();
    if message == TLS_FAILED && !settings.is_empty() {
        all.push(mail.trust());
    }
    all.extend(settings);
    let server = Server::start_with(&all);
    let boss = boss(&server).await;

    let answer = send_test_email(&server, &boss).await;

    assert_eq!(answer.json(), json!({"ok": false, "message": message}));
    assert!(mail.emails().is_empty());
    let status = status(&server, &boss).await;
    assert_eq!(status["last_failure"]["message"], message);
    assert!(!server.program.log().contains(PASSWORD));
}

#[tokio::test]
async fn it_logs_in_in_a_way_that_the_mail_server_offers() {
    let mail = FakeMail::start_with(Security::None, "AUTH LOGIN");
    let server = Server::start_with(&mail.settings());
    let boss = boss(&server).await;

    send_test_email(&server, &boss).await;

    let [email] = mail.wait_for().await;
    assert_eq!(email.login, Some((USER.to_owned(), PASSWORD.to_owned())));
}

#[tokio::test]
async fn it_does_not_send_the_password_if_the_mail_server_need_not_see_it() {
    let mail = FakeMail::start_with(Security::None, "AUTH PLAIN LOGIN CRAM-MD5");
    let server = Server::start_with(&mail.settings());
    let boss = boss(&server).await;

    send_test_email(&server, &boss).await;

    let [email] = mail.wait_for().await;
    assert_eq!(email.login, Some((USER.to_owned(), SIGNED.to_owned())));
}

#[tokio::test]
async fn a_mail_server_without_logins_gets_none() {
    let mail = FakeMail::start_with(Security::None, "");
    let with_user = Server::start_with(&mail.settings());
    let admin = boss(&with_user).await;

    let refused = send_test_email(&with_user, &admin).await;

    let message = "The mail server doesn't accept a login on this connection.";
    assert_eq!(refused.json(), json!({"ok": false, "message": message}));

    let mut settings = mail.settings();
    settings.push(("SMTP_USER", ""));
    let without = Server::start_with(&settings);
    let admin = boss(&without).await;
    send_test_email(&without, &admin).await;

    let [email] = mail.wait_for().await;
    assert_eq!(email.login, None);
}

// --- Addresses ---------------------------------------------------------------------------------

/// Any address that Account takes is sent to as it is.
#[rstest]
#[case::two_dots("sam..b@example.com")]
#[case::an_underscore("sam@my_home.example.com")]
#[case::a_quote("o\u{27}sam+x@example.com")]
#[case::other_letters("jörg@bücher.example")]
#[tokio::test]
async fn it_sends_to_any_address_a_user_may_have(#[case] address: &str) {
    let mail = FakeMail::start();
    let mut settings = mail.settings();
    settings.push(("SMTP_FROM", "\"Röll, Call\" <roll@example.com>"));
    let server = Server::start_with(&settings);
    let boss = boss(&server).await;
    let change = server.write(reqwest::Method::PATCH, "/api/v1/auth/me", &boss);
    let changed = send(change.json(&json!({"email": address}))).await;
    assert_eq!(changed.status, 200, "{}", changed.text);

    let answer = send_test_email(&server, &boss).await;

    let message = format!("Sent a test email to {address}.");
    assert_eq!(answer.json(), json!({"ok": true, "message": message}));
    let [email] = mail.wait_for().await;
    assert_eq!(email.to, [address]);
    assert!(
        email.raw.contains(&format!("To: {address}\r\n")),
        "{}",
        email.raw
    );
    assert_eq!(email.from, "roll@example.com");
    let message = email.message();
    let from = message.from().unwrap().first().unwrap();
    assert_eq!(from.name(), Some("Röll, Call"));
    assert_eq!(from.address(), Some("roll@example.com"));
}

// --- Who may, and how often --------------------------------------------------------------------

#[tokio::test]
async fn nothing_is_sent_without_a_host_or_an_address() {
    let server = Server::start();
    let session = server.session("admin").await;

    let no_address = send_test_email(&server, &session).await;
    server
        .sql("UPDATE user SET email = 'boss@example.com'")
        .await;
    let off = send_test_email(&server, &session).await;

    let message = "Add your email address on Account first.";
    assert_eq!(no_address.json(), json!({"ok": false, "message": message}));
    let message = "Email is off: no SMTP host is set.";
    assert_eq!(off.json(), json!({"ok": false, "message": message}));
    let request = server.get(STATUS).header("Cookie", cookie(&session));
    let off = r#"{"on":false,"last_success":null,"last_failure":null}"#;
    assert_eq!(send(request).await.text, off);
}

/// A token has no address to send to.
#[tokio::test]
async fn only_a_signed_in_admin_sends_a_test_email() {
    let mail = FakeMail::start();
    let server = Server::start_with(&mail.settings());
    let machine = server.machine_token("admin").await;

    for token in [ADMIN_TOKEN, &machine] {
        let request = server.request(reqwest::Method::POST, TEST);
        let answer = send(request.bearer_auth(token)).await;
        assert_eq!(answer.status, 403);
        let detail = r#"{"detail":"only a signed-in Admin can send a test email"}"#;
        assert_eq!(answer.text, detail);
    }
    assert_eq!(mail.attempts(), 0);
}

/// A failed one counts too. One that never got as far as sending doesn't.
#[tokio::test]
async fn a_second_test_email_must_wait() {
    let mail = FakeMail::start();
    mail.refuse(Refuse::Login, 1);
    let server = Server::start_with(&mail.settings());
    let nobody = server.session("admin").await;
    send_test_email(&server, &nobody).await;
    server
        .sql("UPDATE user SET email = 'boss@example.com'")
        .await;

    let first = send_test_email(&server, &nobody).await;
    let second = send_test_email(&server, &nobody).await;

    assert_eq!(first.json()["ok"], false);
    assert_eq!(second.status, 429);
    let detail = r#"{"detail":"Wait a few seconds before sending another test email."}"#;
    assert_eq!(second.text, detail);
    assert_eq!(mail.attempts(), 1);
}
