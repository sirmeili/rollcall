# syntax=docker/dockerfile:1
# The Rust tools in a Linux container, for working on server-rs/ on Windows (README.md).
# Nothing here goes into the RollCall image: /Dockerfile builds that.
FROM ghcr.io/astral-sh/uv:0.13.5@sha256:32a7bb39b496babbd997b0a39a4d66c126bdaf5661b302bf6f06abda8deca6ff AS uv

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
# OpenSSL, for the crate that uses it (Cargo.toml).
RUN apt-get update && apt-get install --yes --no-install-recommends libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
# The tests start the real Python server, which uv installs in /venv.
COPY --from=uv /uv /usr/local/bin/uv
RUN uv python install 3.12
ENV CARGO_TARGET_DIR=/target \
    UV_PROJECT_ENVIRONMENT=/venv \
    UV_LINK_MODE=copy \
    PYTHONPYCACHEPREFIX=/venv/pycache \
    PATH=/venv/bin:$PATH
WORKDIR /repo/server-rs
