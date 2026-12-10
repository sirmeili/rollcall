# AGENTS.md

Instructions for every AI agent working in this repo. This is the only instruction file: agent instructions go here, not in an agent-specific file such as `CLAUDE.md`.

## What to read first

1. This file.
2. The issue being worked. The [Roadmap](https://github.com/sirmeili/rollcall/issues/69) issue lists the planned work.
3. `GLOSSARY.md`, and the ADRs in `docs/adr/` for that area.
4. `CODING_STANDARDS.md`, before writing code.
5. `docs/configuration.md` when a setting is added or changed, and `docs/testing.md` when a test layer, coverage exclusion or manual checklist is.
6. The mockups in `docs/mockups/`, for the site's style. They are reference only: do not add or update them. A new or changed screen follows the existing pages and components.

The archived spec, `docs/archive/SPEC-v1.md`, is background only.

## The issue is the contract

- Make the changes the issue describes, and only those. For behaviour already built, the code and its tests are the record.
- When something is ambiguous, stop and ask.
- Build `ready-for-agent` issues. A `needs-info` or blocked issue waits.
- A hard-to-reverse, surprising trade-off gets an ADR in `docs/adr/`, in the same PR.

## Roadmap stubs

`/to-spec` on a Roadmap stub replaces the stub's body in place, keeping its number, and swaps the `roadmap` label for `ready-for-agent`.

`/to-spec` and `/to-tickets` assign the spec and its tickets to its milestone.

## Branches

- `main` changes only through pull requests: commit on a branch.
- `/implement` syncs `main` and checks that the previous PR merged (ask before skipping that check, and say why), then uses one `<type>/<issue#>-<slug>` branch and PR per ticket.
- `/implement-spec` uses one integration branch and PR per spec.
- Make small, logical commits.

## Pull requests

- The body is the `/pr` template only.
- The last commit on the branch ends with `Closes #N` for each issue it resolves.

## README

Keep `README.md` accurate. A change to what it describes (status, components, setup, the repository layout, the enclosure or the roadmap) updates it in the same branch.

## Commands

- Working in `server/` or on the Docker image: its commands, including the checks CI runs and the inner-loop test command, are in `server/README.md`.
- Working in `web/`: its commands, including the checks CI runs and the inner-loop test command, are in `web/README.md`.
- Working in `android/`: its commands, including the checks CI runs and the inner-loop test command, are in `android/README.md`.
- Working in `scripts/`, or on `android/scripts/stack-control.py`: its commands, including the checks CI runs and the inner-loop test command, are in `scripts/README.md`.

## Releases

Releasing the app, or running its phone checklist for a release: follow `docs/releasing.md`.

## Testing

Narrow while working, complete before the PR, with evidence both times.

- **Inner loop**: after each edit, run the tests for the code you changed, with coverage off, using the inner-loop command in that area's README. When the edit touches shared code, widen the loop to the tests of the code that uses it. To see the coverage of the code you changed, use that README's changed-file coverage command.
- **Final gate**: when the branch is ready for a PR, run the checks that the README of each area the branch changes lists to run before a review, with coverage on. Run it again only if code changes after it; a clean merge of tested code needs no new run.
- **Pre-PR checks**: after the final gate, run the `meiskills-agentic-engineering:test-integrity` and `meiskills-agentic-engineering:red-check` skills with `gate`. For each failure, fix the test, or report it to the user before the PR. Under `/implement-spec` they run once, on the integration branch, after the final gate.
- **Ticket gate**: under `/implement-spec`, a ticket's branch merges into the integration branch, not a PR. When the ticket is done, run, with coverage off, from the pre-review list of each area the ticket changed: every check that is not a test run (lint, format, type and other whole-tree checks); the inner-loop tests for all the code the ticket changed; and the changed-file coverage command for those files. When the ticket changes a shared foundation (shared test fixtures or fakes, test or lint config, dependencies or lockfiles, database migrations), run the area's full suite in place of the inner-loop tests. With coverage off, the full suite is the inner-loop command with no test files named, for each build flavor the area has. The final gate runs once, on the integration branch, after the code-review fixes merge. A prompt to a ticket implementer asks for the ticket gate, with the literal commands.
- **Merge check**: under `/implement-spec`, the merger (the orchestrator, or the subagent it sends to merge) merges each ticket into the integration branch with a merge commit, then runs, with coverage off, the pre-review checks of each area that ticket changed. One merge per run.
- **A break at the merge check**: pause merges and send the failing output to that ticket's implementer, who fixes forward on the ticket branch. Merge the fix and rerun the merge check. Note each failure in a comment on the integration PR, with whether the ticket gate should have caught it.
- **A failing test**: rerun that test alone, not the suite. A test that passes only on retry is flaky: report it with the first failure's output.
- **Fix the code, or report the failure.** Tests, skips, timeouts and thresholds change only as `CODING_STANDARDS.md` allows.

Before the PR, report this to the user (not in the PR body), filling in every line and writing "none" where it applies. Take `main`'s numbers from the latest successful CI run on `main`; where its log has no count, write "not in the CI log".

```text
Gate:     each command, and the commit it ran on
Counts:   passed / failed / skipped per command   (main: … / … / …)
Flaky:    each test that passed only on retry
Missing:  each test removed or newly skipped, and why
Edited:   each existing test changed, and why
Coverage: total per area, and lines or branches newly missed
Break it: if you changed security rules, changed existing tests or made the tests run faster:
          on a throwaway copy, break the behaviour those tests guard, and name the
          assert that failed in each edited test file
```

## Agent skills

### Issue tracker

Issues live in GitHub Issues for `sirmeili/rollcall`, managed with the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

Uses the five default triage labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.

### Mutation testing

One tool per area (cosmic-ray, Stryker, PIT), for local runs only. See `docs/agents/mutation-testing.md`.

### meilabs.dev

meilabs.dev reads `meilabs.yaml` and the GitHub milestones. Milestones live only in GitHub, not the README.

- Each Milestone's work (its specs and tickets) is assigned to its milestone, titled code then name ("M12 Racks"). Bugs, small enhancements and process work get none.
- Create a milestone when its work starts. Close it when all its issues are closed.
- After changing anything `meilabs.yaml` lists, show the edit you'd make and ask before applying it.
