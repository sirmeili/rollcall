/** A change a screen makes, such as fixing a print job: busy while it runs, so its buttons
 * can be disabled, and the reason it was refused, if it was. */

import { describeError } from "#lib/api/errors.ts";
import { problemsOf } from "#lib/api/requests.ts";

/** Why a change was refused: its field problems, when it has any, else the error. */
export function describeProblems(error: unknown): string {
  const problems = problemsOf(error);
  return problems ? Object.values(problems).join(" ") : describeError(error);
}

export class Action {
  busy = $state(false);
  failure = $state<string | null>(null);

  constructor(private readonly describe: (error: unknown) => string = describeError) {}

  /** Run the change, clearing the last failure first; true when it succeeded. */
  async run(change: () => Promise<unknown>): Promise<boolean> {
    this.busy = true;
    this.failure = null;
    try {
      await change();
      return true;
    } catch (error) {
      this.failure = this.describe(error);
      return false;
    } finally {
      this.busy = false;
    }
  }
}
