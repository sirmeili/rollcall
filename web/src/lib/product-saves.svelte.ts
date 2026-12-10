/** Each Products row's save, and the status line under the row: "Saving…", then "Saved"
 * for a few seconds, or why it was not saved. Rows save independently; a row has at most
 * one save in flight. */

import { describeError } from "#lib/api/errors.ts";
import type { DraftField } from "#lib/products.ts";

/** How long a row shows "Saved". */
export const SAVED_MS = 3000;

/** Makes a row's save from its latest values, or null when there is nothing to send. */
export type Prepare = () => (() => Promise<void>) | null;

export type RowStatus = { kind: "saving" } | { kind: "saved" } | { kind: "failed"; error: string };

/** What the Products table asks of the page about a row an Editor edits. */
export interface RowEditing {
  /** Saves the row: one of its fields was left, or Enter pressed in one. */
  save(productId: number): void;
  /** Puts back a field's value, on Escape. */
  revert(productId: number, field: DraftField): void;
  /** The row's save status, for its status line. */
  status(productId: number): RowStatus | undefined;
}

/** A field's handlers: leaving it, or Enter in it, saves its row, and focus stays put.
 * Escape puts its value back. */
export function fieldHandlers(
  editing: RowEditing | undefined,
  productId: number,
  field: DraftField,
) {
  return {
    onblur: () => editing?.save(productId),
    onkeydown: (event: KeyboardEvent) => {
      if (event.key === "Enter") editing?.save(productId);
      if (event.key === "Escape") editing?.revert(productId, field);
    },
  };
}

export class RowSaves {
  #status = $state<Record<number, RowStatus>>({});
  #timers = new Map<number, ReturnType<typeof setTimeout>>();
  #running = new Set<number>();
  /** Rows asked to save again while their save was in flight, and how. */
  #again = new Map<number, Prepare>();

  /** A row's save status; undefined once "Saved" has gone, or before its first save. */
  status(id: number): RowStatus | undefined {
    return this.#status[id];
  }

  /** Whether a row's save is in flight or failed: what it typed is not saved. */
  pending(id: number): boolean {
    const kind = this.#status[id]?.kind;
    return kind === "saving" || kind === "failed";
  }

  /** Drops a row's failed save, once the row is valid with nothing left to send. */
  clearFailure(id: number): void {
    if (this.#status[id]?.kind === "failed") delete this.#status[id];
  }

  /** Asks for a row's save. While the row's save is in flight nothing is sent: when it
   * ends, the row is prepared once more, from its values then. */
  request(id: number, prepare: Prepare): void {
    if (this.#running.has(id)) {
      this.#again.set(id, prepare);
      return;
    }
    const save = prepare();
    if (save) void this.#run(id, save);
  }

  /** Runs a row's save, showing its status while it runs and after, then any follow-up. */
  async #run(id: number, save: () => Promise<void>): Promise<void> {
    this.#running.add(id);
    try {
      await this.#attempt(id, save);
    } finally {
      this.#running.delete(id);
    }
    const again = this.#again.get(id);
    this.#again.delete(id);
    if (again) this.request(id, again);
  }

  async #attempt(id: number, save: () => Promise<void>): Promise<void> {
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
