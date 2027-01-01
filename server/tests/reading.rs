//! Who may read, and what a caller is told otherwise (ADR-0006, ADR-0026). The spool list
//! stands for every route that a Viewer may read.

mod support;

use insta::assert_snapshot;
use reqwest::RequestBuilder;
use rstest::rstest;
use support::answer::{Answer, send};
use support::callers::{cookie, hash, time_from_now};
use support::server::Server;

const SPOOLS: &str = "/api/v1/spools";
const ADMIN_TOKEN: &str = "an-admin-token";
/// Without FORWARDED_ALLOW_IPS, a proxy on this machine is believed, so a test can say with this
/// header where the client is.
const FORWARDED: &str = "X-Forwarded-For";
const OUTSIDE: &str = "203.0.113.7";

/// Ask for the list with an Authorization header, sent as it is.
fn authorized(server: &Server, value: &str) -> RequestBuilder {
    server.get(SPOOLS).header("Authorization", value.as_bytes())
}

async fn with_token(server: &Server, token: &str) -> Answer {
    send(authorized(server, &format!("Bearer {token}"))).await
}

async fn with_session(server: &Server, session: &str) -> Answer {
    send(server.get(SPOOLS).header("Cookie", cookie(session))).await
}

// --- Tokens ------------------------------------------------------------------------------------

#[tokio::test]
async fn a_token_of_any_role_reads() {
    let server = Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]);
    for role in ["viewer", "editor", "admin"] {
        server.machine_token(role).await;
    }
    // Made before the rename to RollCall.
    server.store_machine_token("ftm_old", "viewer").await;

    for token in [
        "rcm_viewer-token",
        "rcm_editor-token",
        "rcm_admin-token",
        "ftm_old",
    ] {
        assert_eq!(with_token(&server, token).await.status, 200, "{token}");
    }
    assert_eq!(with_token(&server, ADMIN_TOKEN).await.status, 200);
    let spaced = authorized(&server, "bEARER   rcm_viewer-token ");
    assert_eq!(send(spaced).await.status, 200);
}

#[tokio::test]
async fn a_scanner_is_told_that_it_may_not_read() {
    let server = Server::start();
    server.store_device_token("rcd_new").await;
    server.store_device_token("ftd_old").await;

    let refused = with_token(&server, "rcd_new").await;

    assert_snapshot!(refused.summary());
    let old = with_token(&server, "ftd_old").await;
    assert_eq!(old.summary(), refused.summary());
}

/// Every one of these gets the same answer, so none tells which tokens exist.
#[tokio::test]
async fn a_token_that_is_not_accepted_is_like_no_token() {
    let server = Server::start();
    server.machine_token("viewer").await;
    server.store_machine_token("rcm_revoked", "admin").await;
    server.store_device_token("rcd_revoked").await;
    server.store_device_token("rcd_of-a-disabled-user").await;
    // A token of one kind stored as the other, or with an unknown prefix.
    server.store_device_token("rcm_a-device").await;
    server.store_machine_token("rcd_a-machine", "admin").await;
    server.store_machine_token("rcx_unknown", "admin").await;
    server.store_machine_token("RCM_capitals", "admin").await;
    let now = time_from_now("+0 days");
    server
        .sql(&format!(
            "UPDATE machine_token SET revoked_at = {now} WHERE name = 'rcm_revoked';
             UPDATE device SET revoked_at = {now} WHERE id = 'rcd_revoked';
             INSERT INTO user
                 (id, username, password_hash, role, disabled_at, password_changed_at, created_at)
             VALUES (50, 'gone', 'none', 'admin', {now}, {now}, {now});
             UPDATE device SET user_id = 50 WHERE id = 'rcd_of-a-disabled-user'"
        ))
        .await;

    let none = send(server.get(SPOOLS)).await;

    assert_snapshot!(none.summary());
    for value in [
        "Bearer rcm_revoked",
        "Bearer rcd_revoked",
        "Bearer rcd_of-a-disabled-user",
        "Bearer rcm_a-device",
        "Bearer rcd_a-machine",
        "Bearer rcx_unknown",
        "Bearer RCM_capitals",
        "Bearer rcm_unknown",
        "Bearer rcm_viewer-toke",
        "Bearer rcm_viewer-token rcm_viewer-token",
        "Bearer rcm_",
        "Bearer é",
        // Not a bearer token at all.
        "Bearer",
        "Bearer ",
        "Basic rcm_viewer-token",
        "rcm_viewer-token",
        "",
    ] {
        let answer = send(authorized(&server, value)).await;
        assert_eq!(answer.summary(), none.summary(), "{value:?}");
    }
}

#[rstest]
#[case::not_set(&[])]
#[case::empty(&[("ADMIN_TOKEN", "")])]
#[tokio::test]
async fn without_an_admin_token_none_is_accepted(#[case] settings: &[(&str, &str)]) {
    let server = Server::start_with(settings);

    for value in ["Bearer ", "Bearer admin", "Bearer None"] {
        assert_eq!(
            send(authorized(&server, value)).await.status,
            401,
            "{value:?}"
        );
    }
}

#[tokio::test]
async fn a_token_s_last_use_is_saved_once_a_minute() {
    let server = Server::start();
    let token = server.machine_token("viewer").await;
    let age = "SELECT CAST((julianday('now') - julianday(last_used_at)) * 86400 AS INTEGER)
               FROM machine_token";
    let last_used = "SELECT last_used_at FROM machine_token";

    with_token(&server, &token).await;
    let first = server.value(last_used).await.unwrap();
    assert_eq!(server.value(age).await.as_deref(), Some("0"));
    // As Python stores it, which sorts as text.
    assert_eq!(first.len(), "2026-11-01 08:00:00.000000".len(), "{first}");
    with_token(&server, &token).await;
    assert_eq!(server.value(last_used).await.unwrap(), first);

    for (ago, saved) in [("-55 seconds", false), ("-61 seconds", true)] {
        let used = time_from_now(ago);
        server
            .sql(&format!("UPDATE machine_token SET last_used_at = {used}"))
            .await;
        with_token(&server, &token).await;
        let age: i64 = server.value(age).await.unwrap().parse().unwrap();
        assert_eq!(age < 50, saved, "{ago}: used {age} s ago");
    }
}

// --- Where the client is -----------------------------------------------------------------------

#[tokio::test]
async fn a_token_is_refused_from_outside_the_lan() {
    let server = Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]);
    let token = server.machine_token("admin").await;
    let session = server.session("viewer").await;

    let refused =
        send(authorized(&server, &format!("Bearer {token}")).header(FORWARDED, OUTSIDE)).await;

    assert_snapshot!(refused.summary());
    // Whatever the token: its answer doesn't tell whether it is a good one.
    for token in [ADMIN_TOKEN, "rcm_unknown"] {
        let request = authorized(&server, &format!("Bearer {token}"));
        let answer = send(request.header(FORWARDED, OUTSIDE)).await;
        assert_eq!(answer.summary(), refused.summary(), "{token}");
    }
    // A signed-in user reads from anywhere, unless they also send a token.
    let from_outside = server.get(SPOOLS).header(FORWARDED, OUTSIDE);
    let signed_in = from_outside.header("Cookie", cookie(&session));
    let both = signed_in.try_clone().unwrap().bearer_auth(&token);
    assert_eq!(send(signed_in).await.status, 200);
    assert_eq!(send(both).await.status, 403);
}

/// The test's own address, 127.0.0.1, is the proxy, and 10.0.0.0/8 is the LAN.
#[rstest]
#[case::not_set(None, &[
    ("10.0.0.1", 200),
    ("10.0.0.1, 203.0.113.7", 403),
    ("203.0.113.7, 10.0.0.1", 200),
    ("127.0.0.1, 10.0.0.1, 127.0.0.1", 200),
    ("10.0.0.1:4711", 200),
    ("[10.0.0.1]:4711", 200),
    ("10.0.0.1, junk", 403),
    ("::ffff:10.0.0.1", 403),
    ("127.0.0.1", 403),
    ("", 403),
])]
#[case::a_chain_of_proxies(Some("127.0.0.1, 192.168.1.0/24"), &[
    ("10.0.0.1", 200),
    ("10.0.0.1, 192.168.1.5", 200),
    ("10.0.0.1, 203.0.113.7, 192.168.1.5", 403),
    ("10.0.0.1, 192.168.2.5", 403),
    ("192.168.1.5, 192.168.1.6", 403),
])]
// uvicorn takes only a network's own address before the slash, and RollCall any address in it.
#[case::an_address_inside_a_network(Some("127.0.0.1/8"), &[
    ("10.0.0.1", 200),
    ("10.0.0.1, 203.0.113.7", 403),
    ("10.0.0.1:4711", 403),
])]
#[case::no_proxy(Some(""), &[("10.0.0.1", 403), ("", 403)])]
#[case::another_proxy(Some("192.168.1.5"), &[("10.0.0.1", 403)])]
#[tokio::test]
async fn a_proxy_s_word_for_the_client_s_address_counts(
    #[case] proxies: Option<&str>,
    #[case] clients: &[(&str, u16)],
) {
    let mut settings = vec![("TRUSTED_NETWORKS", "10.0.0.0/8")];
    settings.extend(proxies.map(|proxies| ("FORWARDED_ALLOW_IPS", proxies)));
    let server = Server::start_with(&settings);
    let token = server.machine_token("viewer").await;

    for (forwarded, status) in clients {
        let request = server.get(SPOOLS).bearer_auth(&token);
        let answer = send(request.header(FORWARDED, *forwarded)).await;
        assert_eq!(answer.status, *status, "{forwarded:?}");
    }
    // A client can't name itself, as the program once named it to the Python server.
    let request = server.get(SPOOLS).bearer_auth(&token);
    let claimed = request.header("X-RollCall-Peer", "10.0.0.1 1");
    assert_eq!(send(claimed).await.status, 403);
}

/// The nearest proxy adds its header last, whether or not it joins them into one.
#[rstest]
#[case::not_set(&[])]
#[case::set(&[("FORWARDED_ALLOW_IPS", "127.0.0.1")])]
#[tokio::test]
async fn the_last_of_several_forwarded_headers_counts(#[case] settings: &[(&str, &str)]) {
    let server = Server::start_with(settings);
    let token = server.machine_token("viewer").await;

    for (first, last, status) in [("10.0.0.1", OUTSIDE, 403), (OUTSIDE, "10.0.0.1", 200)] {
        let request = server.get(SPOOLS).bearer_auth(&token);
        let request = request.header(FORWARDED, first).header(FORWARDED, last);
        assert_eq!(send(request).await.status, status, "{first} then {last}");
    }
}

#[rstest]
#[case::one_address("127.0.0.1", 200)]
#[case::among_others(" 10.0.0.0/8 ,, 127.0.0.1/8,::1/128", 200)]
#[case::a_netmask("127.0.0.0/255.0.0.0", 200)]
#[case::none("", 403)]
#[case::another("127.0.0.2", 403)]
#[tokio::test]
async fn the_trusted_networks_are_the_lan(#[case] networks: &str, #[case] status: u16) {
    let server = Server::start_with(&[("TRUSTED_NETWORKS", networks)]);
    let token = server.machine_token("viewer").await;

    assert_eq!(with_token(&server, &token).await.status, status);
}

/// The server reads a `.env` file in the folder it runs in, and the names of settings in
/// any case. The environment wins over the file.
#[tokio::test]
async fn settings_are_read_from_a_file_too() {
    let file = "# The LAN\n\
                export trusted_networks = '10.0.0.0/8' # not this machine\n\
                Admin_Token=\"from the file\"\n\
                COOKIE_SECURE=off\n";
    let server = Server::start_with_file(file, &[("admin_token", "from-the-environment")]);

    assert_eq!(
        with_token(&server, "from-the-environment").await.status,
        403
    );
    for (token, status) in [("from-the-environment", 200), ("from the file", 401)] {
        let request = authorized(&server, &format!("Bearer {token}"));
        let answer = send(request.header(FORWARDED, "10.0.0.1")).await;
        assert_eq!(answer.status, status, "{token}");
    }
}

// --- Signed-in users ---------------------------------------------------------------------------

#[tokio::test]
async fn a_signed_in_user_of_any_role_reads() {
    let server = Server::start();
    for role in ["viewer", "editor", "admin"] {
        let session = server.session(role).await;
        let answer = with_session(&server, &session).await;
        // Reading needs no X-Requested-With header, which every write does.
        assert_eq!(answer.status, 200, "{role}");
        assert_eq!(answer.header("set-cookie"), None, "{role}");
    }

    for (header, status) in [
        ("theme=dark; rc_session=viewer-session; x", 200),
        ("rc_session = \"viewer-session\"", 200),
        // The last one counts.
        ("rc_session=wrong; rc_session=viewer-session", 200),
        ("rc_session=viewer-session; rc_session=wrong", 401),
        ("rc_session=", 401),
        ("RC_SESSION=viewer-session", 401),
        ("viewer-session", 401),
    ] {
        let answer = send(server.get(SPOOLS).header("Cookie", header)).await;
        assert_eq!(answer.status, status, "{header}");
    }
    // Something that isn't a bearer token doesn't get in the way.
    let basic = authorized(&server, "Basic abc").header("Cookie", cookie("viewer-session"));
    assert_eq!(send(basic).await.status, 200);
    // A bearer token does, even a wrong one.
    let wrong = authorized(&server, "Bearer rcm_x").header("Cookie", cookie("viewer-session"));
    assert_eq!(send(wrong).await.status, 401);
}

#[tokio::test]
async fn a_session_that_has_ended_is_deleted() {
    let server = Server::start();
    let expired = server.session("viewer").await;
    let disabled = server.session("editor").await;
    server.session("admin").await;
    let past = time_from_now("-1 seconds");
    server
        .sql(&format!(
            "UPDATE session SET expires_at = {past} WHERE token_hash = '{}';
             UPDATE user SET disabled_at = {past} WHERE username = 'editor'",
            hash(&expired)
        ))
        .await;

    for session in [expired, disabled] {
        let answer = with_session(&server, &session).await;
        assert_eq!(answer.status, 401, "{session}");
        assert_eq!(answer.header("set-cookie"), None, "{session}");
    }

    let left = "SELECT group_concat(username) FROM session JOIN user ON user.id = user_id";
    assert_eq!(server.value(left).await.as_deref(), Some("admin"));
}

#[tokio::test]
async fn a_session_s_last_use_is_saved_every_5_minutes() {
    let server = Server::start();
    let session = server.session("viewer").await;
    let age = "SELECT CAST((julianday('now') - julianday(last_seen_at)) * 86400 AS INTEGER)
               FROM session";

    for (ago, saved) in [("-290 seconds", false), ("-301 seconds", true)] {
        let seen = time_from_now(ago);
        server
            .sql(&format!("UPDATE session SET last_seen_at = {seen}"))
            .await;
        with_session(&server, &session).await;
        let age: i64 = server.value(age).await.unwrap().parse().unwrap();
        assert_eq!(age < 60, saved, "{ago}: seen {age} s ago");
    }
}

/// A session in use is renewed once less than half its time is left. The number of days is
/// SESSION_DAYS, unless one is saved in the app.
#[rstest]
#[case::the_default(&[], None, "+359 hours", 30)]
#[case::the_setting(&[("SESSION_DAYS", " 10 "), ("COOKIE_SECURE", "False")], None, "+119 hours", 10)]
#[case::saved_in_the_app(&[("SESSION_DAYS", "10")], Some("2"), "+23 hours", 2)]
#[case::cleared_in_the_app(&[("SESSION_DAYS", "10")], Some(""), "+359 hours", 30)]
#[tokio::test]
async fn a_session_in_use_is_renewed(
    #[case] settings: &[(&str, &str)],
    #[case] saved: Option<&str>,
    #[case] less_than_half: &str,
    #[case] days: i64,
) {
    let server = Server::start_with(settings);
    let session = server.session("viewer").await;
    if let Some(value) = saved {
        server
            .sql(&format!(
                "INSERT INTO setting (key, value, secret, updated_at)
                 VALUES ('session_days', '{value}', 0, '2026-11-01 08:00:00.000000')"
            ))
            .await;
    }
    let ends_in = |offset: String| {
        let end = time_from_now(&offset);
        format!("UPDATE session SET expires_at = {end}")
    };
    let hours_left =
        "SELECT CAST(round((julianday(expires_at) - julianday('now')) * 24) AS INTEGER)
                      FROM session";

    let more_than_half = format!("+{} minutes", days * 12 * 60 + 1);
    server.sql(&ends_in(more_than_half)).await;
    let kept = with_session(&server, &session).await;
    server.sql(&ends_in(less_than_half.to_owned())).await;
    // A refused request renews it too.
    let request = server.get("/api/v1/spools?limit=0");
    let renewed = send(request.header("Cookie", cookie(&session))).await;

    assert_eq!((kept.status, kept.header("set-cookie")), (200, None));
    assert_eq!(renewed.status, 422);
    let secure = if settings.contains(&("COOKIE_SECURE", "False")) {
        ""
    } else {
        "; Secure"
    };
    let expected = format!(
        "rc_session={session}; HttpOnly; Max-Age={}; Path=/; SameSite=strict{secure}",
        days * 24 * 3600
    );
    assert_eq!(renewed.header("set-cookie"), Some(expected.as_str()));
    let left = server.value(hours_left).await.unwrap();
    assert_eq!(left, (days * 24).to_string());
}
