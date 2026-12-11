# Checks under /implement-spec

`/implement-spec` builds a spec's tickets on one integration branch, with one PR. Each ticket's branch merges into the integration branch rather than opening a PR. These checks replace the per-PR ones in `AGENTS.md` (Testing) until the integration branch is ready for its PR.

- **Ticket gate**: when a ticket is done, its implementer runs, with coverage off, from the pre-review list of each area the ticket changed:
  - every check that is not a test run (lint, format, type and other whole-tree checks);
  - the inner-loop tests for all the code the ticket changed;
  - the changed-file coverage command for those files.

  When the ticket changes a shared foundation (shared test fixtures or fakes, test or lint config, dependencies or lockfiles, database migrations), run the area's full suite in place of the inner-loop tests. With coverage off, the full suite is the inner-loop command with no test files named, for each build flavor the area has. A prompt to a ticket implementer asks for the ticket gate, with the literal commands.
- **Merge check**: the merger (the orchestrator, or the subagent it sends to merge) merges each ticket into the integration branch with a merge commit, then runs, with coverage off, the pre-review checks of each area that ticket changed. One merge per run.
- **A break at the merge check**: pause merges and send the failing output to that ticket's implementer, who fixes forward on the ticket branch. Merge the fix and rerun the merge check. Note each failure in a comment on the integration PR, with whether the ticket gate should have caught it.
- **Final gate and pre-PR checks**: run once, on the integration branch, after the code-review fixes merge.
