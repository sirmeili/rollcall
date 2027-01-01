//! `/openapi.json` and the pages that show it, for clients on the LAN (ADR-0006).

mod support;

use std::collections::BTreeSet;

use reqwest::Method;
use serde_json::Value;
use support::answer::send;
use support::server::Server;

const DOCUMENT: &str = include_str!("../src/api_docs/openapi.json");
const PAGES: [&str; 4] = ["/openapi.json", "/docs", "/docs/oauth2-redirect", "/redoc"];
const POLICY: &str = "default-src 'self'; \
     script-src 'self' 'unsafe-inline' https://cdn.jsdelivr.net; \
     style-src 'self' 'unsafe-inline' https://cdn.jsdelivr.net https://fonts.googleapis.com; \
     font-src 'self' https://fonts.gstatic.com; \
     img-src 'self' data: https://fastapi.tiangolo.com https://cdn.redoc.ly; \
     worker-src 'self' blob:; connect-src 'self'; object-src 'none'; frame-ancestors 'none'";

/// The `paths` of the document: each path with its methods.
fn described() -> Vec<(String, Vec<String>)> {
    let document: Value = serde_json::from_str(DOCUMENT).unwrap();
    let paths = document["paths"].as_object().unwrap();
    let methods = |operations: &Value| operations.as_object().unwrap().keys().cloned().collect();
    paths
        .iter()
        .map(|(path, operations)| (path.clone(), methods(operations)))
        .collect()
}

/// Every `$ref` in a part of the document.
fn references(part: &Value) -> BTreeSet<String> {
    match part {
        Value::Object(fields) => {
            let own = fields
                .get("$ref")
                .and_then(Value::as_str)
                .map(str::to_owned);
            own.into_iter()
                .chain(fields.values().flat_map(references))
                .collect()
        }
        Value::Array(items) => items.iter().flat_map(references).collect(),
        _ => BTreeSet::new(),
    }
}

#[test]
fn every_schema_the_document_names_is_there_and_named() {
    let document: Value = serde_json::from_str(DOCUMENT).unwrap();
    let schemas = document["components"]["schemas"].as_object().unwrap();
    let schemas = schemas.keys();
    let schemas: BTreeSet<_> = schemas
        .map(|name| format!("#/components/schemas/{name}"))
        .collect();

    assert_eq!(references(&document), schemas);
}

#[tokio::test]
async fn the_docs_are_served_on_the_lan() {
    let server = Server::start();
    let document: Value = serde_json::from_str(DOCUMENT).unwrap();
    let html = "text/html; charset=utf-8";

    for (path, content_type, text) in [
        // Without the spaces that the file has to be read by people.
        ("/openapi.json", "application/json", document.to_string()),
        (
            "/docs",
            html,
            include_str!("../src/api_docs/docs.html").to_owned(),
        ),
        (
            "/redoc",
            html,
            include_str!("../src/api_docs/redoc.html").to_owned(),
        ),
        (
            "/docs/oauth2-redirect",
            html,
            include_str!("../src/api_docs/oauth2-redirect.html").to_owned(),
        ),
    ] {
        let page = send(server.get(path)).await;

        assert_eq!(page.status, 200, "{path}");
        assert!(page.text == text, "{path}: {}", page.text);
        assert_eq!(page.header("content-type"), Some(content_type), "{path}");
        // The pages load their scripts from a CDN.
        assert_eq!(
            page.header("content-security-policy"),
            Some(POLICY),
            "{path}"
        );
        assert_eq!(page.header("x-rollcall"), Some("1"), "{path}");
        assert_eq!(page.header("x-frame-options"), Some("DENY"), "{path}");

        let head = send(server.request(Method::HEAD, path)).await;
        let length = text.len().to_string();
        assert_eq!((head.status, head.text.as_str()), (200, ""), "{path}");
        assert_eq!(
            head.header("content-length"),
            Some(length.as_str()),
            "{path}"
        );

        let refused = send(server.request(Method::POST, path)).await;
        assert_eq!(refused.status, 405, "{path}");
        assert_eq!(refused.text, r#"{"detail":"Method Not Allowed"}"#, "{path}");
        let mut allowed: Vec<&str> = refused.header("allow").unwrap().split(", ").collect();
        allowed.sort_unstable();
        assert_eq!(allowed, ["GET", "HEAD"], "{path}");
        assert_eq!(
            refused.header("content-security-policy"),
            Some(POLICY),
            "{path}"
        );
    }
}

#[tokio::test]
async fn from_outside_the_lan_there_are_no_docs() {
    let server = Server::start();

    for path in PAGES
        .into_iter()
        .chain(["/%64ocs", "/docs%2Foauth2-redirect"])
    {
        // Not even a refusal that tells there is something: a wrong method or a large body.
        for (method, size) in [(Method::GET, 0), (Method::POST, 0), (Method::POST, 20_000)] {
            let request = server.request(method.clone(), path);
            let request = request.header("X-Forwarded-For", "203.0.113.7");
            let answer = send(request.body(vec![b'x'; size])).await;
            assert_eq!(answer.status, 404, "{method} {path}");
            assert_eq!(answer.text, r#"{"detail":"Not Found"}"#, "{method} {path}");
            assert_eq!(answer.header("content-security-policy"), Some(POLICY));
            assert_eq!(answer.header("x-rollcall"), Some("1"));
            assert_eq!(answer.header("allow"), None, "{method} {path}");
        }
    }
}

#[tokio::test]
async fn every_route_in_the_document_is_answered() {
    let server = Server::start();
    let described = described();
    assert!(described.len() > 90);

    for (path, methods) in described {
        // Any value will do: nobody is signed in, so no route looks further.
        let path = path.replace(['{', '}'], "");
        for method in methods {
            let method: Method = method.to_uppercase().parse().unwrap();
            let answer = send(server.request(method.clone(), &path)).await;

            assert_ne!(answer.status, 405, "{method} {path}");
            assert_ne!(answer.text, r#"{"detail":"Not Found"}"#, "{method} {path}");
            assert!(answer.status < 500, "{method} {path}: {}", answer.text);
        }
    }
}
