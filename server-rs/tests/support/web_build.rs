//! A web app to serve: a folder like `web/build`, with a file outside it that must stay private.

use std::fs;

use tempfile::TempDir;

/// The script that starts the app. It is inside the page, so the page's policy has its hash.
pub const INDEX: &str = "<!doctype html><html><head>\n\
     <link href=\"/_app/immutable/bundle.abc.js\" rel=\"modulepreload\">\n\
     <script src=\"/_app/immutable/other.js\"></script>\n\
     </head><body><p>é</p><script>\n  window.started = 'é';\n</script></body></html>";
/// Made with `printf` and `openssl dgst -sha256 -binary | base64`.
pub const SCRIPT_HASH: &str = "'sha256-7FLrB6vlql7u5CdIQRxcpd1ml34fKQQIWNnNsJ2M5/s='";
pub const BUNDLE: &str = "0123456789abcdefghij";
pub const OUTSIDE: &str = "outside the build";

pub struct WebBuild {
    folder: TempDir,
}

impl WebBuild {
    /// A whole web app.
    pub fn new() -> Self {
        Self::with(&[
            ("index.html", INDEX),
            ("favicon.svg", "<svg/>"),
            ("a b.txt", "spaced"),
            ("é.txt", "accented"),
            ("empty.txt", ""),
            ("noextension", "?"),
            ("folder/page.HTML", "<p>"),
            ("_app/version.json", "{\"version\":\"1\"}"),
            ("_app/immutable/bundle.abc.js", BUNDLE),
            ("_app/immutable/font.woff2", "font"),
            ("_app/immutable/style.css", "a{}"),
        ])
    }

    /// Only these files, given as a path and what they hold.
    pub fn with(files: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("secret.txt"), OUTSIDE).unwrap();
        fs::create_dir(folder.path().join("build")).unwrap();
        for (path, text) in files {
            let file = folder.path().join("build").join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        Self { folder }
    }

    pub fn path(&self) -> String {
        let build = self.folder.path().join("build");
        build.to_str().unwrap().to_owned()
    }
}
