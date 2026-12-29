# RollCall's front door

The Rust side of the server. The program, `rollcall`, is the Docker image's entrypoint: it listens on the server's port, runs the Python server ([server/](../server/README.md)) as its child process, and forwards every request to it. The server moves here one route group at a time ([ADR 0033](../docs/adr/0033-the-server-moves-to-rust.md)); [ADR 0034](../docs/adr/0034-two-processes-behind-a-rust-front-door.md) explains the two processes and how the client's address is passed. See the [repository README](../README.md) for the project overview.

## Development

It needs Linux. On Windows, run everything in a container: see [On Windows](#on-windows).

[rustup](https://rustup.rs) installs the compiler that `rust-toolchain.toml` pins. The other tools, at the versions CI uses:

```sh
cargo install --locked cargo-nextest@0.9.154 cargo-llvm-cov@0.9.4 cargo-deny@0.22.3
```

The tests start the real Python server, so its environment must be on the `PATH`:

```sh
uv sync --locked --directory ../server
export PATH="$PWD/../server/.venv/bin:$PATH"
```

Run these from `server-rs/` before requesting a review. CI runs the same checks on every PR that changes `server-rs/` or the Python server's code, and on every merge to `main`.

```sh
cargo fmt --check                                      # Check formatting (fix with cargo fmt)
cargo clippy --all-targets --locked -- -D warnings     # Lint
cargo deny --locked check                              # Known advisories, licences and sources
cargo llvm-cov nextest --locked --fail-under-lines 90  # Run tests with the 90% coverage gate
```

Inner loop, with coverage off: `cargo nextest run --locked <part of a test's name>`, or `--test forwarding` for one file in `tests/`. With no name it runs every test.

Changed-file coverage, without the 90% gate: `cargo llvm-cov nextest --locked --show-missing-lines`, with the same choice of tests. It lists every file; read the changed ones.

Run the program: `cargo run -- --listen 127.0.0.1:8000`, with the settings the Python server needs ([docs/configuration.md](../docs/configuration.md)) in the environment. `-- --listen <address:port> -- <command>` runs another command in place of the Python server; it is given `--uds <socket>`.

## On Windows

`dev/Dockerfile` holds the compiler and the tools. Build it once, and again when it changes (it compiles the tools, which takes several minutes). From the repository root, in PowerShell:

```powershell
docker build -t rollcall-rust-dev server-rs/dev
docker run --rm -it -v "${PWD}:/repo" -v rollcall-rust-cargo:/usr/local/cargo/registry -v rollcall-rust-target:/target -v rollcall-rust-venv:/venv rollcall-rust-dev bash
```

That opens a shell in `server-rs/`, with the Python server's environment already on the `PATH`. Run `uv sync --locked --directory ../server` there once, then any command above. To run one command without a shell, put it in place of `-it` and `bash`: `docker run --rm -v … rollcall-rust-dev cargo nextest run --locked`.

The volumes keep the downloaded crates, the compiled code and the Python environment between runs.

## Where things are

| File | What it does |
| --- | --- |
| `src/main.rs` | Starts everything, and stops it in order |
| `src/options.rs` | The command line |
| `src/python_server.rs`, `src/backoff.rs` | The Python server's process: starting, starting again, stopping |
| `src/connections.rs` | Clients' connections |
| `src/app.rs` | The routes: a route that moves to Rust is added here |
| `src/forward.rs`, `src/headers.rs`, `src/body.rs` | Forwarding a request and its answer |
| `tests/forwarding.rs` | Forwarding, byte for byte, with a stand-in for the Python server |
| `tests/program.rs` | The program with the real Python server |
