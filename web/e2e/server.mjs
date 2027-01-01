// Start the real server for the end-to-end tests: a fresh database with one user per role,
// serving the built web app (run `npm run build` first). Playwright starts and stops it.
//
// The server needs Linux. Anywhere else it runs in the container with the Rust tools, which must
// have been built (server/README.md, On Windows). seed.sql fills the database, with the sqlite3
// command.

import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const port = process.env.E2E_PORT ?? "8765";

const settings = {
  // The tests use plain HTTP on 127.0.0.1.
  COOKIE_SECURE: "false",
  ADMIN_TOKEN: "",
  // Never watch a real printer from a developer's environment; the seed has its own.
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
  const database = join(data, "e2e.db");

  const environment = {
    ...process.env,
    ...settings,
    DATABASE_URL: `sqlite:///${database}`,
    WEB_DIR: join(repo, "web", "build"),
  };
  // Away from a developer's .env.
  const options = { cwd: data, env: environment };
  const program = join(repo, "server", "dev", "run.sh");

  // The server makes the database, and starts once it has been filled.
  const migrate = [program, "--migrate-only"];
  const migrated = spawnSync("sh", migrate, { ...options, stdio: "inherit" });
  if (migrated.status !== 0) process.exit(migrated.status ?? 1);

  const input = readFileSync(join(repo, "web", "e2e", "seed.sql"));
  const seeded = spawnSync("sqlite3", ["-bail", database], {
    input,
    stdio: ["pipe", "inherit", "inherit"],
  });
  if (seeded.status !== 0) process.exit(seeded.status ?? 1);

  const run = [program, "--listen", `127.0.0.1:${port}`];
  return spawn("sh", run, { ...options, stdio: "inherit" });
}

function startInContainer() {
  const database = "/tmp/e2e.db";
  // Playwright can only kill this script, not the container. But then the container's input
  // ends, so `cat` does, and the server is stopped.
  const script = `
    cd /tmp
    sh /repo/server/dev/run.sh --migrate-only
    sqlite3 -bail ${database} < /repo/web/e2e/seed.sql
    sh /repo/server/dev/run.sh --listen 0.0.0.0:${port} &
    cat > /dev/null; kill $!; wait`;
  const volumes = [
    `${repo}:/repo`,
    "rollcall-rust-cargo:/usr/local/cargo/registry",
    "rollcall-rust-target:/target",
  ];
  const environment = {
    ...settings,
    DATABASE_URL: `sqlite:///${database}`,
    WEB_DIR: "/repo/web/build",
  };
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
