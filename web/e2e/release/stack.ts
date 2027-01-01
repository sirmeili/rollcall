// Start, seed and remove the release specs' stack: the test server's own Compose file
// (deploy/candidate/compose.yaml) running a release candidate's image on fresh data, with no
// restore, so it has email, Home Assistant and printers off just as the test server does.
//
//   node e2e/release/stack.ts up <image>   start it on fresh data and seed it (seed.ts)
//   node e2e/release/stack.ts logs         print its server's log
//   node e2e/release/stack.ts down         remove it and its volumes
//
// It listens on 127.0.0.1:${RELEASE_PORT:-8001}, the release config's base URL. The Compose
// file names its container rollcall-candidate, so this can't run beside a test server.

import { spawnSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { seed, type ReceiveSpool } from "./seed.ts";

const COMPOSE_FILE = resolve(
  dirname(fileURLToPath(import.meta.url)),
  "../../../deploy/candidate/compose.yaml",
);
const PROJECT = "rollcall-release";
// Stands in for the live server's backups, which this stack never restores.
const BACKUPS = "rollcall-release-backups";
const PORT = process.env.RELEASE_PORT ?? "8001";
const SERVER = `http://127.0.0.1:${PORT}`;
const SETUP_CODE = /setup code: ([A-Z0-9]{4}-[A-Z0-9]{4}-[A-Z0-9]{4})/;

function run(command: string, args: string[], env: Record<string, string> = {}): string {
  const result = spawnSync(command, args, {
    encoding: "utf8",
    env: { ...process.env, ...env },
    timeout: 300_000,
  });
  if (result.status !== 0) {
    throw new Error(`${command} ${args.slice(0, 6).join(" ")} failed:\n${result.stderr}`);
  }
  return result.stdout;
}

function compose(args: string[], env: Record<string, string> = {}): string {
  return run("docker", ["compose", "-f", COMPOSE_FILE, "-p", PROJECT, ...args], {
    // The settings the test server's stack needs, as test values.
    RESTORE: "0",
    SETTINGS_KEY: "cmVsZWFzZS1zcGVjcy10ZXN0LWtleS0wMTIzNDU2Nzg=",
    LIVE_BACKUPS_VOLUME: BACKUPS,
    CANDIDATE_PORT: `127.0.0.1:${PORT}`,
    CANDIDATE_TAG: "unused",
    ROLLCALL_TAG: "unused",
    COOKIE_SECURE: "false",
    TZ: "America/Chicago",
    CATALOG_SYNC: "off",
    ...env,
  });
}

async function healthy(): Promise<void> {
  const deadline = Date.now() + 120_000;
  while (Date.now() < deadline) {
    try {
      if ((await fetch(`${SERVER}/api/v1/health`)).ok) return;
    } catch {
      // Not listening yet.
    }
    await new Promise((done) => setTimeout(done, 1000));
  }
  throw new Error(`The stack did not answer at ${SERVER}:\n${compose(["logs", "--no-color"])}`);
}

/** A new spool for each fresh tag the simulator in the server's container scans. */
const receive: ReceiveSpool = (color, scanner) => {
  const sim = (...args: string[]) =>
    compose(
      ["exec", "-T", "-e", "RC_TOKEN", "-e", "RC_DEVICE_ID", "candidate", "rc-sim", ...args],
      {
        RC_TOKEN: scanner.token,
        RC_DEVICE_ID: scanner.id,
      },
    );
  const dump = "/tmp/spool.bin";
  sim("generate", dump, "--force", "--color", color);
  sim("scan", dump, "--action", "received", "--server", "http://127.0.0.1:8000");
};

async function up(image: string | undefined): Promise<void> {
  if (!image) throw new Error("Name the image to test: node e2e/release/stack.ts up <image>");
  down();
  run("docker", ["volume", "create", BACKUPS]);
  compose(["up", "--detach"], { CANDIDATE_IMAGE: image, ROLLCALL_IMAGE: image });
  await healthy();
  const code = SETUP_CODE.exec(compose(["logs", "--no-color", "candidate"]));
  if (!code) throw new Error("The server's log has no setup code: is its data fresh?");
  await seed(SERVER, code[1], receive);
  console.log(`The release stack runs ${image} at ${SERVER}, seeded.`);
}

function down(): void {
  compose(["down", "--volumes", "--remove-orphans"]);
  spawnSync("docker", ["volume", "rm", "--force", BACKUPS]);
}

const [command, image] = process.argv.slice(2);
if (command === "up") await up(image);
else if (command === "down") down();
else if (command === "logs") process.stdout.write(compose(["logs", "--no-color"]));
else throw new Error("Usage: node e2e/release/stack.ts up <image> | logs | down");
