# syntax=docker/dockerfile:1
# The RollCall image: the Rust front door, which listens on the port and runs the Python server
# as its child (ADR-0034), and the web app built with Node, which the front door serves. Both
# processes run as a non-root user. x86-64 only. Base images are pinned by digest; see
# docs/deploy.md for how they are checked and updated.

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

# --- The server and its dependencies ----------------------------------------------------------
FROM ghcr.io/astral-sh/uv:0.13.5@sha256:32a7bb39b496babbd997b0a39a4d66c126bdaf5661b302bf6f06abda8deca6ff AS uv

FROM python:3.12-slim@sha256:5e2bdb1b0d542d5039cffb8181c65930093949194a65c365dfb1b0fe13a4fa5b AS server
COPY --from=uv /uv /usr/local/bin/uv
ENV UV_COMPILE_BYTECODE=1 UV_LINK_MODE=copy UV_PYTHON_DOWNLOADS=never UV_NO_CACHE=1
WORKDIR /app
COPY server/pyproject.toml server/uv.lock ./
RUN uv sync --locked --no-dev --no-install-project
COPY server/src ./src
RUN uv sync --locked --no-dev --no-editable

# --- The front door ---------------------------------------------------------------------------
# The version in server-rs/rust-toolchain.toml, which is left out so that rustup doesn't fetch
# the lint and coverage tools it lists. Debian's release is the final image's, for its glibc.
# An approved exception: listed in CODING_STANDARDS.md, Approved exceptions.
FROM rust:1.99.1-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS front-door
# OpenSSL's headers. The library itself is in the final image, where Python uses it too.
RUN apt-get update && apt-get install --yes --no-install-recommends libssl-dev pkg-config
WORKDIR /src/server-rs
COPY server-rs/Cargo.toml server-rs/Cargo.lock ./
# The saved answers about the SQL queries, so that no database is needed here.
COPY server-rs/.sqlx ./.sqlx
COPY server-rs/build.rs ./
COPY server-rs/migrations ./migrations
COPY server-rs/src ./src
RUN cargo build --release --locked

# --- The image --------------------------------------------------------------------------------
FROM python:3.12-slim@sha256:5e2bdb1b0d542d5039cffb8181c65930093949194a65c365dfb1b0fe13a4fa5b
# Debian security updates published since the base image was built.
RUN apt-get update \
    && apt-get upgrade --yes --no-install-recommends \
    && rm -rf /var/lib/apt/lists/*
RUN groupadd --system --gid 10001 rollcall \
    && useradd --system --uid 10001 --gid rollcall --no-create-home --home-dir /data rollcall \
    && mkdir /data /backups \
    && chown rollcall:rollcall /data /backups \
    && chmod 0700 /data /backups
COPY --from=server /app/.venv /app/.venv
COPY --from=web /src/web/build /app/web
COPY --from=front-door /src/server-rs/target/release/rollcall /usr/local/bin/rollcall
# The command-line tools are the same program, which finds out from the name what to do.
RUN for tool in rc-sim rc-fakeprinter rc-printer rc-ha rc-admin; do ln -s rollcall "/usr/local/bin/$tool"; done
ENV PATH=/app/.venv/bin:$PATH \
    PYTHONUNBUFFERED=1 \
    WEB_DIR=/app/web \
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
USER rollcall
WORKDIR /data
VOLUME ["/data", "/backups"]
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD ["python", "-c", "import json, urllib.request; r = urllib.request.urlopen('http://127.0.0.1:8000/api/v1/health', timeout=4); assert json.load(r)['status'] == 'ok'"]
# Listens on port 8000 and starts the Python server (server-rs/README.md).
ENTRYPOINT ["rollcall"]
