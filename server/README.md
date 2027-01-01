# RollCall server

The server for RollCall: one Rust program, `rollcall`, and the Docker image it ships in. It answers the REST API and the MCP endpoint, serves the web app and the API docs, keeps the database, watches the printers and tells Home Assistant and people what changed. The command-line tools are the same program. See the [repository README](../README.md) for the project overview, and [ADR 0033](../docs/adr/0033-the-server-moves-to-rust.md) for why it is in Rust: up to release 1.4.0 it was in Python.

## Development

It needs Linux. On Windows, run everything in a container: see [On Windows](#on-windows).

[rustup](https://rustup.rs) installs the compiler that `rust-toolchain.toml` pins. OpenSSL's headers come from the system (`libssl-dev` and `pkg-config` on Debian). The other tools, at the versions CI uses:

```sh
cargo install --locked cargo-nextest@0.9.154 cargo-llvm-cov@0.9.4 cargo-deny@0.22.3
cargo install --locked sqlx-cli@0.9.1 --no-default-features --features sqlite
```

Run these from `server/` before requesting a review. CI runs the same checks on every PR that changes `server/`, and on every merge to `main`.

```sh
cargo fmt --check                                      # Check formatting (fix with cargo fmt)
cargo clippy --all-targets --locked -- -D warnings     # Lint
cargo deny --locked check                              # Known advisories, licences and sources
sh dev/refresh-queries.sh --check                      # The saved queries match the code and the migrations
cargo llvm-cov nextest --locked --fail-under-lines 90  # Run tests with the 90% coverage gate
```

Inner loop, with coverage off: `cargo nextest run --locked <part of a test's name>`, or `--test connections` for one file in `tests/`. With no name it runs every test.

Changed-file coverage, without the 90% gate: `cargo llvm-cov nextest --locked --show-missing-lines`, with the same choice of tests. It lists every file; read the changed ones.

### Run it from the code

From `server/`, with your settings ([docs/configuration.md](../docs/configuration.md)) in the environment or `server/.env`:

```sh
sh dev/run.sh --listen 127.0.0.1:8000
```

That builds the server and starts it. `--migrate-only` makes the database, or brings it up to date, and ends; the browser tests use it. `healthcheck` asks the server that listens on the same port whether it is well; the image's health check runs it. [Run it](#run-it) says more about what a running server needs.

### The command-line tools

`rc-sim`, `rc-fakeprinter`, `rc-printer`, `rc-ha` and `rc-admin` are the same program under other names: in the image each is a link to `rollcall`. To build it and run one, from `server/` or a folder beside it:

```sh
sh ../server/dev/run-tool.sh rc-sim generate black.bin
```

The sections below say what each does, from [Accounts](#accounts) to [Check a real printer](#check-a-real-printer). The names, options, output and exit codes are part of what a tool promises, so `tests/rc_sim.rs` and the files beside it hold them.

- Accounts: `sh dev/run-tool.sh rc-admin create-user <username> --role viewer|editor|admin [--requester]` (the password is prompted). Reset one with `sh dev/run-tool.sh rc-admin reset-password <username>`. On a new database, first-start setup also creates the first Admin from the web app, with the setup code the server logs at start. See [Accounts](#accounts).
- Scan simulator: `rc-sim scan <dump.bin|export.zip> --action lookup|received|opened|empty` and `rc-sim generate <out.bin>`. `rc-sim check-salt <dumps>` checks the key-derivation constant in use (saved on the Settings page, else `BAMBU_KDF_SALT`) against saved dumps without printing keys. It needs `RC_TOKEN` (a registered device token); see [Register a scanner](#register-a-scanner). Tag dumps never go in the repo.
- Real printer check: `rc-printer check [--dump <dump.zip>] [--save captures/<name>.jsonl]`, using the printers saved in the app (or `PRINTERS` from `server/.env`); see [Check a real printer](#check-a-real-printer). Captures stay out of the repo.
- Home Assistant check: `rc-ha check [--event]`, using the Home Assistant settings the server uses; see [Check against Home Assistant](#check-against-home-assistant). It prints counts and states only.
- Fake printer: `./fakeprinter/make-cert.sh`, then `docker compose -f fakeprinter/compose.yaml up -d --wait`, then `rc-fakeprinter --serial FAKE01 --report tests/reports/pushall.json` with `RC_ACCESS_CODE=fake-access-code`; see [Fake printer](#fake-printer).

In a running container: `docker compose exec rollcall rc-sim …`.

### Queries

sqlx checks every query against the database's tables when the code is compiled. What it needs to know is saved in `.sqlx/`, so that compiling needs no database. After changing a query in `src/` or adding a migration, save it again with `sh dev/refresh-queries.sh` and commit the result.

### API docs

`src/api_docs/openapi.json` describes the whole API, and is served as it is, without its spaces.

To change what a route takes or gives, change the document too, by hand. `tests/api_docs.rs` fails if a route it describes isn't there.

### MCP tools

A tool does what one route of the API does, by calling the same code ([ADR 0027](../docs/adr/0027-mcp-tools-call-the-rest-services-in-process-listed-by-role.md)). To add one, describe it in `src/mcp/tools.json`, write what it does in `src/mcp/reads.rs` or `src/mcp/requests.rs`, and add it to the list in `src/mcp/tools.rs` with the role that the route needs.

### Migrations

The database's tables are made by the migrations in `migrations/`, which are compiled into the program and run when it starts (`src/schema.rs`). The first is release 1.4.0's schema; a database made by 1.4.0 has it already, and one from an earlier release is refused.

To change the tables, add `migrations/<next number>_<what it does>.sql`, save the queries again, and run `cargo nextest run --locked --test schema`. Never edit a migration that has been merged, not even a comment or a space: sqlx keeps a checksum of each in the database, and refuses to start when one differs.

## On Windows

`dev/Dockerfile` holds the compiler and the tools. Build it once, and again when it changes (it compiles the tools, which takes several minutes). From the repository root, in PowerShell:

```powershell
docker build -t rollcall-rust-dev server/dev
docker run --rm -it -v "${PWD}:/repo" -v rollcall-rust-cargo:/usr/local/cargo/registry -v rollcall-rust-target:/target rollcall-rust-dev bash
```

That opens a shell in `server/`. Run any command above there. To run one command without a shell, put it in place of `-it` and `bash`: `docker run --rm -v … rollcall-rust-dev cargo nextest run --locked`.

The volumes keep the downloaded crates and the compiled code between runs.

To run the whole server, for the web app's `npm run dev` or a phone:

```powershell
docker run --rm -it -p 8000:8000 -v "${PWD}:/repo" -v rollcall-rust-cargo:/usr/local/cargo/registry -v rollcall-rust-target:/target -v rollcall-rust-data:/data -e DATABASE_URL=sqlite:////data/rollcall.db rollcall-rust-dev sh ../server/dev/run.sh --listen 0.0.0.0:8000
```

It reads `server/.env`. Its database is on a volume, because SQLite can't share a file between two processes on a Windows disk seen through Docker. Every client seems to come from Docker's own network, so all of them count as on the LAN.

To run one of the command-line tools, mount what it reads, and give it the variables it needs. This computer is `host.docker.internal` to it:

```powershell
docker run --rm -it -v "${PWD}:/repo" -v rollcall-rust-cargo:/usr/local/cargo/registry -v rollcall-rust-target:/target -v C:\tag-dumps:/tag-dumps:ro -e RC_SERVER=http://host.docker.internal:8000 -e RC_TOKEN -e RC_DEVICE_ID rollcall-rust-dev sh ../server/dev/run-tool.sh rc-sim scan /tag-dumps/roll1.zip
```

`rc-printer`, `rc-ha` and `rc-sim check-salt` read the settings saved in the app when they can see the server's database: add `-v rollcall-rust-data:/data -e DATABASE_URL=sqlite:////data/rollcall.db` for the one above. `rc-fakeprinter` finds the broker with `--host host.docker.internal`.

## Tests

The tests in `tests/` are black-box tests: each starts the real program on a database of its own, and calls it over HTTP.

```rust
let server = Server::start();                         // the program, on a new database
server.sql("INSERT INTO ...").await;                  // seed it, in plain SQL
let viewer = server.machine_token("viewer").await;    // someone to call as
let answer = send(server.get("/api/v1/spools").bearer_auth(&viewer)).await;
assert_json_snapshot!(answer.json());                 // compare with tests/snapshots/
```

The program is stopped, and the database deleted, when `server` goes out of scope, also when the test fails. Tests run at the same time, each with its own port.

**A route that changes something.** `server.write(method, path, &session)` is a request from the web app, with the session's cookie and the header every write needs. What all such routes share, from the roles to the text about a refused field, is tested once, in `tests/writing.rs`; a route's own file tests only what is its own.

**Time passing.** Tests of what happens after minutes or days don't start the program. `InProcess::start()` calls the routes in the test's own process, with a clock that moves only when the test says so:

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

**Snapshots.** `assert_json_snapshot!` compares an answer with a file in `tests/snapshots/`. A new or different answer fails the test and is saved beside it as `.snap.new` (not on CI). If it is right, rename it to `.snap` and commit it. Most were made by release 1.4.0's code, which was in Python: an answer that changes is a change for the clients.

### Tests of the image

`tests/image.rs` and `tests/upgrade.rs` run the Docker image with Docker Compose, so they are left out unless asked for. They need Docker, and ports 18000, 18010, 18011, 21883 and 21893. From `server/`, with the image built ([Docker](#docker)):

```sh
ROLLCALL_IMAGE=rollcall:test cargo nextest run --locked --run-ignored only --test image --test upgrade
```

- `ROLLCALL_IMAGE` is the image to test, `rollcall:test` if it isn't set.
- `PREVIOUS_IMAGE` is the image to upgrade from, such as the last release's. If it isn't set, it is the image to test.
- `ROLLCALL_EXPECTED_VERSION` is the version that the image must report, `dev` if it isn't set.

On Windows, run them in the container, with the computer's Docker:

```powershell
docker run --rm -v "${PWD}:/repo" -v rollcall-rust-cargo:/usr/local/cargo/registry -v rollcall-rust-target:/target -v /var/run/docker.sock:/var/run/docker.sock -e TEST_HOST=host.docker.internal -e ROLLCALL_IMAGE=rollcall:test rollcall-rust-dev cargo nextest run --locked --run-ignored only --test image --test upgrade
```

They remove their containers and volumes, also when they fail, and then print the containers' logs.

## Docker

Run these from the repository root (Docker with Compose v2). CI runs the same checks on every PR that changes the image (`Dockerfile`, `.dockerignore`, `server/`, `web/` or `deploy/`), and builds, checks and publishes the image on every merge to `main`.

- Build the image: `docker build -t rollcall:test .`
- Run it end to end, and the upgrade: see [Tests of the image](#tests-of-the-image).
- Scan the image before changing a base image digest: `docker scout cves --only-severity critical,high rollcall:test`. New base images follow the same rules as other dependencies (see [CODING_STANDARDS.md](../CODING_STANDARDS.md#dependencies)).
- Make a backup now: `sh dev/run-tool.sh rc-admin backup` (needs `BACKUP_DIR`), or `docker compose exec rollcall rc-admin backup` on the server. See [Backups](#backups).
- On a test server only, never the live server: `rc-admin restore --for-test <backups directory>` replaces the database with the newest backup and scrubs it. See [Restoring a backup](../docs/deploy.md#restoring-a-backup).
- Read every request's 3MF again with the current reader: `sh dev/run-tool.sh rc-admin reparse-model-files`, or `docker compose exec rollcall rc-admin reparse-model-files` on the server. See [Model file details](#model-file-details).

To run it on a server, see [docs/deploy.md](../docs/deploy.md).

## Run it

From `server/`, set an admin token and start the server. It makes its SQLite database in `data/`, or brings it up to date, on startup.

```powershell
$env:ADMIN_TOKEN = "choose-a-long-random-value"
sh dev/run.sh --listen 127.0.0.1:8000
```

This needs Rust and Linux. On Windows, run it in a container ([On Windows](#on-windows)).

This listens on `127.0.0.1` only, so other machines cannot reach it. For scanners and the phone app, which connect over the LAN, listen on every address:

```powershell
sh dev/run.sh --listen 0.0.0.0:8000
```

Settings can also go in `server/.env`; copy [`.env.example`](.env.example), which lists every one. `.env` is never committed.

If the web app has been built (`npm ci` and `npm run build` in `web/`), it is served at `http://localhost:8000/`; set `WEB_DIR` to serve a build from elsewhere. The API is under `http://localhost:8000/api/v1`, with interactive docs at `http://localhost:8000/docs`. The docs, the scanner routes and bearer tokens (device and admin) work only from the LAN (`TRUSTED_NETWORKS`, by default the private address ranges); from anywhere else they get 404 or 403.

## Accounts

The web app has no default account. Until an Admin exists, the server is open for **first-start setup**: each time it starts, it writes a new setup code to its log, like this:

```text
First-start setup is open. Open the web app from your LAN and enter the setup code: K7QM-X3RD-9PTA
```

Open the web app from the LAN; it shows a Setup page instead of the sign-in page. Enter the code, a username and a password (at least 12 characters), and, if `.env` does not set them, the time zone and the tag key constant (both optional, and both can be set later on the Settings page). Setup creates the Admin, signs them in and closes for good. Setup answers only from `TRUSTED_NETWORKS`, so it cannot be reached through the reverse proxy, and five wrong codes in 15 minutes lock it for a while. A restart makes a new code, and the old one stops working.

Or create the first Admin from `server/` instead, which also closes setup; the password is prompted, at least 12 characters:

```sh
sh dev/run-tool.sh rc-admin create-user frank --role admin
```

Admins add more users on the Users page or through the API (`/api/v1/users`). **Requester** is a permission on top of any role, not a role: a Requester submits print requests and edits their own while they are Submitted. Give it on the Users page, or when creating a user from the command line:

```sh
sh dev/run-tool.sh rc-admin create-user sam --role viewer --requester
```

If every Admin is locked out, `sh dev/run-tool.sh rc-admin reset-password <username>` sets a new password and signs that user out everywhere.

To sign in from PowerShell (the browser app comes later in M2):

```powershell
$body = '{"username": "frank", "password": "your password"}'
Invoke-RestMethod -Method Post -Uri http://localhost:8000/api/v1/auth/login -SessionVariable web `
    -Headers @{ "X-Requested-With" = "rollcall" } -ContentType application/json -Body $body
Invoke-RestMethod -Uri http://localhost:8000/api/v1/auth/me -WebSession $web
```

The session cookie is marked Secure. Browsers accept it over plain HTTP on `localhost`, but from another machine on the LAN over plain HTTP set `$env:COOKIE_SECURE = "false"` before starting the server (development only). Requests that change something with the cookie must send the `X-Requested-With: rollcall` header (the server also accepts `filament-tracker`, which phones not yet updated send; see [ADR-0026](../docs/adr/0026-old-and-new-token-prefixes-and-write-header-side-by-side.md)). Five failed sign-ins for one username, or twenty from one address, within 15 minutes give HTTP 429.

## Backups

With `BACKUP_DIR` set, the server copies its database there every night at 03:00 in its time zone (the one saved on the Settings page, else `TZ`), while it stays in use, and keeps the newest 14. Files are named by their UTC time, like `rollcall-20261110T090000Z.db`; older `filament-<time>.db` backups are listed and pruned with them. The settings key is never copied into them. `sh dev/run-tool.sh rc-admin backup` makes one at once. The Docker image sets `BACKUP_DIR=/backups`; see [docs/deploy.md](../docs/deploy.md) for restoring one.

Backups hold the database only. The model files and photos uploaded with print requests are kept beside the database, in a `request-files` folder next to the database file (`/data/request-files` in the Docker image), each under a random name ([ADR 0018](../docs/adr/0018-request-photos-are-files-beside-model-files.md)); [docs/deploy.md](../docs/deploy.md) shows how to copy them. A file or photo uploaded but never saved with a request is deleted once it is a day old, the next time anyone uploads one of the same kind.

## Model file details

A 3MF's details (its slicer, plates, model filaments and parts) are read once, when it is uploaded, and stored with the request; nothing is read when a page is viewed. To read every 3MF saved on a request again with the current reader, for requests saved before 3MFs were read or files read by an older version, run the command below. It uses the same reader as an upload.

```sh
sh dev/run-tool.sh rc-admin reparse-model-files
```

On the server, run `docker compose exec rollcall rc-admin reparse-model-files`. Each request's details are replaced. A filament choice assigned to a model filament the file no longer has loses its assignment; the others are kept. It prints how many files were read, partly read and unreadable, and how many are missing from the `request-files` folder:

- **read**: the details have no warnings
- **partly read**: the model was read, but the details have warnings, such as a project file that isn't sliced
- **unreadable**: the model couldn't be read, so the details are just that warning
- **missing**: the file isn't on disk; that request is left as it was

## Catalog

The server keeps a local **catalog** of Bambu Lab's colors, copied from the Open Filament Database (OFDB, MIT license), and a copy of BambuStudio's color code list (AGPL-3.0, downloaded, never stored in this repo), for the Catalog page (`GET /api/v1/catalog`, any signed-in user). The Settings page's Catalog card (Admin) sets the schedule, the similarity cutoff and the Store address, shows each source's last successful sync, last attempt and its result, and OFDB's dataset version (`GET /api/v1/catalog/sync`), and has **Refresh now** (`POST /api/v1/catalog/sync`).

- **Schedule**: `CATALOG_SYNC` is `daily` (the default) at 04:00 in the server's time zone, after the 03:00 backup; `weekly` at 04:00 on Mondays; or `off`. One run syncs both sources. A new install, or one whose BambuStudio list has never synced, syncs about a minute after it starts, unless syncing is off. A failure is retried at the next scheduled run. Changing it on the Settings page applies without a restart.
- **Bambu codes**: a catalog color's Bambu code is the article number on its OFDB sizes; a color whose sizes have none, or disagree, has none.
- **Catalog links**: each product can be linked to its catalog color. At the end of every run, whatever each source's result, and when a scan creates a product or fills in a provisional one, a product's tag IDs are looked up in BambuStudio's list (material ID `GFA00` and variant ID `A00-K0` are filament ID `GFA00` with BambuStudio color code `K0`), and that entry's Bambu code gives the catalog color. No entry, two entries, or a code no catalog color has, leaves no automatic link; names are never compared. Editors set or clear a manual link with the product update (`PATCH /api/v1/products/{id}`, `catalog_color`); a manual link wins, a sync never replaces it, and it follows OFDB's merges (`moved_from`). One whose color has left the catalog is kept as "No longer in the catalog". Links store OFDB's UUIDs ([ADR 0016](../docs/adr/0016-catalog-links-use-ofdb-uuids.md)).
- **Owned**: a catalog color is owned when a product linked to it has a Sealed or Open spool. Owned is worked out on each read, never stored.
- **Similar in-stock colors**: expanding a catalog color lists the products with a Sealed or Open spool whose color is within `SIMILARITY_CUTOFF` (ΔE, CIEDE2000; default 10), in any material, closest first, leaving out the products linked to that color. A product of a different material (compared exactly, so PLA-CF is not PLA) carries a warning; a multi-color catalog color gets no comparison.
- **Find in store**: the catalog read carries `STORE_ADDRESS` (default `https://us.store.bambulab.com`), and the web app links to its search for a color's Bambu code.
- **Out of date**: after 14 days of failed OFDB syncs since its last success, the Catalog page says the catalog may be out of date. BambuStudio's list doesn't count: a stale copy only delays new automatic links.

- **What it contacts**: `https://api.openfilamentdatabase.org/json/all.json.gz` and `https://raw.githubusercontent.com/bambulab/BambuStudio/master/resources/profiles/BBL/filament/filaments_color_codes.json`, and nothing else; with `CATALOG_SYNC=off`, only when an Admin presses Refresh now. Each asks whether its file changed since the copy in use, so an unchanged file costs one small request ("Not modified").
- **Bambu Lab only**: other brands in the export are dropped.
- **Failures keep the last copy**: a network error, an incomplete download, bad JSON, a changed shape or a missing field is recorded for that source with a short reason, and its copy stays as it was. Each source succeeds or fails on its own. Failures show only on the Settings page's Catalog card and, after 14 days of OFDB failures, the Catalog page; never in Review or Home Assistant.
- **One at a time**: Refresh now while a sync is running is refused, and nothing new starts.
- **Inventory untouched**: catalog links, and the names of products that gain one while they still have their default name, are the only product data a sync changes; it never changes other product fields, spools, tags or events, and makes no Review item or Home Assistant event.

## Behind a reverse proxy

To reach the web app from outside, put it behind an HTTPS reverse proxy and tell the server the proxy's address, so it trusts the proxy's `X-Forwarded-For` header and no one else's:

```powershell
$env:FORWARDED_ALLOW_IPS = "192.168.1.5"   # the proxy
$env:TRUSTED_NETWORKS = "192.168.1.0/24"   # optional: narrow the LAN
```

Clients coming through the proxy from the internet can sign in and use the web app, but bearer tokens, scanner routes and the API docs are refused for them. Forward only the web app and `/api/v1` from the proxy anyway.

## Machine tokens

Home Assistant and scripts use a machine token. An Admin makes one in the **Machine tokens** card on the Settings page: give it a name and a role (Viewer, Editor or Admin), and copy the token, which is shown only once. The server keeps only a hash of it. Each token acts with its role, works only from the LAN (`TRUSTED_NETWORKS`), cannot act as a scanner, and is refused as soon as it is revoked. The card shows when each token was last used (saved at most once a minute). Send it as a bearer token:

```powershell
$headers = @{ Authorization = "Bearer $env:RC_MACHINE_TOKEN" }
Invoke-RestMethod -Uri http://localhost:8000/api/v1/inventory -Headers $headers
```

Any token can read the Stats page's figures: `GET /api/v1/stats?from=2026-01-01&to=2026-12-31&group=month` gives grams used, filament cost and spools emptied per `day`, `week` or `month` in `TZ` (by default, the 12 months up to today), grams used and filament cost by product, by filament line and by material, and each person's grams used and filament cost (`by_person`: a job linked to a print request is its requester's, other jobs their person set by hand, else Unassigned, with `person` null), each with a `provisional` flag for figures that include spools still Open. A filament cost is a known cost in minor units of the currency (`known_minor`) plus the grams on spools with no price (`unpriced_grams`). A print request (`GET /api/v1/requests/{request_id}`) gives the same `filament_cost` for itself, added up over every attempt's print jobs (null until one has ended), and for each of its print jobs (null while it runs).
It also gives how long spools stay open: `open_durations`, each product's median days from Opened to Empty over its spools emptied in the range, with the spool count; and `open_now`, the spools Open now, oldest first, with days open.

Give each script its own token with the lowest role that does the job, so one can be revoked without breaking the others. `ADMIN_TOKEN` from `.env` keeps working as an Admin token, for setups made before machine tokens.

## Connect an agent (MCP)

Agents such as Claude Code reach RollCall through its MCP server at `/mcp` (stateless Streamable HTTP), in the same program as the REST API and always on. Make the agent its own machine token as above, with the lowest role that does the job (Viewer to only ask), then add the server to the agent from a computer on the LAN:

```powershell
claude mcp add --transport http rollcall http://rollcall.lan:8000/mcp --header "Authorization: Bearer $env:RC_MACHINE_TOKEN"
```

`/mcp` accepts only a machine token: no token, an unknown one or a revoked one gets 401, and the admin token or a scanner's gets 403, as does any token from outside `TRUSTED_NETWORKS`. Calls update the token's last used. The agent is offered only the tools its token's role may use over REST, and each tool returns the same JSON as the REST route it wraps (ADR-0027):

| Tool | Role | Gives |
| --- | --- | --- |
| `stock_lookup(query)` | Viewer | The products whose name, material or color has every word of `query`, each as `GET /api/v1/inventory` gives it: its ID, spool counts by spool state and available grams |
| `catalog_search(query)` | Viewer | `GET /api/v1/catalog` with only the catalog colors whose filament line, material, catalog name, Bambu code or hex codes have every word of `query`: each with its ID (`uuid`), catalog name, Bambu code and whether it is owned |
| `request_list(tab, status, mine)` | Editor | `GET /api/v1/requests` with the same filters: the print requests, in the Active or Closed tab's order |
| `request_get(request_id)` | Editor | `GET /api/v1/requests/{request_id}`: one print request with its filament choices and holds |
| `check_request(request_id)` | Editor | Built from `GET /api/v1/requests/{request_id}`, for each filament choice: grams wanted, grams held, grams short, covered and, when short, its product's available grams. No 3MF estimates |
| `shopping_list()` | Viewer | `GET /api/v1/shopping-list`: each shopping list item with its reasons and on order |
| `shopping_list_add(product_id \| catalog_color, spools)` | Editor | `POST /api/v1/shopping-list/hand-reasons`: adds the spools by hand, by the token, for a product or a catalog color (one with no linked product gets a provisional product), and gives the shopping list as it now stands |
| `printer_status()` | Editor | Each printer by name, as `GET /api/v1/printers/status` gives it: its link status, its current job and its AMS slots with the spool loaded in each |
| `request_set_status(request_id, from_status, to_status, note, grams)` | Editor | `POST /api/v1/requests/{request_id}/moves` without photos: moves the request, by the token, with the same allowed moves and required reasons (`note`); Approve, an Admin's, takes `grams` for each filament choice. Gives the request as it now stands |
| `hold_add(request_id, choice_id, from_status, spool_id, grams)` | Editor | `POST /api/v1/requests/{request_id}/choices/{choice_id}/holds`: holds grams of a spool for a filament choice, by the token |
| `hold_set(request_id, hold_id, from_status, spool_id, grams)` | Editor | `PUT /api/v1/requests/{request_id}/holds/{hold_id}`: replaces a hold with grams of a spool (its own to keep it), by the token |
| `hold_release(request_id, hold_id, from_status)` | Editor | `DELETE /api/v1/requests/{request_id}/holds/{hold_id}`: releases a hold, by the token |

An Editor or Admin machine token moves requests and changes holds as a person of its role does, recorded under its name, over REST as over MCP (ADR-0028). `from_status` is the request status the request was in when read; the change is refused if it has moved on.

To add a tool, see [MCP tools](#mcp-tools).

## Register a scanner

Every scanner, including the simulator, needs its own token. Register one on the Devices page, or with an Admin machine token or the admin token as below; the token in the reply is shown only once.

```powershell
$headers = @{ Authorization = "Bearer $env:ADMIN_TOKEN" }
$device = Invoke-RestMethod -Method Post -Uri http://localhost:8000/api/v1/devices `
    -Headers $headers -ContentType application/json -Body '{"id": "simulator", "name": "Simulator"}'
$env:RC_TOKEN = $device.token
$env:RC_DEVICE_ID = "simulator"
```

To revoke it later: `Invoke-RestMethod -Method Post -Uri http://localhost:8000/api/v1/devices/simulator/revoke -Headers $headers`. Once revoked, a device that has no history (no event names it) can be deleted, and it pairs again as a new device: `Invoke-RestMethod -Method Delete -Uri http://localhost:8000/api/v1/devices/simulator -Headers $headers`. A device with history stays listed.

On the Devices page, registering a scanner or rotating its token also offers a QR code for the phone app, holding the server address and the token. The address defaults to the one in the browser and can be changed first.

## Tag key constant

Scanners and the phone app read tags with keys derived from each tag's UID and a published constant. The server keeps the constant (hex) in the **Scanners** group of the Settings page, stored encrypted, with `BAMBU_KDF_SALT` in `.env` as the starting value, and hands it to a device at `GET /api/v1/devices/provisioning` (device token, LAN only). It is not generated: it is the constant documented by the Bambu Research Group's RFID-Tag-Guide, and it is never committed. Save it on the Settings page (or put it in `.env`), then check the one in use against your own dumps, which still hold the real keys:

```sh
rc-sim check-salt /tag-dumps/*.zip
```

It prints how many of each dump's 16 sector keys the constant reproduces, and nothing else.

## Scan simulator

`rc-sim` sends scans exactly as a scanner would. It reads the server from `RC_SERVER` (default `http://localhost:8000`), the token from `RC_TOKEN` and the device ID from `RC_DEVICE_ID`.

Scan your own tags from BambuTagScanner exports (the ZIP from its Export button, or the `.bin` inside it). Keep dumps outside the repo: they contain tag UIDs and keys. The simulator drops the sector trailers, which hold the keys, before sending, and masks the tag UID in file names it prints.

```sh
rc-sim scan /tag-dumps/roll1.zip                      # lookup: what is this spool?
rc-sim scan /tag-dumps/roll1.zip --action received    # New
rc-sim scan /tag-dumps/*.zip --action received        # several at once
rc-sim scan /tag-dumps/roll1.zip --action opened --at 2026-11-01T09:00:00-05:00
```

Without real dumps, generate synthetic tags. A generated file is one spool: scan the same file again to move it through its life.

```sh
rc-sim generate black.bin
rc-sim generate white-matte.bin --color FFFFFFFF --detailed-type "PLA Matte"
rc-sim scan black.bin --action opened
```

Each scan prints the feedback code, product, spool number (or "new spool"), state, the three soft-key choices and the suggested action. Add `--json` for the full server response, or `--event-id <uuid>` to resend the same event and test retries. Actions: `lookup` (default), `received`, `opened`, `empty`.

## Printers

The server watches each printer over MQTT and keeps the AMS slots and spools up to date. Admins add, edit, test and remove printers on the **Devices** page: a name, the address and port (default 8883), the serial and the access code, all on the printer's screen under the network settings. The access code is stored encrypted with the settings key and never shown again; leave its box empty when editing to keep it. **Test** connects once with the values in the boxes and says whether it worked. Saving reconnects only that printer, and removing one forgets it and its AMS slots (its events stay).

`PRINTERS` in `.env` can add printers too, as a JSON list (`port` is optional):

```powershell
$env:PRINTERS = '[{"name": "P1S", "host": "192.168.1.40", "serial": "01P00A123456789", "access_code": "12345678"}]'
```

Each serial is added once, the first time the server sees it; after that the printer is edited (or removed) in the app, and a restart does not bring it back. Put `PRINTERS` in `.env` rather than typing it into a shared shell: it holds the access code, and `.env` is never committed.

- **Certificate pin**: on the first connection the server stores the SHA-256 fingerprint of the printer's TLS certificate, and from then on talks only to that certificate. Changing the address keeps the pin. If the printer's certificate changes (for example after a firmware update), the printer shows a pin mismatch and an admin forgets the pin from the Devices page. **Test** checks the certificate against the pin before it sends the access code.
- **MQTT proxy**: to stay under the printer's connection limit, point `host` and `port` at a proxy such as `bambu-mqtt-proxy`, and use the proxy's alias as `serial` if it renames the printer. The pin is then the proxy's certificate.

## Home Assistant

The server publishes Home Assistant entities through MQTT discovery, under one device, **RollCall**:

- **Total spools** (sealed and open, not empty), **Total open** and **Total sealed**;
- **Low filament**: on while any product's sealed count is at or below its low-stock threshold (set on the Products page; 0 turns it off). Its `products` attribute lists the low products with their name, type, color, sealed count, threshold and spools on order (`on_order`), and `count` says how many;
- **Items in review**: the Review page's count: flagged events, unidentified tags, likely-empty suggestions and possible duplicates;
- ***Printer name* request**, one per printer: the title of the request one of the printer's print jobs is printing, or `None`, with the requester, "*k* of *N* printed", the priority and a link to the request (when `PUBLIC_URL` is set) as attributes. A removed printer's sensor is removed. [docs/home-assistant/](../docs/home-assistant/README.md) lists every entity.

The entities use the `rollcall` node (their discovery topics, unique IDs and the `rollcall/status` availability topic). Entities from an earlier version of the server (such as per-product sensors, or anything under the old `filament_tracker` node) are removed automatically: on every connect the server clears what is still retained there.

Set the broker on the **Settings** page (Admin), or in `server/.env`:

```sh
MQTT_URL=mqtt://homeassistant.local:1883   # Home Assistant's address, for the Mosquitto add-on
MQTT_USER=rollcall
MQTT_PASSWORD=...
```

- **The MQTT user**: the Mosquitto add-on accepts Home Assistant users (create one under Settings → People, for example `rollcall`) or the logins in the add-on's configuration.
- **Updates**: changes reach Home Assistant within about 5 seconds, whatever made them (a scanner, the phone, the web app or the printer).
- **Unavailable**: while the server is stopped or cannot reach the broker, the entities show as unavailable.
- **Home Assistant restarts**: everything is published again when Home Assistant restarts.
- **Status**: `GET /api/v1/health` reports the link as `off`, `connecting`, `connected` or `disconnected`.

The password is never logged or shown, and `MQTT_URL` must not contain it. Use `mqtts://` for a broker with a certificate the server's system trusts.

### Events for automations

With these set (on the Settings page or in `server/.env`), the server also fires Home Assistant events:

```sh
HA_URL=http://homeassistant.local:8123
HA_TOKEN=...   # a long-lived access token: your Home Assistant profile → Security
```

- `rollcall_spool_received`, `rollcall_spool_opened` and `rollcall_spool_emptied`, for every such action from any source, with the spool, product, type, color, new state, source and time in the event data.
- `rollcall_low_stock`, once when a product goes low, with its name, type, color, sealed count, threshold and spools on order (`on_order`).

Only actions after the server starts are fired (a restart replays nothing), within about 5 seconds. An action undone before then is not fired. A failed request is retried three times and then dropped with a warning in the log; `GET /api/v1/health` reports events as `off`, `ready` or `failing`. The token is never logged, and redirects are not followed so it only goes to `HA_URL`.

To see them, open Developer tools → Events in Home Assistant, listen to `rollcall_low_stock` (or another), and record an action.

### The Settings page

Admins can set everything above on the **Settings** page, without restarting the server. The page also has a **General** group (the time zone every time in the web app is shown in, `TZ`, `UTC` by default; and how long a sign-in lasts, `SESSION_DAYS`, which applies from the next sign-in) and a **Scanners** group (the tag key constant), which work the same way:

- **Where values come from**: each one is labelled **From .env**, **Saved here** or **Default**. A value saved on the page is used instead of the `.env` one; **Use the .env value** goes back to it. An empty value saved on the page turns that setting off, even if `.env` sets it.
- **Passwords and tokens** are stored encrypted and never shown again. Leave the box empty to keep the saved one; **Clear** removes it.
- **Save** applies at once: the server reconnects to the broker and starts sending events with the new values.
- **Test** tries the values in the boxes (saved or not) once, and says only whether it worked: connected, unreachable, refused or an error.

Secrets are encrypted with a key from `SETTINGS_KEY`, or else from `data/settings.key`, which the server creates beside the database on first start. Back the key up with the database, or set `SETTINGS_KEY` instead, so the key is not stored next to the data it protects. A database restored without its key keeps everything except the saved secrets, which the Settings page then asks for again.

**Example automation**: [docs/home-assistant/low-stock-automation.yaml](../docs/home-assistant/low-stock-automation.yaml) adds a low product to Home Assistant's shopping list and notifies your phone. Paste it into a new automation's YAML editor, set your phone's notify action, save, and give it the `Claude` label. RollCall also has its own shopping list (the Shopping list page), which covers print requests short of filament as well as low stock, so you can keep either list or both.

## Check against Home Assistant

`rc-ha check` compares what the server published with what Home Assistant shows. It uses the settings the server uses (a value saved on the Settings page wins over `server/.env`), reading them from the server's database and key without changing either, so the server can keep running.

```sh
rc-ha check            # add --event to fire one rollcall_check event
```

[The command-line tools](#the-command-line-tools) shows how to run it, and the image has it (`docker compose exec rollcall rc-ha check`).

- **Broker**: connects with the MQTT user, then lists the five discovery messages, how many printer request sensors there are, any old ones still retained, availability, and the published totals and low filament.
- **Home Assistant**: checks the token, then shows each of the five entities and whether it matches what the broker holds. A value changed in the last few seconds may still be on its way; run it again.
- It prints counts and states only, never the broker or Home Assistant address, the user name, the password or the token. It exits with 1 when anything is marked as a problem.

Checklist before a release that changes the Home Assistant link:

1. `rc-ha check` passes with no problems.
2. In Home Assistant, Settings → Devices & services → Devices shows **RollCall** with its five entities (one of them **Items in review**) and a ***Printer name* request** sensor per printer, and no second device or leftover entities from the old `filament_tracker` node.
3. Record an action (a scan, the phone or the web app): the totals change in Home Assistant within about 5 seconds.
4. Stop the server: the entities show as unavailable. Start it: they come back.
5. Restart Home Assistant: the entities come back with their values without restarting the server.
6. Developer tools → Events, listening to `rollcall_spool_opened` (and the others; the listener takes an exact event name, or `*` for every event, not a pattern such as `rollcall_*`): each action fires one event with the spool, product, color and source. `rc-ha check --event` fires `rollcall_check`.
7. Set a product's low-stock threshold to its sealed count: `rollcall_low_stock` fires once, Low filament turns on and lists it, and the example automation adds it to the shopping list and notifies the phone. Put the threshold back.
8. Mark a request Next to print and start a print on that printer: within about 5 seconds its ***Printer name* request** sensor shows the request's title, with the requester, "0 of *N* printed", the priority and the link. When the print ends it shows `None`.
9. On the Settings page, **Test** reports both links working; with a wrong password typed in, it reports the broker refused it. **Save** a change and the link reconnects without a restart.

## Email

RollCall emails users through your mail provider's SMTP server. Set it in the **Email** group of the Settings page (Admin), or in `server/.env` (see [docs/configuration.md](../docs/configuration.md)): the host, port, security (`starttls`, `tls` or `none`), user, password and from address, and the Public URL that links in emails use. With no host, email is off.

- **Addresses**: each user adds their own address on the Account page, and an Admin can set anyone's on the Users page. Addresses are optional and never verified.
- **Notification settings**: each user chooses which notifications they get by email in the Notifications list on their Account page; nobody else can change them. The kinds a user can choose depend on their role and Requester (`src/accounts/notifications.rs`), and one resolver (`src/notifications/recipients.rs`) decides who is told: role, their choice or the default, a disabled account, and never about what they did themselves.
- **Low stock**: the database poll, which runs every 5 seconds whether or not Home Assistant is set up, emails once each time a product goes from not low to low stock, linking to Inventory searched for it. A restart tells nobody: the first poll after start only records which products are low.
- **Send test email** sends to the signed-in Admin's own address with the saved settings and shows the result. The server allows one test every 30 seconds.
- **In the background**: emails are handed to a background sender, so nothing waits for the mail server. A failed send is retried 3 times over about 15 minutes, then logged and dropped. Emails still waiting are lost on a restart. The Email group shows the last success and the last failure.
- The password is stored encrypted, and never shown or logged. Errors are short descriptions such as "The mail server refused the user name or password", never the mail server's own text.

## Phone notifications

The server also sends each notification to the phones of the people told about it: a Web Push (RFC 8030), encrypted for each phone (RFC 8291) and signed with the server's VAPID key (RFC 8292), carrying the kind, the email's subject and sentence, and the path of the page it is about. Done and New photo also carry `photo`, the API path of the first photo the email shows (`/api/v1/requests/{id}/photos/{photo_id}`), which the phone downloads with its signed-in session and shows; like any photo, it is served only to someone who can see the request. Each user chooses them with the Phone switch beside each Email switch in the Notifications list on Account; Phone is on by default for every kind their role can see. The same resolver as for email decides who is told.

- **Only a user's own phones**: a phone set up by signing in registers its push endpoint with the signed-in session (`PUT /api/v1/push/devices/{device_id}`, with the VAPID public key from `GET /api/v1/push/config`), from anywhere, not only the LAN. Only a phone that belongs to the signed-in user and isn't revoked is accepted; a shared phone, another user's or a revoked one answers 404, and a device token alone is refused. `DELETE` on the same path removes it. Revoking, unlinking or deleting a phone drops its endpoint, and a disabled user's phones get nothing.
- **Away from home**: a user's phone that can't send its heartbeat, because it is off the LAN, reports its app version with the signed-in session (`POST /api/v1/devices/mine/{device_id}/seen`, with `{"app_version": "…"}`). A 204 tells it that it is a user's phone, so it registers; the version shows on the Devices page, and the newest report wins. The same phones answer 404 as above. It never marks the phone online, changes its last-seen time, or gives it the tag key constant or the Access token ([ADR 0006](../docs/adr/0006-public-web-app-lan-only-machines.md)).
- **The VAPID key pair** is made on first start and stored with the private key encrypted by the settings key, never shown or logged. It never changes. A database restored without its settings key can't open it: a new pair is made and every phone registers again.
- **In the background**: pushes are handed to a background sender after the change commits, so a push service that is down never fails a change. A 404 or 410 drops that phone's endpoint at once. A timeout, a 5xx or a 429 is retried 3 times over about 15 minutes, then given up and counted, with when the failures since the last success started; any other 4xx is given up at once and counted. Every hour (and at start), a failing phone (one with a notification given up since its last success) with no success in 30 days (counted from when it registered, if it never had one) is dropped; the app registers again the next time it starts. A quiet phone, sent nothing or never failing, is kept. Sending the same endpoint again, as the app does on every start and sign-in, keeps its history; a changed one starts afresh. Pushes still waiting are lost on a restart. Each push lives a week at the push service, with normal urgency, and stays under 4 KB.
- **Test**: `POST /api/v1/push/devices/{device_id}/test` sends a test notification to the caller's own phone and says whether it went, at most once every 30 seconds per phone.
- **FCM**: with Firebase set up in the **Phone notifications** group of the Settings page (Admin) or in `.env` (the project ID, app ID, API key, sender ID and service-account key; see [docs/deploy.md](../docs/deploy.md#firebase-optional)), `GET /api/v1/push/config` also gives phones Firebase's client settings, and a phone of the `google` flavor without a distributor registers its FCM token instead (route `fcm`). The server sends it the same payload as FCM data with the HTTP v1 API, using an OAuth access token it asks Google for with the service-account key, kept until 5 minutes before it expires. The same failure rules apply (FCM answers 404 for a token that is gone), except that a 401 forgets the access token, so the retry asks for a new one; without Firebase set up, nothing is sent to an FCM phone. The key is stored encrypted, and never shown or logged ([ADR 0022](../docs/adr/0022-phone-notifications-through-official-fcm-or-unifiedpush-in-two-flavors.md)).
- Logs name the phone's device only, never its endpoint URL or FCM token, its keys, an access token or what was sent.

## Fake printer

Test the printer link without a printer: a Mosquitto broker in Docker stands in for the printer's MQTT server, and `rc-fakeprinter` plays the printer on it. Needs Docker and `openssl`; run from `server/` in Git Bash or WSL for the first command.

```sh
./fakeprinter/make-cert.sh                                  # a throwaway certificate, never committed
docker compose -f fakeprinter/compose.yaml up -d --wait     # TLS on 127.0.0.1:8883, user bblp
```

```sh
export RC_ACCESS_CODE=fake-access-code
rc-fakeprinter --serial FAKE01 --report tests/reports/pushall.json --then tests/reports/remain-delta.json
```

It publishes the full report, then each `--then` change every 5 seconds (`--interval`), and answers every `pushall` with the full report until stopped with Ctrl+C. Point the server at it with:

```powershell
$env:PRINTERS = '[{"name": "Fake", "host": "127.0.0.1", "serial": "FAKE01", "access_code": "fake-access-code"}]'
```

**Play back a captured print**, to try the Printer page by hand: a `.jsonl` change file holds one report per line, and each line is published in turn. The captured P1S prints take about 100 reports, so a short interval plays one in a couple of minutes. The paused print shows a print job preparing, printing, paused and finished; the stopped one ends failed. Their tray UIDs are redacted, so the AMS shows the slots but tracks no spools.

```sh
rc-fakeprinter --serial FAKE01 --report tests/reports/pushall.json --then tests/reports/p1s-print-paused.jsonl --interval 1
```

Stop it with `docker compose -f fakeprinter/compose.yaml down`.

## Check a real printer

`rc-printer check` connects to a printer once and prints what each AMS and AMS HT slot reports. It uses the printers saved in the app (read from the server's database and key, which it does not change), then any in `PRINTERS` not saved yet. It pins the certificate it finds for that connection only. Stop the server first if the printer is near its MQTT connection limit.

```sh
rc-printer check --dump /tag-dumps/spool.zip --save captures/p1s.jsonl
```

- `--dump` (one or more tag dumps) says whether each tag's tray UID or UID is what a slot reports. Tags are labelled by position and product, and no UID is printed.
- `--save` writes only the AMS and print job parts of each message (`gcode_state`, progress, layers, time left, `tray_now`, `print_error`, and the job and task IDs and start time), with every tray UUID, tag UID and unit serial replaced, and the job and file names (`subtask_name`, `gcode_file`) too. Network, camera and firmware parts are left out. `captures/` is ignored by git; check a capture before using it as a test fixture.
- `--seconds` sets how long it listens (default 15).

To capture a print, start the check just before starting the print, and give it longer than the print takes, in seconds:

```sh
rc-printer check --seconds 14400 --save captures/p1s-print.jsonl
```

It stops listening when the time is up, so a print that runs longer is cut short. Press Ctrl+C to stop it early: what it heard is still printed and saved, so give it plenty of time and stop it once the print has ended. Capture a whole print with a pause in it, and a print stopped at the printer, each to its own file.

Checklist before a release that changes the printer link:

1. `rc-printer check` lists every loaded slot with its material, color and remaining %, and the AMS HT as "AMS HT 1".
2. With a dump of a loaded spool, it reports that the tray UUID equals the tag's tray UID.
3. Start the server: Devices shows the printer Online with its certificate pinned and every slot.
4. A tagged spool loaded without a scan becomes Open, flagged for Review, and Spool detail shows "Loaded in".
5. Remaining % on Spool detail follows the AMS after a print.
6. Forget pin on Devices; the next connection pins the certificate again.

## Where things are

| File | What it does |
| --- | --- |
| `src/main.rs` | Starts everything, and stops it in order |
| `src/options.rs` | The command line |
| `src/connections.rs` | Clients' connections |
| `src/app.rs` | The routes |
| `src/unrouted.rs`, `src/paths.rs` | Any other request: the web app and unknown paths; how a path is read |
| `src/ranges.rs` | The parts of a file that a request asks for |
| `src/web_app/` | The built web app: its files, its pages and their Content Security Policy |
| `src/api_docs/` | The OpenAPI document and the pages that show it |
| `src/mcp/` | The MCP endpoint and its tools (ADR-0027) |
| `src/client.rs`, `src/headers.rs`, `src/body.rs` | A request's client, headers and body |
| `src/request_log.rs` | A line in the log for each request |
| `src/health.rs`, `src/version.rs` | Health, and the image's health check |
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
| `src/around.rs`, `src/answers.rs` | What every route's answers share: headers, limits and refusals |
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
| `tests/shared_state.rs` | Sessions, tokens, saved settings, the email status and the key for phone notifications, the same for REST and MCP |
| `tests/mcp_access.rs`, `tests/mcp_protocol.rs`, `tests/mcp_tools.rs`, `tests/mcp_requests.rs` | The MCP endpoint: who may use it, the protocol, and each tool |
| `tests/rc_sim.rs`, `tests/rc_fakeprinter.rs`, `tests/rc_printer.rs`, `tests/rc_ha.rs` | The command-line tools, run as processes |
| `tests/printer_link.rs`, `tests/printer_connection.rs` | The server's connection to a printer, and the tools' |
| `tests/printers.rs`, `tests/printer_ams.rs`, `tests/printer_jobs.rs`, `tests/printer_moves.rs`, `tests/reports/` | The Devices page's printers, what the AMS does to the stock, the print jobs a printer records, and what they do to print requests, played from real reports by the fake printer |
| `tests/printer_link_timing.rs` | The printer link over time, with a clock the test moves |
| `tests/web_app.rs`, `tests/api_docs.rs`, `tests/unknown_paths.rs` | The web app's files, the API docs, and paths and methods that no route has |
| `tests/reading.rs` | Who may read a route that Viewers can, and what surrounds its answer |
| `tests/connections.rs` | Clients' connections, byte for byte |
| `tests/schema.rs`, `tests/databases_of_1_4_0/` | The database's tables, and the databases those tests start from: what release 1.4.0 left, as SQL text |
| `tests/program.rs`, `tests/starting_settings.rs` | The program as it is run: its clients, its health check, stopping, and the settings it refuses |
| `tests/image.rs`, `tests/upgrade.rs`, `tests/support/compose.rs` | The Docker image from start to stop, and the upgrade from another image ([Tests of the image](#tests-of-the-image)) |
| `tests/configuration_doc.rs` | `docs/configuration.md` lists the settings the server reads |
| `tests/toolchain.rs` | One compiler version everywhere |
| `tests/model_files/` | The owner's 3MF files ([docs/testing.md](../docs/testing.md#3mf-fixtures)) |
| `fakeprinter/` | The fake printer's broker ([Fake printer](#fake-printer)) |
