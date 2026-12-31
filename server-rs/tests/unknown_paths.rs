//! The answers for a path or method that no route has, and for a body that is too large.

mod support;

use reqwest::Method;
use rstest::rstest;
use support::answer::send;
use support::server::Server;

const LARGEST: usize = 16 * 1024;

#[tokio::test]
async fn an_unknown_api_path_is_not_a_page_of_the_web_app() {
    let server = Server::start();

    for path in [
        "/api",
        "/api/",
        "/api/v1/nothing",
        "/api/v2/health",
        "/api/v1/auth/me/",
        "/api/v1/spools/1/2",
        "/api/v1/devices//revoke",
        "/%61pi/v1/nothing",
        "/api%2Fv1%2Fnothing",
        // Known, but not with GET.
        "/api/v1/scans",
        "/api/v1/devices/scanner-1",
    ] {
        let answer = send(server.get(path)).await;

        assert_eq!(answer.status, 404, "{path}");
        assert_eq!(answer.text, r#"{"detail":"Not Found"}"#, "{path}");
        assert_eq!(answer.header("content-type"), Some("application/json"));
        assert_eq!(answer.header("x-rollcall"), Some("1"), "{path}");
        let policy = answer.header("content-security-policy").unwrap();
        assert!(policy.contains("script-src 'self';"), "{path}: {policy}");
    }
}

/// `Allow` names the first method that the path has, or GET, which every path has: the web
/// app's page.
#[rstest]
#[case::with_one_method("/api/v1/scans", "POST")]
#[case::with_a_name_in_it("/api/v1/devices/scanner-1", "DELETE")]
#[case::with_a_coded_name_in_it("/api/v1/devices/a%20b%2Drevoke", "DELETE")]
#[case::with_several("/api/v1/devices", "GET")]
#[case::with_one_in_each_process("/api/v1/spools", "GET")]
#[case::unknown("/api/v1/nothing", "GET")]
#[case::unknown_below_a_name("/api/v1/devices/a%2Fb", "GET")]
#[case::another_page("/spools", "GET")]
#[tokio::test]
async fn an_unknown_method_is_refused(#[case] path: &str, #[case] allowed: &str) {
    let server = Server::start();

    for method in ["PUT", "HEAD", "OPTIONS", "SOMETHING"] {
        let method: Method = method.parse().unwrap();
        let answer = send(server.request(method.clone(), path)).await;

        assert_eq!(answer.status, 405, "{method}");
        assert_eq!(answer.header("allow"), Some(allowed), "{method}");
        assert_eq!(answer.header("x-rollcall"), Some("1"), "{method}");
        if method != Method::HEAD {
            assert_eq!(
                answer.text, r#"{"detail":"Method Not Allowed"}"#,
                "{method}"
            );
        }
    }
}

/// A path is compared with its `%` codes replaced, also a coded slash.
#[tokio::test]
async fn a_route_is_found_however_its_path_is_coded() {
    let server = Server::start();

    for path in [
        "/api/v1/printers",
        "/api/v1/%70rinters",
        "/%61pi%2Fv1%2fprinters",
    ] {
        assert_eq!(send(server.get(path)).await.status, 401, "{path}");
    }
}

/// The routes that moved to Rust too, as when the Python server had them.
#[tokio::test]
async fn a_route_in_rust_is_found_however_its_path_is_coded() {
    let server = Server::start();

    assert_eq!(send(server.get("/api/v1/%68ealth")).await.status, 200);
    let spools = send(server.get("/api%2Fv1/spools?limit=1")).await;
    assert_eq!(spools.status, 401);
}

#[rstest]
#[case::a_page("/", 200)]
#[case::an_unknown_path("/api/v1/nothing", 404)]
#[case::the_docs("/docs", 200)]
#[case::a_route("/api/v1/setup", 200)]
#[case::a_route_in_python("/api/v1/printers", 401)]
#[case::mcp("/mcp", 401)]
#[tokio::test]
async fn a_body_may_have_16_kib(#[case] path: &str, #[case] status: u16) {
    let server = Server::start();

    let largest = send(server.get(path).body(vec![b'x'; LARGEST])).await;
    let larger = send(server.get(path).body(vec![b'x'; LARGEST + 1])).await;

    assert_eq!(largest.status, status);
    assert_eq!(larger.status, 413);
    assert_eq!(larger.text, r#"{"detail":"Request body too large"}"#);
    assert_eq!(larger.header("x-rollcall"), Some("1"));
    // Whatever the method.
    let posted = server.request(Method::POST, path);
    assert_eq!(send(posted.body(vec![b'x'; LARGEST + 1])).await.status, 413);
}
