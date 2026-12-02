/** Unpacking a delivery: while Delivery is on, every spool recorded on Scan joins a list for
 * the session, so a whole box can be checked off.
 *
 * A New scan asks for the spool's price first. After a price is entered, the delivery asks
 * whether to use it for the rest of the delivery's spools of the same filament line (the
 * tag's material ID, decoded on the phone so it works offline), and remembers the answer per
 * line: use this price, or ask each time. A spool with no readable line always asks.
 *
 * The list and the remembered prices live in memory: leaving Scan keeps them, closing the
 * app ends them, and Clear empties them. Clearing only empties the list; the recorded events
 * stay.
 */

import type { ScanAction } from "#lib/phone/device-api.ts";
import type { Card, LastScan } from "#lib/phone/scan-flow.ts";
import { decodeOffline } from "#lib/phone/tag-decode.ts";

export interface DeliveryRow {
  eventId: string;
  card: Card;
  action: ScanAction;
  at: number;
  /** Still in the offline queue. */
  queued: boolean;
  undone: boolean;
  /** The price sent with the scan, in minor units; null when none was. */
  priceMinor: number | null;
}

/** The price prompt on screen: the price itself, then whether to use it for the rest of the
 * line. `line` is the filament line's name, such as PLA Basic; null when unreadable. */
export interface PricePrompt {
  step: "price" | "rest";
  line: string | null;
  /** What the field starts with: the product's default price, when known. */
  fill: number | null;
}

/** A filament line whose later spools take its price without asking. */
export interface RememberedPrice {
  materialId: string;
  line: string;
  price: number;
}

/** A spool's answer: its price, null for none, undefined when the prompt was cancelled. */
export type PriceAnswer = number | null | undefined;

interface Line {
  materialId: string;
  name: string;
}

type LineChoice = { name: string; price: number } | { name: string; ask: true };

interface Asking {
  line: Line | null;
  price: number | null;
  done: (answer: PriceAnswer) => void;
}

function lineOf(blocks: string[]): Line | null {
  const tag = decodeOffline(blocks);
  if (!tag) return null;
  return { materialId: tag.materialId, name: tag.detailedType || tag.filamentType };
}

/** "Use this price for the rest of this delivery's PLA Basic?" */
export function restQuestion(line: string): string {
  return `Use this price for the rest of this delivery's ${line}?`;
}

export interface DeliveryTotals {
  received: number;
  opened: number;
  empty: number;
}

/** "4 new · 1 opened", with "· 2 empty" only when there are any. */
export function totalsText(totals: DeliveryTotals): string {
  const parts = [`${totals.received} new`, `${totals.opened} opened`];
  if (totals.empty > 0) parts.push(`${totals.empty} empty`);
  return parts.join(" · ");
}

export class Delivery {
  on = $state(false);
  rows = $state<DeliveryRow[]>([]);
  prompt = $state<PricePrompt | null>(null);
  private lines = $state<Record<string, LineChoice>>({});
  private asking: Asking | null = null;

  toggle(): void {
    this.on = !this.on;
  }

  /** Empty the list and forget the remembered prices. */
  clear(): void {
    this.rows = [];
    this.lines = {};
  }

  /** The price for a New scan of the spool with these tag blocks: none while Delivery is
   * off, the line's remembered price, or whatever the prompt gives. `fill` is the product's
   * default price, when known. */
  ask(blocks: string[], fill: number | null): Promise<PriceAnswer> {
    if (!this.on) return Promise.resolve(null);
    const line = lineOf(blocks);
    const choice = line ? this.lines[line.materialId] : undefined;
    if (choice && "price" in choice) return Promise.resolve(choice.price);
    this.cancel();
    return new Promise((done) => {
      this.asking = { line, price: null, done };
      this.prompt = { step: "price", line: line?.name ?? null, fill };
    });
  }

  /** A price was entered: ask about the rest of the line, unless it has no readable line
   * or each of its spools is asked already. */
  enter(price: number): void {
    const asking = this.asking;
    if (!asking || !this.prompt) return;
    if (asking.line && !this.lines[asking.line.materialId]) {
      asking.price = price;
      this.prompt = { ...this.prompt, step: "rest" };
      return;
    }
    this.finish(price);
  }

  /** No price for this spool; the next spool of the line asks again. */
  skip(): void {
    this.finish(null);
  }

  /** The answer to "Use this price for the rest of this delivery's …?". */
  useForRest(yes: boolean): void {
    const asking = this.asking;
    if (!asking?.line || asking.price === null) return;
    const { materialId, name } = asking.line;
    this.lines[materialId] = yes ? { name, price: asking.price } : { name, ask: true };
    this.finish(asking.price);
  }

  /** Close the prompt without recording the scan. */
  cancel(): void {
    this.finish(undefined);
  }

  /** The lines whose later spools take a price without asking. */
  get remembered(): RememberedPrice[] {
    return Object.entries(this.lines).flatMap(([materialId, choice]) =>
      "price" in choice ? [{ materialId, line: choice.name, price: choice.price }] : [],
    );
  }

  /** Change a remembered line's price; spools already recorded keep theirs. */
  changePrice(materialId: string, price: number): void {
    const choice = this.lines[materialId];
    if (choice && "price" in choice) this.lines[materialId] = { ...choice, price };
  }

  private finish(answer: PriceAnswer): void {
    const asking = this.asking;
    this.asking = null;
    this.prompt = null;
    asking?.done(answer);
  }

  /** Follow the Scan flow's last scan: a new one joins the list while Delivery is on, and
   * an undo marks its row. */
  seen(last: LastScan | null): void {
    if (!last) return;
    const row = this.rows.find((r) => r.eventId === last.eventId);
    if (row) {
      row.undone = last.undone;
      return;
    }
    if (!this.on || last.undone) return;
    this.rows.push({
      eventId: last.eventId,
      card: last.card,
      action: last.action,
      at: last.at,
      queued: last.queued,
      undone: false,
      priceMinor: last.priceMinor ?? null,
    });
  }

  /** A queued scan was sent and answered: its row gets the answer's on order. */
  answered(eventId: string, stillOnOrder: number | null): void {
    const row = this.rows.find((r) => r.eventId === eventId);
    if (row) row.card = { ...row.card, stillOnOrder };
  }

  /** Clear the queued marks of events that have since been sent. */
  sent(stillQueued: (eventId: string) => boolean): void {
    for (const row of this.rows) {
      if (row.queued && !stillQueued(row.eventId)) row.queued = false;
    }
  }

  get totals(): DeliveryTotals {
    const totals: DeliveryTotals = { received: 0, opened: 0, empty: 0 };
    for (const row of this.rows) {
      if (row.undone) continue;
      if (row.action === "received") totals.received += 1;
      else if (row.action === "opened") totals.opened += 1;
      else if (row.action === "empty") totals.empty += 1;
    }
    return totals;
  }
}
