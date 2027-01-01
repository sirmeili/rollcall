# Two processes behind a Rust front door until 1.5.0

While the server moves to Rust (ADR-0033), the container runs two processes. This replaces ADR-0005 until 1.5.0, when Python is removed and the app is one process again.

Since the last route moved (#460, 2027-01-01), nothing is forwarded: the Python server only checks the settings and the database as it starts, and answers the front door's question whether it is alive. The nightly backups moved last (#464). What is below about forwarding, the client's address and `X-RollCall-Peer` is how it was until then.

The Rust program `rollcall` (`server-rs/`) is the container's entrypoint and its process 1. It listens on the port, serves the routes that have moved, and forwards requests for the others unchanged to the Python server. That server is its child process, listening on a Unix socket in a folder only RollCall's own user can open. So the port, the settings, the volumes and `docker compose exec rollcall rc-admin …` stay as they were.

## The client's address

Whether a client is on the LAN decides who may use bearer tokens, first-start setup, pairing and the API docs (ADR-0006, ADR-0011). uvicorn reads the client's address from the connection, and a Unix socket has none.

So the front door sends it in a header, `X-RollCall-Peer: <address> <port>`:

- The front door first removes every copy of the header that the client sent, then sets its own.
- `rollcall.front_door`, the app only the front door starts, puts the address back where uvicorn puts a TCP client's, and removes the header.
- If there isn't exactly one valid address, the client has none, and so is never on the LAN.
- `rollcall.main:create_app`, which is run directly in development, never reads the header.

uvicorn works out `X-Forwarded-For` and `X-Forwarded-Proto` from trusted proxies (`FORWARDED_ALLOW_IPS`) before the app is called, when the address isn't known yet. So the front door starts it with `--no-proxy-headers`, and `rollcall.front_door` applies uvicorn's own class for this after the address is back. A request can name headers to drop on the way in `Connection`; the front door never drops these two, because a client behind a proxy on the LAN would then be taken for the proxy.

## When a process dies

- **The Python server dies while running**: it is started again after 1 second, or longer if it keeps happening, up to 30. Until it is back, clients get a 502. It isn't a 503, which the app reads as "no tag key constant", and it has no `X-RollCall` header, so a paired phone knows the server itself didn't answer.
- **The Python server ends before it is ready**, such as for a setting it refuses: the front door exits with the same code. Docker's restart policy then applies, as before.
- **The container is stopped**: the front door stops accepting connections and asks the Python server to stop, which finishes the open requests first. After 8 seconds it is killed, since Docker kills the container after 10.

## Sharing the database

- **Rust owns the tables** (#448). The front door makes or migrates them (`server-rs/migrations/`) when it starts, before it answers anything or starts the Python server, which only checks that this was done. So the front door's own routes answer while the Python server is still starting.
- **Only a 1.4.0 database is taken over.** Its first migration makes the tables 1.4.0 has, and a database at Alembic's last revision counts as having had it. Any other revision is refused before anything is changed, the move from `filament.db` included, so 1.4.0 can still upgrade it. Alembic's revision stays in the database, in new ones too, so 1.4.0 still opens them.
- **Both processes use WAL mode and wait up to 5 seconds** for the other's write, as the Python server already did in 1.4.0. So the file's format doesn't change, and an older image still opens it. Writes in Rust are kept to short transactions.
- **On stop**, the front door closes the database after the Python server has ended, so that nothing is left in the `-wal` file.

## Health

The front door answers `/api/v1/health`. It asks the Python server for the state of the Home Assistant links, over the socket. If that gives no answer within 3 seconds, health is the same 502 as any request the Python server doesn't answer. So the container's health check fails, and the web and phone apps see a server that is starting or restarting.

## Considered options

- **A port on loopback instead of a Unix socket**: any process in the container could reach it and claim any address.
- **Passing the address in `X-Forwarded-For`**: the Python server could no longer tell the front door's word from a header the client or its proxy sent.

## Consequences

- Both processes read the same settings, and must read them alike: `server-rs/src/settings.rs` and `server/src/rollcall/config.py`.
- FastAPI no longer knows the routes that moved, so the front door serves the API docs from one file, `server-rs/src/api_docs/openapi.json`, for the routes in both processes. A route that moves doesn't change it. It is also how the front door knows which requests to forward: those for a route in the document that Rust doesn't have, and `/mcp`. Any other path is a page of the web app, or a 404.
- Each background job runs in one process only: the change that turns it on in Rust turns it off in Python.
- An image can't be given another command to run without `--entrypoint`. `deploy/candidate/compose.yaml` sets its services' `entrypoint` for this reason.
