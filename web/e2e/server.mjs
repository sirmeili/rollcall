// Start the real server for the end-to-end tests: a fresh database with one user per role,
// serving the built web app (run `npm run build` first). Playwright starts and stops it.
//
// The server needs Linux. Anywhere else it runs in the container with the Rust tools, which must
// have been built (server-rs/README.md, On Windows).

import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const port = process.env.E2E_PORT ?? "8765";

const settings = {
  // The tests use plain HTTP on 127.0.0.1.
  COOKIE_SECURE: "false",
  ADMIN_TOKEN: "",
  // Never watch a real printer from a developer's server/.env; the seed has its own.
  PRINTERS: "[]",
  // Nor a real Home Assistant: the Settings tests start from nothing set.
  MQTT_URL: "",
  MQTT_USER: "",
  MQTT_PASSWORD: "",
  HA_URL: "",
  HA_TOKEN: "",
  // Nor the Open Filament Database: the catalog stays empty unless a test syncs it.
  CATALOG_SYNC: "off",
  // Nor a real Firebase project: the Settings tests choose their own key file.
  FIREBASE_SERVICE_ACCOUNT: "",
  SETTINGS_KEY: "",
};

function startHere() {
  const data = join(repo, "web", "e2e", ".data");
  rmSync(data, { recursive: true, force: true });
  mkdirSync(data, { recursive: true });
  const databaseUrl = `sqlite:///${join(data, "e2e.db")}`;

  const environment = {
    ...process.env,
    ...settings,
    DATABASE_URL: databaseUrl,
    WEB_DIR: join(repo, "web", "build"),
  };
  const server = join(repo, "server");

  // The front door makes the database, and starts the server once it has been filled.
  const migrate = ["../server-rs/dev/run.sh", "--migrate-only"];
  const migrated = spawnSync("sh", migrate, { cwd: server, stdio: "inherit", env: environment });
  if (migrated.status !== 0) process.exit(migrated.status ?? 1);

  const seed = ["run", "--project", "../server", "python", "e2e/seed.py", databaseUrl];
  const seeded = spawnSync("uv", seed, { cwd: join(repo, "web"), stdio: "inherit" });
  if (seeded.status !== 0) process.exit(seeded.status ?? 1);

  const run = ["../server-rs/dev/run.sh", "--listen", `127.0.0.1:${port}`];
  return spawn("sh", run, { cwd: server, stdio: "inherit", env: environment });
}

function startInContainer() {
  const databaseUrl = "sqlite:////tmp/e2e.db";
  // Playwright can only kill this script, not the container. But then the container's input
  // ends, so `cat` does, and the server is stopped.
  const script = `
    cd /repo/server && sh ../server-rs/dev/run.sh --migrate-only
    cd /repo/web && uv run --locked --project ../server python e2e/seed.py ${databaseUrl}
    cd /repo/server && sh ../server-rs/dev/run.sh --listen 0.0.0.0:${port} &
    cat > /dev/null; kill $!; wait`;
  const volumes = [
    `${repo}:/repo`,
    "rollcall-rust-cargo:/usr/local/cargo/registry",
    "rollcall-rust-target:/target",
    "rollcall-rust-venv:/venv",
  ];
  const environment = { ...settings, DATABASE_URL: databaseUrl, WEB_DIR: "/repo/web/build" };
  const run = [
    ...["run", "--rm", "--interactive", "--init"],
    ...["--publish", `127.0.0.1:${port}:${port}`],
    ...volumes.flatMap((volume) => ["--volume", volume]),
    ...Object.entries(environment).flatMap(([name, value]) => ["--env", `${name}=${value}`]),
    ...["rollcall-rust-dev", "sh", "-ec", script],
  ];
  return spawn("docker", run, { stdio: ["pipe", "inherit", "inherit"] });
}

const server = process.platform === "linux" ? startHere() : startInContainer();

for (const signal of /** @type {const} */ (["SIGINT", "SIGTERM"])) {
  process.on(signal, () => server.kill(signal));
}
server.on("exit", (/** @type {number | null} */ code) => process.exit(code ?? 0));
