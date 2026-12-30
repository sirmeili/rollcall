//! The Content Security Policy for `index.html`.
//!
//! SvelteKit starts the app with one small script inside the page. Rather than allow every such
//! script, the policy lists the hash of this one, worked out from the page when the server
//! starts.

use axum::http::HeaderValue;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

use crate::around::POLICY;

pub fn for_page(html: &str) -> HeaderValue {
    let mut scripts = "script-src 'self'".to_owned();
    for script in inline_scripts(html) {
        let hash = STANDARD.encode(Sha256::digest(script));
        scripts.push_str(&format!(" 'sha256-{hash}'"));
    }
    let policy = POLICY.replacen("script-src 'self'", &scripts, 1);
    HeaderValue::from_str(&policy).expect("a policy and hashes in base64 are plain ASCII")
}

/// What is inside each `<script>` that has no `src`.
fn inline_scripts(html: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = html;
    while let Some((_, after)) = rest.split_once("<script") {
        let Some((attributes, after)) = after.split_once('>') else {
            break;
        };
        let Some((script, after)) = after.split_once("</script>") else {
            break;
        };
        let has_source = attributes
            .split_whitespace()
            .any(|attribute| attribute.starts_with("src="));
        if !has_source {
            found.push(script);
        }
        rest = after;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_scripts_inside_the_page_count() {
        let html = "<script src='/a.js'></script><script type=\"module\">\n one \n</script>\
                    <script\n async src=/b.js>not run</script><p></p><script>two</script><script>";

        assert_eq!(inline_scripts(html), ["\n one \n", "two"]);
        assert!(inline_scripts("<script").is_empty());
    }

    #[test]
    fn each_script_is_allowed_by_its_hash() {
        // The hash is from `printf 'one' | openssl dgst -sha256 -binary | base64`.
        let policy = for_page("<script>one</script>");
        let policy = policy.to_str().unwrap();

        assert!(
            policy.contains(
                "; script-src 'self' 'sha256-dpLDrTVAu4A8Ags67mbNiIcSMjTqDG5xQ8Ct1z/0Me0='; "
            ),
            "{policy}"
        );
        assert_eq!(for_page("<p></p>").to_str().unwrap(), POLICY);
    }
}
