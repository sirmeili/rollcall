# RollCall's front door

The Rust side of the server. The program, `rollcall`, is the Docker image's entrypoint: it listens on the server's port, keeps the database's tables up to date, serves the web app and the API docs, answers the API and the MCP endpoint, and runs the Python server ([server/](../server/README.md)) as its child process, which checks the settings as it starts. The server moves here one part at a time ([ADR 0033](../docs/adr/0033-the-server-moves-to-rust.md)); [ADR 0034](../docs/adr/0034-two-processes-behind-a-rust-front-door.md) explains the two processes. See the [repository README](../README.md) for the project overview.

## Development

It needs Linux. On Windows, run everything in a container: see [On Windows](#on-windows).

[rustup](https://rustup.rs) installs the compiler that `rust-toolchain.toml` pins. OpenSSL's headers come from the system (`libssl-dev` and `pkg-config` on Debian). The other tools, at the versions CI uses:

```sh
cargo install --locked cargo-nextest@0.9.154 cargo-llvm-cov@0.9.4 cargo-deny@0.22.3
cargo install --locked sqlx-cli@0.9.1 --no-default-features --features sqlite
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
sh dev/refresh-queries.sh --check                      # The saved queries match the code and the migrations
cargo llvm-cov nextest --locked --fail-under-lines 90  # Run tests with the 90% coverage gate
```

Inner loop, with coverage off: `cargo nextest run --locked <part of a test's name>`, or `--test connections` for one file in `tests/`. With no name it runs every test.

Changed-file coverage, without the 90% gate: `cargo llvm-cov nextest --locked --show-missing-lines`, with the same choice of tests. It lists every file; read the changed ones.

### Run the whole server

From `server/`, with your settings ([docs/configuration.md](../docs/configuration.md)) in the environment or `server/.env`:

```sh
sh ../server-rs/dev/run.sh --listen 127.0.0.1:8000
```

That builds the front door and starts it with the Python server behind it, as in the image. `--listen <address:port> -- <command>` runs another command in place of the Python server; it is given `--uds <socket>`. `--migrate-only` makes the database, or brings it up to date, and ends; the browser tests use it.

### The command-line tools

`rc-sim`, `rc-fakeprinter`, `rc-printer`, `rc-ha` and `rc-admin` are the same program under other names: in the image each is a link to `rollcall`. To build it and run one, from any folder:

```sh
sh ../server-rs/dev/run-tool.sh rc-sim generate black.bin
```

[server/README.md](../server/README.md#scan-simulator) says what each does. The names, options, output and exit codes are part of what a tool promises, so `tests/rc_sim.rs` and the files beside it hold them.

### Queries

sqlx checks every query against the database's tables when the code is compiled. What it needs to know is saved in `.sqlx/`, so that compiling needs no database. After changing a query in `src/` or adding a migration, save it again with `sh dev/refresh-queries.sh` and commit the result.

### API docs

`src/api_docs/openapi.json` describes the whole API, and is served as it is, without its spaces.

To change what a route takes or gives, change the document too, by hand. `tests/api_docs.rs` fails if a route it describes isn't there.

### MCP tools

A tool does what one route of the API does, by calling the same code ([ADR 0027](../docs/adr/0027-mcp-tools-call-the-rest-services-in-process-listed-by-role.md)). To add one, describe it in `src/mcp/tools.json`, write what it does in `src/mcp/reads.rs` or `src/mcp/requests.rs`, and add it to the list in `src/mcp/tools.rs` with the role that the route needs.

### Migrations

The database's tables are made by the migrations in `migrations/`, which are compiled into the program and run when it starts (`src/schema.rs`). The first is release 1.4.0's schema; a database made by 1.4.0 has it already, and one from an earlier release is refused.

To change the tables, add `migrations/<next number>_<what it does>.sql`, change `../server/src/rollcall/db/models.py` to match, save the queries again, and run `uv run pytest tests/db --no-cov` in `server/`. Never edit a migration that has been merged, not even a comment or a space: sqlx keeps a checksum of each in the database, and refuses to start when one differs.

## On Windows

`dev/Dockerfile` holds the compiler and the tools. Build it once, and again when it changes (it compiles the tools, which takes several minutes). From the repository root, in PowerShell:

```powershell
docker build -t rollcall-rust-dev server-rs/dev
docker run --rm -it -v "${PWD}:/repo" -v rollcall-rust-cargo:/usr/local/cargo/registry -v rollcall-rust-target:/target -v rollcall-rust-venv:/venv rollcall-rust-dev bash
```

That opens a shell in `server-rs/`, with the Python server's environment already on the `PATH`. Run `uv sync --locked --directory ../server` there once, then any command above. To run one command without a shell, put it in place of `-it` and `bash`: `docker run --rm -v … rollcall-rust-dev cargo nextest run --locked`.

The volumes keep the downloaded crates, the compiled code and the Python environment between runs.

To run the whole server, for the web app's `npm run dev` or a phone:

```powershell
docker run --rm -it -p 8000:8000 -v "${PWD}:/repo" -v rollcall-rust-cargo:/usr/local/cargo/registry -v rollcall-rust-target:/target -v rollcall-rust-venv:/venv -v rollcall-rust-data:/data -e DATABASE_URL=sqlite:////data/rollcall.db -w /repo/server rollcall-rust-dev sh ../server-rs/dev/run.sh --listen 0.0.0.0:8000
```

It reads `server/.env`. Its database is on a volume, because SQLite can't share a file between two processes on a Windows disk seen through Docker. Every client seems to come from Docker's own network, so all of them count as on the LAN.

To run one of the command-line tools, mount what it reads, and give it the variables it needs. This computer is `host.docker.internal` to it:

```powershell
docker run --rm -it -v "${PWD}:/repo" -v rollcall-rust-cargo:/usr/local/cargo/registry -v rollcall-rust-target:/target -v C:\tag-dumps:/tag-dumps:ro -e RC_SERVER=http://host.docker.internal:8000 -e RC_TOKEN -e RC_DEVICE_ID -w /repo/server rollcall-rust-dev sh ../server-rs/dev/run-tool.sh rc-sim scan /tag-dumps/roll1.zip
```

`rc-printer`, `rc-ha` and `rc-sim check-salt` read the settings saved in the app when they can see the server's database: add `-v rollcall-rust-data:/data -e DATABASE_URL=sqlite:////data/rollcall.db` for the one above. `rc-fakeprinter` finds the broker with `--host host.docker.internal`.

## Tests

The tests in `tests/` are black-box tests: each starts the real program, with the Python server behind it, on a database of its own, and calls it over HTTP.

```rust
let server = Server::start();                         // both processes, on a new database
server.sql("INSERT INTO ...").await;                  // seed it, in plain SQL
let viewer = server.machine_token("viewer").await;    // someone to call as
let answer = send(server.get("/api/v1/spools").bearer_auth(&viewer)).await;
assert_json_snapshot!(answer.json());                 // compare with tests/snapshots/
```

Both processes are stopped, and the database deleted, when `server` goes out of scope, also when the test fails. Tests run at the same time, each with its own port. One takes about 2 seconds, nearly all of it Python starting. Before the first, `tests/prepare-python-server.sh` spends some seconds on making that start faster.

**A route that changes something.** `server.write(method, path, &session)` is a request from the web app, with the session's cookie and the header every write needs. What all such routes share, from the roles to the text about a refused field, is tested once, in `tests/writing.rs`; a route's own file tests only what is its own.

**Time passing.** Tests of what happens after minutes or days don't start the program. `InProcess::start()` calls the routes in the test's own process, with no Python server, and with a clock that moves only when the test says so:

```rust
let app = InProcess::start().await;
app.clock.pass(Duration::minutes(15));
```

`src/main.rs` always uses the machine's clock; nothing in the environment or a request changes it.

**Mail and push.** The server sends its email and phone notifications to fakes that run in the test:

```rust
let (mail, push) = (FakeMail::start(), FakePush::start());
let server = Server::start_with(&[mail.settings(), push.settings()].concat());
let phone = WebPushPhone::new("pixel", &push);        // or FcmPhone, with a ServiceAccount's settings
phone.register(&server, "viewer").await;              // a user the test has made
mail.refuse(Refuse::Login, 1);                        // fail the next email
push.reply(&[Reply::Status(410), Reply::Silence]);    // and the next two messages
let [email] = mail.wait_for().await;                  // exactly one, also if sent in the background
let [message] = push.wait_for().await;
phone.decrypt(&message);                              // the payload, as JSON
```

`FakePush` also stands in for FCM and Google's OAuth token endpoint. Two settings point the server at it, `TEST_FCM_URL` and `TEST_OAUTH_URL`. They are for tests only, so `docs/configuration.md` leaves them out.

**The catalog's sources.** `FakeCatalog` stands in for the Open Filament Database and for BambuStudio's list on GitHub, so no test contacts them. `TEST_OFDB_URL` and `TEST_BAMBUSTUDIO_URL` point the server at it, for tests only too.

**A printer.** `FakeBroker` is a printer's MQTT server, with a certificate of its own:

```rust
let broker = FakeBroker::start();
let server = Server::start_with(&[("PRINTERS", &broker.printers("P1S", "FAKE01"))]);
broker.answer_pushall("FAKE01", &full_report);        // whenever the server asks for one
broker.wait_for_subscriber("device/FAKE01/report").await;
broker.publish("device/FAKE01/report", &change);      // a report now
broker.hang_up();                                     // the printer is turned off
```

**The command-line tools.** `Tool` runs one as a process: `Tool::new("rc-sim", folder).arguments(&["scan", "t.bin"]).set("RC_TOKEN", token).run()` gives its exit code and output. `SavedDatabase` is what it can read: a server's database and settings key, without the server. `Terminal` runs one on a terminal of its own, for one that asks for a password: `terminal.wait_for("Password: ")`, then `terminal.type_line(..)`; `without_terminal(..)` runs it with no terminal at all.

**Snapshots.** `assert_json_snapshot!` compares an answer with a file in `tests/snapshots/`. A new or different answer fails the test and is saved beside it as `.snap.new` (not on CI). If it is right, rename it to `.snap` and commit it. Most were made with the Python server answering: an answer that changes is a change for the clients.

## Where things are

| File | What it does |
| --- | --- |
| `src/main.rs` | Starts everything, and stops it in order |
| `src/options.rs` | The command line |
| `src/python_server.rs`, `src/backoff.rs` | The Python server's process: starting, starting again, stopping |
| `src/connections.rs` | Clients' connections |
| `src/app.rs` | The routes |
| `src/unrouted.rs`, `src/paths.rs` | Any other request: the web app and unknown paths; how a path is read |
| `src/ranges.rs` | The parts of a file that a request asks for |
| `src/web_app/` | The built web app: its files, its pages and their Content Security Policy |
| `src/api_docs/` | The OpenAPI document and the pages that show it |
| `src/mcp/` | The MCP endpoint and its tools (ADR-0027) |
| `src/ask_python.rs` | Asking the Python server something |
| `src/client.rs`, `src/headers.rs`, `src/body.rs` | A request's client, headers and body |
| `src/health.rs`, `src/version.rs` | Health |
| `src/scans/` | Scans: what one does, and what the scanner is told |
| `src/spools/`, `src/products/`, `src/inventory.rs` | The stock: the spool list, one spool, the products and their spool counts, and changing them by hand |
| `src/stock.rs` | A change to the stock, and what reacts to it in the same transaction (ADR-0020) |
| `src/events/` | The event log: what a spool's events come to, adding one, undoing one, and Activity (ADR-0001) |
| `src/review/` | Review, and dealing with what it shows |
| `src/catalog/` | The catalog: downloading its two files, checking and storing them, its schedule and status, and reading it with what the household owns (ADR-0016) |
| `src/shopping_list/` | The shopping list: what to buy and why, changing it by hand, suggestions, spools on order that arrive, and possible duplicates (ADR-0021) |
| `src/notifications/` | Telling users that something happened: who is told, by email and on their phones. A suggestion, a new request, a request's moves and new photos, Low stock, Nearly out and Almost gone, and a failed backup are here |
| `src/poll.rs` | The database poll (ADR-0009): every 5 seconds, what changed in the stock, told to people and to Home Assistant |
| `src/home_assistant/` | Home Assistant: the entities over MQTT, the events through its REST API, their settings and the Settings page's Test |
| `src/stats/` | Stats: grams used (ADR-0029), their cost, whose use it is, and how long spools stay open |
| `src/print_requests/` | Print requests: who may do what (ADR-0017), submitting, editing, moving and reading them, their model files, their holds, the photos of their prints, fixing their print jobs, collections (ADR-0031), and what they do when the stock changes. The rest of the server uses only what the module offers (ADR-0014, ADR-0020, ADR-0023). What the printers' print jobs do to them is in `from_printers.rs` |
| `src/print_jobs/` | The print jobs that the printers recorded: what each used of each spool, set by hand or estimated, the Printer page's list of them, and whose use each is |
| `src/print_requests/model_reader/` | Reading a 3MF, which comes from anybody: its zip and its XML, within limits on size, number and time |
| `src/pictures/` | Checking a picture that someone uploads, and making the server's own copies of it, without its metadata |
| `src/holds.rs`, `src/tags.rs`, `src/made_by.rs`, `src/pages.rs` | What several of those share: grams held, tags, who did something, a page of a list |
| `src/accounts/` | Signing in, a user's own account, the Users page, machine tokens and first-start setup |
| `src/callers/` | Who is asking, and what they may do: sessions, tokens and roles |
| `src/sent.rs`, `src/fields.rs`, `src/values.rs`, `src/json.rs` | What a write is sent: its body, and its fields, checked as FastAPI does |
| `src/networks.rs` | The client's address, and whether it is on the LAN |
| `src/around.rs`, `src/answers.rs` | What every Rust route's answers share: headers, limits and refusals |
| `src/query.rs`, `src/numbers.rs`, `src/spaces.rs`, `src/times.rs`, `src/dates.rs`, `src/values.rs`, `src/hash.rs` | Reading and writing values as Python does |
| `src/clock.rs`, `src/random.rs`, `src/passwords.rs` | The clock, random bytes and tokens, and password hashes |
| `src/tools/` | The command-line tools: `rc_sim/`, `rc_printer/`, `rc_ha.rs`, `rc_fakeprinter.rs` and `rc_admin/`, and what they share, such as reading their options as Python's argparse did |
| `src/backups.rs`, `src/nightly_backups.rs` | Backups of the database: taking one while the server uses it, keeping the newest 14, and doing that every night |
| `src/daily.rs` | Waiting for an hour of the day, for the backups and the catalog's syncs |
| `src/decoder/` | Reading Bambu tags, and making synthetic ones |
| `src/colors.rs` | How different two colors look |
| `src/printer/`, `src/mqtt.rs` | The printer link: connecting to a printer with a pinned certificate, reading its reports, keeping its AMS slots, spools and print jobs up to date, the Devices page's printers, the Printer page's live state, and the printers in `PRINTERS`; the MQTT client, which Home Assistant's link uses too |
| `src/sealed.rs` | Sealing and opening the secrets saved in the app |
| `src/python.rs` | Writing values and errors as Python does, for the tools' output and Home Assistant |
| `src/database.rs` | Opening the database, and writing to it |
| `src/schema.rs`, `migrations/`, `build.rs` | The database's tables: making them, taking over 1.4.0's, refusing any other |
| `src/old_name.rs` | The move from the database's old name, `filament.db` |
| `src/settings.rs`, `src/variables.rs` | The settings, from the environment and `.env` |
| `src/app_settings/` | The Settings page: what each setting takes, reading and saving them |
| `src/saved.rs` | A single saved setting, for the code that needs one |
| `src/devices/` | Scanners and phones: adding and revoking them, a user's own phone, and what each does with its token |
| `src/push/` | Phone notifications: the VAPID keys, registering a phone, Web Push and FCM, what one says, sending it, and dropping the phones that stopped working |
| `src/mail/` | Sending email: the message, the mail server, and the test email |
| `src/queue.rs` | The list of emails or phone notifications to send, with its retries |
| `src/cooldown.rs` | One attempt per gap, for the test email and the test notification |
| `.sqlx/`, `dev/refresh-queries.sh` | What the compiler knows about the queries |
| `tests/support/`, `tests/seeds/` | Starting the server for a test, the callers, the data, and the fakes for mail, push, printers and the catalog's sources |
| `tests/health.rs`, `tests/spool_list.rs`, `tests/stock.rs`, `tests/activity.rs`, `tests/stats.rs` | Those routes |
| `tests/scans.rs`, `tests/spool_edits.rs`, `tests/product_edits.rs`, `tests/undo.rs`, `tests/review_writes.rs`, `tests/duplicates.rs` | Changes to the stock |
| `tests/catalog.rs`, `tests/catalog_links.rs`, `tests/catalog_sync.rs` | The catalog, the links a sync makes, and Refresh now |
| `tests/nightly_backups.rs`, `tests/backup_schedule.rs` | The nightly backups: one at a real 03:00 and who is told that it failed, and several nights with a clock the test moves |
| `tests/catalog_schedule.rs` | When the catalog syncs by itself, with a clock the test moves |
| `tests/shopping_list.rs`, `tests/suggestions.rs` | The shopping list, and suggestions with who is told of one |
| `tests/reaction.rs`, `tests/stock_news.rs` | What follows from a change to the stock: the print requests that wait for filament, and who is told of it |
| `tests/stock_notifications.rs`, `tests/stock_watch.rs` | Low stock, Nearly out and Almost gone: what they say, and who is told when, with a clock the test moves |
| `tests/home_assistant.rs`, `tests/home_assistant_settings.rs`, `tests/home_assistant_timing.rs` | Home Assistant's entities and events, its settings and their Test, and the links' retries with a clock the test moves |
| `tests/request_access.rs`, `tests/request_submitting.rs`, `tests/request_list.rs`, `tests/request_detail.rs`, `tests/request_moves.rs`, `tests/request_holds.rs`, `tests/next_to_print.rs`, `tests/request_notifications.rs`, `tests/request_photos.rs` | Print requests |
| `tests/print_job_fixes.rs`, `tests/print_job_list.rs`, `tests/collections.rs` | Print jobs, what they used and whose use they are, and collections |
| `tests/request_pictures.rs`, `tests/pictures/` | What is kept of an uploaded photo, and unusual pictures to upload |
| `tests/module_boundary.rs` | What the rest of the server uses of print requests |
| `tests/settings.rs`, `tests/snapshots/` | The settings, and the answers they must keep giving |
| `tests/mail_queue.rs` | Emails tried again, and a message with images, with a clock the test moves |
| `tests/devices.rs`, `tests/push_registration.rs` | Scanners and phones, and a phone registering for phone notifications |
| `tests/push_queue.rs` | Phone notifications tried again, access tokens, and phones that stopped working, with a clock the test moves |
| `tests/email.rs`, `tests/phone_notifications.rs` | The test email and the test notification, as the mail server and the push services receive them |
| `tests/sign_in.rs`, `tests/account.rs`, `tests/users.rs`, `tests/machine_tokens.rs`, `tests/first_start.rs` | `src/accounts/` |
| `tests/writing.rs` | Who may use a route that changes something, and what it says about a body it refuses |
| `tests/time_passing.rs` | Sessions, last uses and throttles, with a clock the test moves |
| `tests/shared_state.rs` | Sessions, tokens, saved settings, the email status and the key for phone notifications, the same for REST, MCP and the Python server |
| `tests/mcp_access.rs`, `tests/mcp_protocol.rs`, `tests/mcp_tools.rs`, `tests/mcp_requests.rs` | The MCP endpoint: who may use it, the protocol, and each tool |
| `tests/rc_sim.rs`, `tests/rc_fakeprinter.rs`, `tests/rc_printer.rs`, `tests/rc_ha.rs` | The command-line tools, run as processes |
| `tests/printer_link.rs`, `tests/printer_connection.rs` | The server's connection to a printer, and the tools' |
| `tests/printers.rs`, `tests/printer_ams.rs`, `tests/printer_jobs.rs`, `tests/printer_moves.rs`, `tests/reports/` | The Devices page's printers, what the AMS does to the stock, the print jobs a printer records, and what they do to print requests, played from real reports by the fake printer |
| `tests/printer_link_timing.rs` | The printer link over time, with a clock the test moves |
| `tests/web_app.rs`, `tests/api_docs.rs`, `tests/unknown_paths.rs` | The web app's files, the API docs, and paths and methods that no route has |
| `tests/reading.rs` | Who may read a route that Viewers can, and what surrounds its answer |
| `tests/connections.rs` | Clients' connections, byte for byte |
| `tests/schema.rs`, `tests/databases_of_1_4_0/` | The database's tables, and the databases those tests start from: what release 1.4.0 left, as SQL text |
| `tests/program.rs` | The program with the real Python server |
