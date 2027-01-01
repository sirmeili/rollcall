# syntax=docker/dockerfile:1
# The RollCall image: the server, one Rust program, and the web app built with Node, which it
# serves. Nothing else is in it, not even a shell. It runs as a user that isn't root. x86-64 only.
# Base images are pinned by digest; see docs/deploy.md for how they are checked and updated.

# --- The web app ------------------------------------------------------------------------------
FROM node:24-trixie-slim@sha256:0820eaa85e07d0490446dd01d14707e17e6108a36988cf374899cd057eb3812d AS web
# npm 11.21.2: the npm bundled with Node 24 carries undici and brace-expansion versions with
# known advisories. This stage is thrown away; only the built files are kept.
# An approved exception: listed in CODING_STANDARDS.md, Approved exceptions.
RUN npm install --global --no-audit --no-fund npm@11.21.2
WORKDIR /src/web
COPY web/package.json web/package-lock.json web/.npmrc ./
# Install scripts are not run; packages are checked against the lockfile's hashes.
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY web/ ./
RUN npm run build

# --- The server -------------------------------------------------------------------------------
# The version in server-rs/rust-toolchain.toml, which is left out so that rustup doesn't fetch
# the lint and coverage tools it lists. Debian's release is the final image's, for its glibc.
# An approved exception: listed in CODING_STANDARDS.md, Approved exceptions.
FROM rust:1.99.1-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS server
# OpenSSL's headers. The library itself is in the final image.
RUN apt-get update && apt-get install --yes --no-install-recommends libssl-dev pkg-config
WORKDIR /src/server-rs
COPY server-rs/Cargo.toml server-rs/Cargo.lock ./
# The saved answers about the SQL queries, so that no database is needed here.
COPY server-rs/.sqlx ./.sqlx
COPY server-rs/build.rs ./
COPY server-rs/migrations ./migrations
COPY server-rs/src ./src
RUN cargo build --release --locked

# What the image gets. The command-line tools are the same program, which finds out from the name
# what to do.
RUN mkdir -p /image/bin /image/folders \
    && cp target/release/rollcall /image/bin/ \
    && for tool in rc-sim rc-fakeprinter rc-printer rc-ha rc-admin; do ln -s rollcall "/image/bin/$tool"; done \
    && mkdir -m 0700 /image/folders/data /image/folders/backups

# --- The image --------------------------------------------------------------------------------
# Debian's C library and OpenSSL, the certificate authorities and the time zones.
FROM gcr.io/distroless/cc-debian13@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
# The user of every release, who owns the files in existing volumes.
COPY --from=server --chown=10001:10001 /image/folders/ /
COPY --from=server /image/bin/ /usr/local/bin/
COPY --from=web /src/web/build /app/web
ENV WEB_DIR=/app/web \
    DATABASE_URL=sqlite:////data/rollcall.db \
    BACKUP_DIR=/backups
LABEL org.opencontainers.image.source="https://github.com/sirmeili/rollcall" \
      org.opencontainers.image.title="RollCall" \
      org.opencontainers.image.description="Self-hosted tracker for Bambu Lab filament spools"
# Which release this is (docs/configuration.md, Build arguments): the server reports the
# version, else `dev (<short commit>)`, else `dev`. Declared late, so a new commit rebuilds
# only these layers.
ARG ROLLCALL_VERSION=""
ARG ROLLCALL_COMMIT=""
ENV ROLLCALL_VERSION=$ROLLCALL_VERSION \
    ROLLCALL_COMMIT=$ROLLCALL_COMMIT
USER 10001:10001
WORKDIR /data
VOLUME ["/data", "/backups"]
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD ["rollcall", "healthcheck"]
# Listens on port 8000 (server-rs/README.md).
ENTRYPOINT ["rollcall"]
