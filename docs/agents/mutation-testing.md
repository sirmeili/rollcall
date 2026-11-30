# Mutation testing

One tool per area, for local runs only (no CI). Each is installed with the area's own dependencies, so the area's usual install is all a fresh checkout needs. Commit before running: two of the tools change source files while they run.

## server/: cosmic-ray

Tool: cosmic-ray 8.9.0 (uv dev dependency), configured in `server/cosmic-ray.toml`. Run from `server/`.

- One file or folder: write a one-off config, then initialise, run and report it. `cr-*.toml` and `cr-*.sqlite` are git-ignored.

  ```sh
  cat > cr-run.toml <<'EOF'
  [cosmic-ray]
  module-path = ["src/rollcall/<path>.py"]
  timeout = 120.0
  excluded-modules = []
  test-command = "uv run pytest -x -q --no-cov -p no:cacheprovider <test files>"

  [cosmic-ray.distributor]
  name = "local"
  EOF
  uv run cosmic-ray init cr-run.toml cr-run.sqlite
  uv run cosmic-ray baseline cr-run.toml
  uv run cosmic-ray exec cr-run.toml cr-run.sqlite
  uv run cr-report cr-run.sqlite
  ```

- Changed files: the same, with each changed module in the `module-path` list and the tests of all of them in `test-command`.
- Whole codebase: `uv run cosmic-ray init cosmic-ray.toml cr-all.sqlite`, then `exec` and `cr-report` as above. It is not practical (see Cost).
- Survivors: `uv run cr-report cr-run.sqlite --surviving-only --show-diff` lists each survived mutant with its diff. `uv run cr-report cr-run.sqlite` ends with the totals.
- Killed by: no field. `uv run cr-report cr-run.sqlite --show-output` shows each mutant's pytest output, and with `-x` its `FAILED` line names the first test that failed. A collection `ERROR` there means the mutant broke the import, not an assertion.
- Worktree prep: `uv sync`
- Cost: net.py was 71 mutants at ~2.9 s each, so ~3.5 min, run one at a time (the `local` distributor runs serially). The whole package is 18,340 mutants, and the full suite takes ~14 min, so a whole run would take weeks. Always give `test-command` the tests of the code you mutate.
- In place: yes. Each mutant is written to the source file and undone after its test run. An interrupted run can leave a mutant behind: check `git status` and `git restore src` after one.
- Gotchas:
  - `--no-cov` must stay in `test-command`. Without it, `pyproject.toml`'s 90% coverage gate fails every narrow run, and every mutant shows as killed.
  - Run `baseline` first: it fails when the tests fail without any mutation, and then every mutant would show as killed.

## web/: Stryker

Tool: Stryker 10.1.1 (`@stryker-mutator/core` and `@stryker-mutator/vitest-runner`, npm devDependencies), configured in `web/stryker.config.json`. Run from `web/`.

- One file or folder: `npx stryker run --mutate <path>`
- Changed files: `npx stryker run --mutate <file1>,<file2>`
- Whole codebase: `npx stryker run`
- Survivors: the clear-text report lists each survived mutant with its diff, then a table of killed, survived and no-coverage counts per file. `reports/mutation/mutation.html` shows the same. In `reports/mutation/mutation.json`, survivors have `"status": "Survived"`.
- Killed by: `killedBy` in `reports/mutation/mutation.json`, a list of test IDs, which `testFiles` maps to test names. `statusReason` holds the failed assertion.
- Worktree prep: `npm ci`
- Cost: product-names.ts was 9 mutants in ~1.5 min, mostly the initial test run. The whole app is 5,501 mutants, and the initial test run alone takes ~4.5 min. A whole run was not measured: run folders, not the app.
- In place: yes (`inPlace` in the config). Stryker backs the files up in `.stryker-tmp/` and restores them at the end. An interrupted run can leave a mutant behind: check `git status` and `git restore src` after one.
- Gotchas:
  - In-place is required. In Stryker's sandbox copy, the setup file that `svelteTesting()` adds can't be found, and the initial test run fails.
  - Only `.ts` files are mutated. Stryker can't parse `<script lang="ts">` in `.svelte` components, so logic inside a component is never mutated. Logic moved into a `.ts` or `.svelte.ts` file is.
  - The clear-text report also lists every test that covered no mutant. That list is long and can be ignored.

## android/: PIT

Tool: PIT 1.30.2 through the `pl.droidsonroids.gradle:gradle-pitest-plugin` 0.3.0 Gradle plugin, configured in the `pitest` block of `android/app/build.gradle`. Run from `android/`, with `ANDROID_HOME` set (see `android/README.md`).

- One file or folder: `./gradlew pitestGoogleDebug -PpitestTargetClasses='io.github.sirmeili.rollcall.<package>.<Class>*'`. For code in `app/src/foss/`, use `pitestFossDebug`.
- Changed files: `-PpitestTargetClasses=` with a comma-separated list of class patterns.
- Whole codebase: `./gradlew pitestGoogleDebug pitestFossDebug`
- Survivors: `app/build/reports/pitest/<variant>/index.html`, by class and line. In `app/build/reports/pitest/<variant>/mutations.xml`, survivors have `status='SURVIVED'`.
- Killed by: `<killingTests>` on each mutation in `mutations.xml` (`fullMutationMatrix` is on).
- Worktree prep: `npm ci` in `web/`, which holds Capacitor's Android code. The web build that the APKs need is not needed for the unit tests.
- Cost: Hex was 25 mutants in ~1.5 min, mostly Gradle. A whole flavor is ~200 mutants in ~1 min (`google` 200, `foss` 176).
- In place: no. PIT mutates bytecode in memory.
- Gotchas:
  - PIT runs the tests in its own JVMs. A system property the unit tests need (such as `mergedManifest`) is added to the pitest tasks too, as `app/build.gradle` does.
  - The classes the coverage gate leaves out (they only run on a phone) are left out here too. A change to `coverageExcludes` changes `excludedClasses` with it.
  - `-PpitestVerbose` prints each test's output, including why a test failed before any mutation.
  - PIT mutates Kotlin's bytecode, so some mutants land in generated code (null checks, `when` tables) that no test can reach. Read a Kotlin survivor's line before writing a test for it.
