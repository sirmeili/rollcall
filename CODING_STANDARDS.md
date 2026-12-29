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

These apply to npm, Python, Android (Gradle) packages and base images alike.

- Use a release at least 7 days old. For npm, install with `npm install --save-dev --before=<a date at least 7 days ago> <package>@<version>`, or `--save-prod` in place of `--save-dev` for a package whose code ships in the web app or the phone app: those are `dependencies`, so the release checklist counts their bumps as runtime changes (docs/checklist.md).
- Before adding a dependency, check it for known advisories (for example GitHub Advisories, OSV, `npm run audit`, `pip-audit`, `docker scout cves`).
- A dependency with a known advisory, or one younger than 7 days, is used only as an approved exception. Ask the owner first, giving:
  - why this package or version is needed;
  - the advisory and what it allows;
  - a link to the advisory (CVE, GitHub Advisory or Snyk);
  - why the risk is acceptable here.
- An exception needs the owner's written approval. The PR that needs it adds it to [Approved exceptions](#approved-exceptions), and the place that applies it carries a one-line comment pointing at that list.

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
| `tar` 7.5.22 | [GHSA-25mm-r35j-6hgm](https://github.com/advisories/GHSA-25mm-r35j-6hgm), high: `UnpackSync` never finishes extracting a sync stream after any failing entry | The only fix is tar 8.0.0, and `@capacitor/cli` (9.0.0 included) asks for `tar ^7.5.3`. Capacitor only calls the async `tar.extract()`, on its own platform and Swift Package Manager templates, at build time; it never calls `UnpackSync`, and tar is never shipped to phones or browsers. The audit allows only this advisory, at up to high severity. | 2026-12-01 | `web/scripts/audit-policy.js` |
| `tar` 7.5.22, 17 more advisories | [GHSA-mhqm-9wj8-w7r4](https://github.com/advisories/GHSA-mhqm-9wj8-w7r4), [GHSA-jmj2-9c5q-vw73](https://github.com/advisories/GHSA-jmj2-9c5q-vw73), [GHSA-hqgx-p3r3-2cfg](https://github.com/advisories/GHSA-hqgx-p3r3-2cfg), [GHSA-gvrf-jx37-rjv5](https://github.com/advisories/GHSA-gvrf-jx37-rjv5), [GHSA-6wwr-g865-f46r](https://github.com/advisories/GHSA-6wwr-g865-f46r), [GHSA-4pf9-5fpx-xmr6](https://github.com/advisories/GHSA-4pf9-5fpx-xmr6), [GHSA-3wwj-8j6r-q339](https://github.com/advisories/GHSA-3wwj-8j6r-q339), [GHSA-98v3-7xjr-fg83](https://github.com/advisories/GHSA-98v3-7xjr-fg83), [GHSA-wpwg-r92p-fjjh](https://github.com/advisories/GHSA-wpwg-r92p-fjjh), [GHSA-rgjp-p5j7-w36x](https://github.com/advisories/GHSA-rgjp-p5j7-w36x), [GHSA-qv2w-fc3h-pm27](https://github.com/advisories/GHSA-qv2w-fc3h-pm27), [GHSA-p96f-8xj2-g85p](https://github.com/advisories/GHSA-p96f-8xj2-g85p), [GHSA-mpg7-vg3p-wc3m](https://github.com/advisories/GHSA-mpg7-vg3p-wc3m), [GHSA-ffhw-4r4q-5cwv](https://github.com/advisories/GHSA-ffhw-4r4q-5cwv), [GHSA-7c32-79xj-j3jp](https://github.com/advisories/GHSA-7c32-79xj-j3jp), [GHSA-72fp-85cc-g945](https://github.com/advisories/GHSA-72fp-85cc-g945), [GHSA-ph3c-p786-j4rp](https://github.com/advisories/GHSA-ph3c-p786-j4rp): 16 high and 1 moderate (GHSA-p96f-8xj2-g85p). Symlink and path escapes on extraction, forged or dropped PAX header fields, and crashes or exhaustion on crafted archives. All but one are fixed only in tar 8.0.0 or later (GHSA-7c32-79xj-j3jp in 8.0.2); GHSA-ph3c-p786-j4rp is fixed in 7.5.24, which was 6 days old when approved | `@capacitor/cli` (9.0.0 included) asks for `tar ^7.5.3`, so tar 8 is out of reach. Every advisory needs a crafted archive, and Capacitor only extracts its own bundled platform and Swift Package Manager templates, at build time; tar is never shipped to phones or browsers. The audit allows only these advisories, each at its published severity. | 2026-12-01 | `web/scripts/audit-policy.js` |
| `tar` 7.5.22, 2 more advisories | [GHSA-xm6h-2993-3ch9](https://github.com/advisories/GHSA-xm6h-2993-3ch9), high: quadratic memory amplification through unbounded symlink linkpath depth; [GHSA-9hmx-4f52-v64x](https://github.com/advisories/GHSA-9hmx-4f52-v64x), high: decompression within the ratio limit is buffered in memory without backpressure. Both are fixed only in tar 8.0.0, which was 4 days old when approved | `@capacitor/cli` (9.0.0 included) asks for `tar ^7.5.3`, so tar 8 is out of reach. Both need a crafted archive, and Capacitor only extracts its own bundled platform and Swift Package Manager templates, at build time; tar is never shipped to phones or browsers. The audit allows only these advisories, at up to high severity. | 2026-12-02 | `web/scripts/audit-policy.js` |
| `tar` 7.5.22, 1 more advisory | [GHSA-9239-v992-p74f](https://github.com/advisories/GHSA-9239-v992-p74f), high: denial of service through unbounded memory allocation that bypasses `maxDecompressionRatio`. It was published 2026-12-05 and is fixed only in tar 8.0.0, which was 7 days old when approved | `@capacitor/cli` (9.1.0 included) asks for `tar ^7.5.3`, so tar 8 is out of reach. It needs a crafted archive, and Capacitor only extracts its own bundled platform and Swift Package Manager templates, at build time; tar is never shipped to phones or browsers. The audit allows only this advisory, at up to high severity. | 2026-12-05 | `web/scripts/audit-policy.js` |
| `tar` 7.5.22, 2 more advisories | [GHSA-5qxq-cgm8-6j7r](https://github.com/advisories/GHSA-5qxq-cgm8-6j7r), high: a deep symlink linkpath reaches quadratic `getDirs` in async extract, causing a heap-exhaustion denial of service; [GHSA-343g-5v7x-x325](https://github.com/advisories/GHSA-343g-5v7x-x325), high: an uncapped linkpath drives quadratic `getDirs` in async path reservation, causing an out-of-memory denial of service. Both were published 2026-12-07 and are fixed only in tar 8.0.0, which was 10 days old when approved | `@capacitor/cli` (9.1.0 included) asks for `tar ^7.5.3`, so tar 8 is out of reach. Both need a crafted archive, and Capacitor only extracts its own bundled platform and Swift Package Manager templates, at build time; tar is never shipped to phones or browsers. The audit allows only these advisories, at up to high severity. | 2026-12-08 | `web/scripts/audit-policy.js` |
| `pillow` 13.0.0 | [GHSA-rr9w-vmjp-9cg9](https://github.com/advisories/GHSA-rr9w-vmjp-9cg9) (CVE-2026-137940), medium: `ImageMath`'s integer division and modulo crash the process on a crafted image | No fixed version exists; 13.0.0 is the latest. The server uses Pillow only for a request's photos, never calls `ImageMath`, and opens only JPEG and PNG, while the advisory's image is a TIFF. The audit skips only this advisory. Remove the exception when a fixed release can be used, or with Python (#466). | 2026-12-29 | `.github/workflows/ci.yml`, the server's audit; `server/README.md` |
