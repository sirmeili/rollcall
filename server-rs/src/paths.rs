//! A request's path as the Python server reads it, for the routes to be compared with.
//!
//! That server replaces the `%` codes first, so `/api/v1/%73pools` and `/api%2Fv1/spools` are
//! both `/api/v1/spools`. axum compares the path as it was sent. So before a request gets to the
//! routes, its path is written in one way, with codes only where a path must have them. A
//! request for the Python server is sent on with the path it came with.

use axum::http::{Request, Uri};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

/// What gets a `%` code: all but letters, digits and these.
const CODED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b':')
    .remove(b'@');

/// The address as the client sent it, on a request where it was changed.
#[derive(Clone)]
pub struct AsSent(pub Uri);

/// Write the request's path in the one way.
pub fn tidy<B>(mut request: Request<B>) -> Request<B> {
    if !request.uri().path().contains('%') {
        return request;
    }
    let path = decoded(request.uri());
    let mut path_and_query = utf8_percent_encode(&path, CODED).to_string();
    if let Some(query) = request.uri().query() {
        path_and_query.push('?');
        path_and_query.push_str(query);
    }
    let mut parts = request.uri().clone().into_parts();
    parts.path_and_query = path_and_query.parse().ok();
    if let Ok(uri) = Uri::from_parts(parts) {
        let sent = std::mem::replace(request.uri_mut(), uri);
        request.extensions_mut().insert(AsSent(sent));
    }
    request
}

/// Put back the address that the client sent.
pub fn untidy<B>(request: &mut Request<B>) {
    if let Some(AsSent(uri)) = request.extensions_mut().remove() {
        *request.uri_mut() = uri;
    }
}

/// The path with its `%` codes replaced.
pub fn decoded(uri: &Uri) -> String {
    percent_decode_str(uri.path())
        .decode_utf8_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_written_in_one_way() {
        for (sent, path) in [
            ("/api/v1/spools?q=%20a", "/api/v1/spools?q=%20a"),
            ("/api%2Fv1/%73pools?q=%20a", "/api/v1/spools?q=%20a"),
            ("/a%20b", "/a%20b"),
            ("/%C3%a9", "/%C3%A9"),
            ("/%3Fa%23%25", "/%3Fa%23%25"),
            ("/%zz", "/%25zz"),
            ("http://rollcall.lan/%61", "http://rollcall.lan/a"),
        ] {
            let mut request = tidy(Request::get(sent).body(()).unwrap());
            assert_eq!(request.uri().to_string(), path);

            untidy(&mut request);
            assert_eq!(request.uri().to_string(), sent);
        }
    }
}
