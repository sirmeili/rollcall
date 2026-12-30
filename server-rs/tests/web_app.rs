//! The web app's files, and `index.html` for every other path (ADR-0005).

mod support;

use reqwest::Method;
use rstest::rstest;
use support::answer::{Answer, send};
use support::server::Server;
use support::web_build::{BUNDLE, INDEX, OUTSIDE, SCRIPT_HASH, WebBuild};

const ASSET: &str = "/_app/immutable/bundle.abc.js";
const POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'self'; \
     form-action 'self'; frame-ancestors 'none'";

fn serve(build: &WebBuild) -> Server {
    Server::start_with(&[("WEB_DIR", &build.path())])
}

/// An answer to a path sent as it is. reqwest would tidy it first.
fn raw(server: &Server, path: &str) -> (String, String) {
    let answer = server.program.get(path, "");
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head["HTTP/1.1 ".len()..][..3].to_owned(), body.to_owned())
}

/// A GET of `path` with one more header.
async fn with(server: &Server, path: &str, name: &str, value: &str) -> Answer {
    send(server.get(path).header(name, value)).await
}

#[tokio::test]
async fn a_page_is_the_app_with_a_policy_that_allows_its_own_script() {
    let build = WebBuild::new();
    let server = serve(&build);

    for path in [
        "/",
        "/spools",
        "/spools/12",
        "/login?next=/review",
        "/apix",
        "/API/v1/health",
        "/folder",
        "/docs/",
        "/_app",
    ] {
        let page = send(server.get(path)).await;

        assert_eq!((page.status, page.text.as_str()), (200, INDEX), "{path}");
        assert_eq!(
            page.header("content-type"),
            Some("text/html; charset=utf-8")
        );
        assert_eq!(page.header("cache-control"), Some("no-cache"));
        // Nothing to ask again with, so a browser always gets the page and its policy.
        assert_eq!(
            (page.header("etag"), page.header("last-modified")),
            (None, None)
        );
        let policy = POLICY.replace(
            "script-src 'self'",
            &format!("script-src 'self' {SCRIPT_HASH}"),
        );
        assert_eq!(
            page.header("content-security-policy"),
            Some(policy.as_str())
        );
        assert_eq!(page.header("x-rollcall"), Some("1"));
        assert_eq!(page.header("x-frame-options"), Some("DENY"));
        assert_eq!(page.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(page.header("referrer-policy"), Some("no-referrer"));
    }
}

#[tokio::test]
async fn a_file_is_served_with_its_type() {
    let build = WebBuild::new();
    let server = serve(&build);

    for (path, content_type, text) in [
        ("/favicon.svg", "image/svg+xml", "<svg/>"),
        ("/favicon.svg?v=1", "image/svg+xml", "<svg/>"),
        ("/a%20b.txt", "text/plain; charset=utf-8", "spaced"),
        ("/%C3%A9.txt", "text/plain; charset=utf-8", "accented"),
        ("/empty.txt", "text/plain; charset=utf-8", ""),
        ("/noextension", "application/octet-stream", "?"),
        ("/folder/page.HTML", "text/html; charset=utf-8", "<p>"),
        ("/index.html", "text/html; charset=utf-8", INDEX),
        (
            "/_app/version.json",
            "application/json",
            "{\"version\":\"1\"}",
        ),
        (ASSET, "text/javascript; charset=utf-8", BUNDLE),
        (
            "/_app/immutable/font.woff2",
            "application/octet-stream",
            "font",
        ),
        (
            "/_app/immutable/style.css",
            "text/css; charset=utf-8",
            "a{}",
        ),
    ] {
        let file = send(server.get(path)).await;

        assert_eq!((file.status, file.text.as_str()), (200, text), "{path}");
        assert_eq!(file.header("content-type"), Some(content_type), "{path}");
        let length = text.len().to_string();
        assert_eq!(
            file.header("content-length"),
            Some(length.as_str()),
            "{path}"
        );
        assert_eq!(file.header("accept-ranges"), Some("bytes"), "{path}");
        assert_eq!(
            file.header("content-security-policy"),
            Some(POLICY),
            "{path}"
        );
        assert_eq!(file.header("x-rollcall"), Some("1"), "{path}");
        // Files under immutable/ have a hash in their names, so they never change.
        let cache = path
            .contains("/immutable/")
            .then_some("public, max-age=31536000, immutable");
        assert_eq!(file.header("cache-control"), cache, "{path}");
    }
    let missing = send(server.get("/_app/immutable/missing.js")).await;
    assert_eq!(
        (missing.status, missing.text.as_str()),
        (404, r#"{"detail":"Not Found"}"#)
    );
    assert_eq!(missing.header("cache-control"), None);
}

/// A path is read with its `%` codes replaced and its `.` and `..` worked out.
#[tokio::test]
async fn no_path_leads_out_of_the_build() {
    let build = WebBuild::new();
    let server = serve(&build);
    let index = ("200".to_owned(), INDEX.to_owned());
    let not_found = ("404".to_owned(), r#"{"detail":"Not Found"}"#.to_owned());

    for path in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/..%2fsecret.txt",
        "/..%2Fsecret.txt",
        "/%252e%252e/secret.txt",
        "/..\\secret.txt",
        "/folder/../../secret.txt",
        "/_app%2F..%2F..%2Fsecret.txt",
        "//secret.txt",
        "//favicon.svg",
        "/%2Fetc/passwd",
        "//etc/passwd",
        "/%FF",
        "/%zz",
    ] {
        let expected = if path.starts_with("/_app") {
            &not_found
        } else {
            &index
        };
        assert_eq!(&raw(&server, path), expected, "{path}");
    }
    for path in [
        "/_app/../favicon.svg",
        "/_app/%2e%2e/%2e%2e/secret.txt",
        "/_app/..%2f..%2fsecret.txt",
        "/_app/..%5cfavicon.svg",
        "/_app/",
        "/_app/immutable",
        "/_app/%00",
        // An API path, whatever comes after it.
        "/api/../favicon.svg",
        "/%61pi%2F..%2Ffavicon.svg",
    ] {
        assert_eq!(raw(&server, path), not_found, "{path}");
    }
    let icon = ("200".to_owned(), "<svg/>".to_owned());
    for path in [
        "/./favicon.svg",
        "/folder/../favicon.svg",
        "/nothing/../favicon.svg",
        "/favicon%2Esvg",
        "/favicon.svg/",
    ] {
        assert_eq!(raw(&server, path), icon, "{path}");
    }
    for path in [
        "/_app/immutable%2Fbundle.abc.js",
        "/%5Fapp/immutable//bundle.abc.js",
        "/_app/./immutable/../immutable/bundle.abc.js/",
    ] {
        let answer = server.program.get(path, "");
        assert!(answer.ends_with(BUNDLE), "{path}: {answer}");
        assert!(answer.contains("max-age=31536000"), "{path}: {answer}");
    }
    let secret = server.program.get("/%2e%2e/secret.txt", "");
    assert!(!secret.contains(OUTSIDE));
}

#[tokio::test]
async fn only_the_files_under_app_can_be_asked_for_with_head() {
    let build = WebBuild::new();
    let server = serve(&build);

    let head = send(server.request(Method::HEAD, ASSET)).await;

    assert_eq!((head.status, head.text.as_str()), (200, ""));
    assert_eq!(head.header("content-length"), Some("20"));
    assert_eq!(
        head.headers.get("etag"),
        send(server.get(ASSET)).await.headers.get("etag")
    );
    for (path, method, allowed) in [
        (ASSET, Method::POST, "GET, HEAD"),
        ("/_app/nothing", Method::DELETE, "GET, HEAD"),
        ("/", Method::HEAD, "GET"),
        ("/favicon.svg", Method::HEAD, "GET"),
        ("/favicon.svg", Method::PUT, "GET"),
        ("/spools", Method::POST, "GET"),
        ("/spools", Method::OPTIONS, "GET"),
    ] {
        let refused = send(server.request(method.clone(), path)).await;
        assert_eq!(refused.status, 405, "{method} {path}");
        assert_eq!(refused.header("allow"), Some(allowed), "{method} {path}");
        assert_eq!(refused.header("x-rollcall"), Some("1"), "{method} {path}");
        let body = r#"{"detail":"Method Not Allowed"}"#;
        assert_eq!(
            refused.header("content-length"),
            Some("31"),
            "{method} {path}"
        );
        assert!(
            [body, ""].contains(&refused.text.as_str()),
            "{method} {path}"
        );
    }
}

/// A browser that has a file asks whether it changed. Only the files under `_app/` say that it
/// didn't.
#[tokio::test]
async fn a_file_that_did_not_change_is_not_sent_again() {
    let build = WebBuild::new();
    let server = serve(&build);
    let first = send(server.get(ASSET)).await;
    let tag = first.header("etag").unwrap();
    let changed = first.header("last-modified").unwrap();
    assert!(
        tag.starts_with('"') && tag.ends_with('"') && tag.len() == 34,
        "{tag}"
    );
    assert!(changed.ends_with(" GMT"), "{changed}");

    for (name, value) in [
        ("If-None-Match", tag.to_owned()),
        ("If-None-Match", format!("W/{tag}")),
        ("If-None-Match", format!("\"other\" , {tag}")),
        ("If-None-Match", "*".to_owned()),
        ("If-Modified-Since", changed.to_owned()),
        (
            "If-Modified-Since",
            "Thu, 01 Jan 2099 00:00:00 GMT".to_owned(),
        ),
    ] {
        let same = with(&server, ASSET, name, &value).await;

        assert_eq!(
            (same.status, same.text.as_str()),
            (304, ""),
            "{name}: {value}"
        );
        assert_eq!(same.header("etag"), Some(tag), "{name}: {value}");
        for left_out in [
            "content-type",
            "content-length",
            "last-modified",
            "cache-control",
        ] {
            assert_eq!(same.header(left_out), None, "{name}: {value}: {left_out}");
        }
        let again = with(&server, "/favicon.svg", name, &value).await;
        assert_eq!(
            (again.status, again.text.as_str()),
            (200, "<svg/>"),
            "{name}"
        );
    }
    for (name, value) in [
        ("If-None-Match", "\"other\""),
        ("If-Modified-Since", "Thu, 01 Jan 2015 00:00:00 GMT"),
        ("If-Modified-Since", "yesterday"),
    ] {
        assert_eq!(
            with(&server, ASSET, name, value).await.text,
            BUNDLE,
            "{name}: {value}"
        );
    }
    // The tag counts, and the date isn't looked at.
    let both = server.get(ASSET).header("If-None-Match", "\"other\"");
    assert_eq!(
        send(both.header("If-Modified-Since", changed)).await.status,
        200
    );
}

#[rstest]
#[case::the_first("bytes=0-4", "0-4", "01234")]
#[case::one("bytes=0-0", "0-0", "0")]
#[case::from("bytes=15-", "15-19", "fghij")]
#[case::the_last("bytes=-5", "15-19", "fghij")]
#[case::more_than_there_is("bytes=-50", "0-19", BUNDLE)]
#[case::past_the_end("bytes=15-1000", "15-19", "fghij")]
#[case::overlapping("bytes=3-9,0-4", "0-9", "0123456789")]
#[case::spaces("Bytes = 1 - 3 , -, junk, a-b", "1-3", "123")]
#[tokio::test]
async fn a_part_of_a_file_can_be_asked_for(
    #[case] range: &str,
    #[case] sent: &str,
    #[case] text: &str,
) {
    let build = WebBuild::new();
    let server = serve(&build);

    let part = with(&server, ASSET, "Range", range).await;

    assert_eq!((part.status, part.text.as_str()), (206, text));
    let sent = format!("bytes {sent}/20");
    assert_eq!(part.header("content-range"), Some(sent.as_str()));
    let length = text.len().to_string();
    assert_eq!(part.header("content-length"), Some(length.as_str()));
    assert_eq!(
        part.header("content-type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(
        part.header("cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    let head = server.request(Method::HEAD, ASSET).header("Range", range);
    let head = send(head).await;
    assert_eq!((head.status, head.text.as_str()), (206, ""));
    assert_eq!(head.header("content-length"), Some(length.as_str()));
}

#[tokio::test]
async fn several_parts_come_in_one_answer() {
    let build = WebBuild::new();
    let server = serve(&build);

    let parts = with(&server, ASSET, "Range", "bytes=10-11, 0-1").await;

    assert_eq!(parts.status, 206);
    assert_eq!(parts.header("content-range"), None);
    let content_type = parts.header("content-type").unwrap();
    let boundary = content_type
        .strip_prefix("multipart/byteranges; boundary=")
        .unwrap();
    let part = |range: &str, text: &str| {
        format!(
            "--{boundary}\r\nContent-Type: text/javascript; charset=utf-8\r\n\
             Content-Range: bytes {range}/20\r\n\r\n{text}\r\n"
        )
    };
    let expected = part("0-1", "01") + &part("10-11", "ab") + &format!("--{boundary}--");
    assert_eq!(parts.text, expected);
    let length = expected.len().to_string();
    assert_eq!(parts.header("content-length"), Some(length.as_str()));
}

#[tokio::test]
async fn a_part_that_makes_no_sense_is_refused() {
    let build = WebBuild::new();
    let server = serve(&build);

    for (range, status, text) in [
        ("bytes=20-", 416, ""),
        ("bytes=0-1,30-", 416, ""),
        ("bytes=-0", 416, ""),
        (
            "bytes=5-2",
            400,
            "Range header: start must be less than end",
        ),
        ("bytes=", 400, "Range header: range must be requested"),
        ("bytes=a-b", 400, "Range header: range must be requested"),
        ("pages=0-4", 400, "Only support bytes range"),
        ("bytes 0-4", 400, "Malformed range header."),
    ] {
        let refused = with(&server, ASSET, "Range", range).await;

        assert_eq!(
            (refused.status, refused.text.as_str()),
            (status, text),
            "{range}"
        );
        assert_eq!(
            refused.header("content-type"),
            Some("text/plain; charset=utf-8"),
            "{range}"
        );
        assert_eq!(refused.header("cache-control"), None, "{range}");
        assert_eq!(refused.header("etag"), None, "{range}");
        let size = (status == 416).then_some("bytes */20");
        assert_eq!(refused.header("content-range"), size, "{range}");
    }
    assert_eq!(
        with(&server, "/empty.txt", "Range", "bytes=0-")
            .await
            .status,
        416
    );
    // Too many parts, or a page, which has none: all of it is sent.
    let many = format!("bytes={}", ["0-0"; 101].join(","));
    assert_eq!(with(&server, ASSET, "Range", &many).await.status, 200);
    let page = with(&server, "/", "Range", "bytes=0-4").await;
    assert_eq!((page.status, page.text.as_str()), (200, INDEX));
}

/// A browser that has the start of a file asks for the rest only if the file is still the same.
#[tokio::test]
async fn the_rest_of_a_changed_file_is_not_sent() {
    let build = WebBuild::new();
    let server = serve(&build);
    let first = send(server.get(ASSET)).await;
    let tag = first.header("etag").unwrap();
    let changed = first.header("last-modified").unwrap();

    for (condition, status) in [
        (tag.to_owned(), 206),
        (changed.to_owned(), 206),
        (format!("W/{tag}"), 200),
        ("\"other\"".to_owned(), 200),
    ] {
        let request = server.get(ASSET).header("Range", "bytes=0-4");
        let answer = send(request.header("If-Range", &condition)).await;
        assert_eq!(answer.status, status, "{condition}");
    }
}

#[tokio::test]
async fn a_page_without_a_script_of_its_own_keeps_the_usual_policy() {
    let build = WebBuild::with(&[("index.html", "<script src='/a.js'></script>")]);
    let server = serve(&build);

    let page = send(server.get("/")).await;

    assert_eq!(page.header("content-security-policy"), Some(POLICY));
    // Without the folder, a path in it is like any other.
    let asset = send(server.get(ASSET)).await;
    assert_eq!((asset.status, asset.text), (200, page.text));
}

#[tokio::test]
async fn without_a_web_app_only_the_api_is_served() {
    let build = WebBuild::with(&[("favicon.svg", "<svg/>")]);
    let server = serve(&build);

    for path in ["/", "/favicon.svg", "/spools", "/api/v1/nothing"] {
        let answer = send(server.get(path)).await;
        assert_eq!(
            (answer.status, answer.text.as_str()),
            (404, r#"{"detail":"Not Found"}"#)
        );
        assert_eq!(answer.header("x-rollcall"), Some("1"), "{path}");
    }
    assert_eq!(send(server.request(Method::POST, "/")).await.status, 404);
    assert_eq!(send(server.get("/api/v1/auth/me")).await.status, 401);
    // Its method is wrong, which no page of the web app hides now.
    let scans = send(server.get("/api/v1/scans")).await;
    assert_eq!((scans.status, scans.header("allow")), (405, Some("POST")));
}
