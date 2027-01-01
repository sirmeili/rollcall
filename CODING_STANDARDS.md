# Coding Standards

The rules every change in this repo follows. `/code-review` checks a branch against this file. The commands that run the checks are in each area's README: `server/README.md`, `web/README.md` and `android/README.md`.

## Modularity

- Keep files small and focused. No monolithic files.
- Put helper functions and UI components in their own files, in logical, separate directories.

## Naming

- Names in code use the terms in [GLOSSARY.md](GLOSSARY.md). A word on a term's _Avoid_ list appears only with the meaning the glossary keeps it for: `variant` is the tag's variant ID.

## Tests

- Every change comes with tests.
- Each acceptance criterion in the issue has a test that fails when that behaviour breaks.
- A change that touches authentication, input handling or secrets also comes with security tests.
- Each branch holds unit test coverage at 90% or higher in the full test run before a review. If it falls below, add tests before asking for a review.
- A test, skip marker, timeout or coverage threshold changes only when the issue's behaviour change needs it, never to get a pass or save time. The commit that changes one says why.
- The Kotlin plugin is the contract for `RollCallPlugin` (`web/src/lib/phone/native-bridge.ts`): each method's return type covers every `call.resolve(...)` in `RollCallPlugin.kt`, and `call.resolve()` with no data reaches the web as `undefined`. The test's fake plugin resolves with what Kotlin sends, and a test covers each of those shapes.
- Code is left out of coverage only as listed in [docs/testing.md, Coverage exclusions](docs/testing.md#coverage-exclusions): code that cannot run without real hardware, covered by a manual checklist instead. A change to an exclusion updates that page.

## Events

- A handler that waits for something before acting says what happens when a later event finishes first, and a test covers it.

## Dependencies

These apply to npm, Python, Rust, Android (Gradle) packages and base images alike.

- Use a release at least 7 days old. For npm, install with `npm install --save-dev --before=<a date at least 7 days ago> <package>@<version>`, or `--save-prod` in place of `--save-dev` for a package whose code ships in the web app or the phone app: those are `dependencies`, so the release checklist counts their bumps as runtime changes (docs/checklist.md).
- Before adding a dependency, check it for known advisories (for example GitHub Advisories, OSV, `npm run audit`, `pip-audit`, `cargo deny check`, `docker scout cves`).
- A dependency with a known advisory, or one younger than 7 days, is used only as an approved exception. Ask the owner first, giving:
  - why this package or version is needed;
  - the advisory and what it allows;
  - a link to the advisory (CVE, GitHub Advisory or Snyk);
  - why the risk is acceptable here.
- An exception needs the owner's written approval. The PR that needs it adds it to [Approved exceptions](#approved-exceptions), and the place that applies it carries a one-line comment pointing at that list.

## Rust

For the code in `server/`:

- It is written to be read by someone new to Rust: small modules, plain names, and comments that say why. Prefer a few more plain lines to a clever generic, macro or trait.
- `unsafe` is forbidden, by a workspace lint. Clippy's warnings are errors. A lint is silenced only with `#[expect(..., reason = "...")]`, on the smallest item it applies to.
- `unwrap` and `expect` are for tests, and for what can't fail; `expect` then says why it can't.
- An error is returned to whoever can act on it. One that is ignored has a comment saying why that is safe.
- Async code never blocks its thread: slow or CPU-heavy work goes to `tokio::task::spawn_blocking`.
- Tests check behaviour from outside: over HTTP, or by running the program. A unit test sits in its module, for logic worth testing on its own.
- Each crate is added to `Cargo.toml` with only the features used. `Cargo.lock` is committed, and commands use `--locked`. `cargo update` takes the newest releases, so afterwards every changed version is checked against the 7-day rule, and set to an older one with `cargo update <crate> --precise <version>` if needed.
- The compiler is pinned in `rust-toolchain.toml`, and changes together with the `rust` images in `Dockerfile` and `server/dev/Dockerfile`.

## Secrets and tag data

Never commit secrets, `.env` files, tag dumps or printer captures (`rc-printer check --save`). Settings are listed in `docs/configuration.md`.

## Architecture decision records

- The reason an ADR in `docs/adr/` gives must be traceable to the issue, a decision from the owner, or the code.
- When the reason isn't known, the ADR says so instead of supplying one.

## Toolchain notes

- **SvelteKit 3** differs from earlier versions: its config goes in `sveltekit({...})` in `web/vite.config.ts` (there is no `svelte.config.js`), the library alias is `#lib` (a `package.json` import) instead of `$lib`, and imports name their `.ts` extension.
- **TypeScript** stays pinned to 6.0, because SvelteKit 3.1 and `svelte-check` require it.
- **Android** builds need JDK 21, with `JAVA_HOME` pointing at it: Gradle 8.14 cannot run on newer JDKs, such as Android Studio's bundled JDK 25.

## Approved exceptions

Each exception the owner approved, with where it is applied. New exceptions are added here in the PR that needs them.

| Exception | Advisory | Reason | Approved | Applied in |
| --- | --- | --- | --- | --- |
| `deepmerge` 4.3.1 | [GHSA-gcqx-w48m-w2h4](https://github.com/advisories/GHSA-gcqx-w48m-w2h4) (CVE-2026-93753), low: prototype poisoning when merging attacker-supplied objects | No fixed version exists. It comes in through `@sveltejs/vite-plugin-svelte`, which SvelteKit requires, and only merges our own build config at build time; it is never shipped to browsers. The audit allows only this advisory, at low severity. | 2026-11-05 | `web/scripts/audit-policy.js` |
| `picomatch` 4.0.7 | [GHSA-fc5q-39xc-vjpf](https://github.com/advisories/GHSA-fc5q-39xc-vjpf), high: ReDoS through single-branch repeated extglobs | No fixed version exists; 4.0.7 is the latest. It comes in through `vite`, `vitest` and `svelte-check` (via `fdir` and `tinyglobby`), and only matches our own globs at build and test time; it is never shipped to browsers or run by the server. The audit allows only this advisory, at up to high severity. | 2026-11-17 | `web/scripts/audit-policy.js` |
| npm 11.21.2, 5 days old when approved (an exception to the 7-day rule) | HIGH advisories in the undici and brace-expansion versions carried by the npm bundled with Node 24 (11.19.1) and by npm 11.21.1; 11.21.2 scans clean | The image's web build stage is thrown away; only the built files are kept. | 2026-11-09 | `Dockerfile`, web build stage |
| `cross-spawn` 7.1.2, 2 days old when approved (an exception to the 7-day rule) | [GHSA-ghv9-86vm-4v8m](https://github.com/advisories/GHSA-ghv9-86vm-4v8m), critical: command injection on Windows when spawning batch files, in 7.0.0 to 7.0.6; 7.1.0 is the first fixed release | It comes in through `@capacitor/cli` and `@stryker-mutator/core` (via `execa`), dev tools that run on Windows here. No fixed release was 7 days old when the advisory was published. | 2026-12-01 | `web/package.json` overrides (JSON has no comments) |
| `tar` 8.2.2, 5 days old when approved (an exception to the 7-day rule) | [GHSA-q375-c72j-q2hj](https://github.com/advisories/GHSA-q375-c72j-q2hj), low, in 8.1.12, and [GHSA-h4px-73qx-fmc4](https://github.com/advisories/GHSA-h4px-73qx-fmc4), low, in 8.2.0 and 8.2.1: on Windows, packing gets around `preservePaths: false`, and extracting writes through a symbolic link | It comes in through `@capacitor/cli`, a dev tool that runs on Windows here. No fixed version is 7 days old before 2027-01-03; 8.2.2 has no known advisory. It is never shipped to browsers, the phone app or the server. | 2027-01-01 | `web/package-lock.json` |
| `rust:1.99.1-slim-trixie`, the base image that builds the server | 2 critical (CVE-2026-151128, CVE-2026-151129) and 11 high advisories in its Debian packages perl, glibc, openssl, zlib and shadow, as `docker scout cves` lists them | They were the same 13 as in the `python:3.12-slim` image in use when this was approved. The Rust image only compiles `server/`, in a build stage that is thrown away and in the tools image for working on Windows; only the compiled program goes into the RollCall image. The exception covers this version only. | 2026-12-29 | `Dockerfile`, `server/dev/Dockerfile` |
