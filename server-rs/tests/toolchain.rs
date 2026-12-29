//! Local builds, CI and the image use the same compiler.

use std::fs;

fn read(path: &str) -> String {
    let path = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

#[test]
fn the_images_are_built_with_the_pinned_compiler() {
    let toolchain = read("rust-toolchain.toml");
    let (_, rest) = toolchain.split_once("channel = \"").unwrap();
    let (version, _) = rest.split_once('"').unwrap();

    for dockerfile in ["../Dockerfile", "dev/Dockerfile"] {
        let image = format!("FROM rust:{version}-slim-trixie@sha256:");
        assert!(read(dockerfile).contains(&image), "{dockerfile}: {image}");
    }
}
