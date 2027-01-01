# syntax=docker/dockerfile:1
# The Rust tools in a Linux container, for working on server/ on Windows (README.md).
# Nothing here goes into the RollCall image: /Dockerfile builds that.
FROM docker:29.10.2-cli@sha256:cc8dfc3346c62e18fef4a763004e6a4a09edbe23c2796b5a531bc416fea27439 AS docker

# The same image and version as /Dockerfile and rust-toolchain.toml, and the same approved
# exception (CODING_STANDARDS.md, Approved exceptions).
FROM rust:1.99.1-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7
RUN rustup component add clippy rustfmt llvm-tools
# cargo-deny fetches the advisories with git.
RUN apt-get update && apt-get install --yes --no-install-recommends ca-certificates git \
    && rm -rf /var/lib/apt/lists/*
# The versions CI installs (.github/workflows/ci.yml).
RUN cargo install --locked cargo-nextest@0.9.154 \
    && cargo install --locked cargo-llvm-cov@0.9.4 \
    && cargo install --locked cargo-deny@0.22.3 \
    && cargo install --locked sqlx-cli@0.9.1 --no-default-features --features sqlite \
    && rm -rf /usr/local/cargo/registry
# Mutation testing, which CI doesn't run (docs/agents/mutation-testing.md).
RUN cargo install --locked cargo-mutants@27.1.0 && rm -rf /usr/local/cargo/registry
# OpenSSL, for the crate that uses it (Cargo.toml), and sqlite3, which fills the browser tests'
# database (web/e2e/server.mjs).
RUN apt-get update && apt-get install --yes --no-install-recommends libssl-dev pkg-config sqlite3 \
    && rm -rf /var/lib/apt/lists/*
# The tests of the image start it with Docker Compose, on the Docker of the computer.
COPY --from=docker /usr/local/bin/docker /usr/local/bin/docker
COPY --from=docker /usr/local/libexec/docker/cli-plugins/docker-compose /usr/local/libexec/docker/cli-plugins/
ENV CARGO_TARGET_DIR=/target
WORKDIR /repo/server
