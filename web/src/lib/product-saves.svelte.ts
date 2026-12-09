/** Each Products row's save, and the status line under the row: "Saving…", then "Saved"
 * for a few seconds, or why it was not saved. Rows save independently. */

import { describeError } from "#lib/api/errors.ts";

/** How long a row shows "Saved". */
export const SAVED_MS = 3000;

export type RowStatus = { kind: "saving" } | { kind: "saved" } | { kind: "failed"; error: string };

export class RowSaves {
  #status = $state<Record<number, RowStatus>>({});
  #timers = new Map<number, ReturnType<typeof setTimeout>>();

  /** A row's save status; undefined once "Saved" has gone, or before its first save. */
  status(id: number): RowStatus | undefined {
    return this.#status[id];
  }

  /** Runs a row's save, showing its status while it runs and after. */
  async run(id: number, save: () => Promise<void>): Promise<void> {
    this.#clearTimer(id);
    this.#status[id] = { kind: "saving" };
    try {
      await save();
    } catch (error) {
      this.#status[id] = { kind: "failed", error: describeError(error) };
      return;
    }
    this.#status[id] = { kind: "saved" };
    this.#timers.set(
      id,
      setTimeout(() => {
        this.#timers.delete(id);
        delete this.#status[id];
      }, SAVED_MS),
    );
  }

  /** Stops the timers, when the page goes. */
  stop(): void {
    for (const timer of this.#timers.values()) clearTimeout(timer);
    this.#timers.clear();
  }

  #clearTimer(id: number): void {
    clearTimeout(this.#timers.get(id));
    this.#timers.delete(id);
  }
}

/** The words on a row's status line: the row's problem, else its save's status. */
export function statusText(problem: string | null, status: RowStatus | undefined): string {
  if (problem) return problem;
  if (!status) return "";
  if (status.kind === "saving") return "Saving…";
  if (status.kind === "saved") return "Saved";
  return `Not saved. ${status.error}`;
}
