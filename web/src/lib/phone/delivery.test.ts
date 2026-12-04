import { describe, expect, it } from "vitest";
import { Delivery, restQuestion, totalsText } from "#lib/phone/delivery.svelte.ts";
import type { Card, LastScan } from "#lib/phone/scan-flow.ts";
import tags from "../../test/tags.json";

const [plaBasic, petgHf, untypedPla, noMaterial] = tags.map((t) => t.blocks);

const card: Card = {
  name: "Black PLA Basic",
  colorRgba: "000000FF",
  state: "sealed",
  receivedAt: null,
  openedAt: null,
  emptiedAt: null,
  remainingPct: null,
  spoolId: 7,
  placeholder: false,
  offline: false,
};

const scan = (eventId: string, fields: Partial<LastScan> = {}): LastScan => ({
  card,
  tagUid: "AA",
  action: "received",
  eventId,
  at: 1000,
  queued: false,
  undone: false,
  ...fields,
});

describe("delivery list", () => {
  it("keeps the spools recorded while it is on, each once", () => {
    const delivery = new Delivery();
    delivery.seen(scan("before")); // off: not listed
    delivery.toggle();
    delivery.seen(null);
    delivery.seen(scan("e1"));
    delivery.seen(scan("e1")); // the same scan seen again
    delivery.seen(scan("e2", { action: "opened" }));

    expect(delivery.rows.map((r) => r.eventId)).toEqual(["e1", "e2"]);
    expect(delivery.totals).toEqual({ received: 1, opened: 1, empty: 0 });
  });

  it("marks an undone scan, and leaves it out of the totals", () => {
    const delivery = new Delivery();
    delivery.on = true;
    delivery.seen(scan("e1"));
    delivery.seen(scan("e1", { undone: true }));
    delivery.seen(scan("e2", { undone: true })); // undone before it was listed

    expect(delivery.rows).toHaveLength(1);
    expect(delivery.rows[0].undone).toBe(true);
    expect(delivery.totals).toEqual({ received: 0, opened: 0, empty: 0 });
  });

  it("keeps marking rows after Delivery is turned off", () => {
    const delivery = new Delivery();
    delivery.on = true;
    delivery.seen(scan("e1"));
    delivery.toggle();
    delivery.seen(scan("e1", { undone: true }));
    expect(delivery.rows[0].undone).toBe(true);
  });

  it("drops the queued mark once an event has been sent", () => {
    const delivery = new Delivery();
    delivery.on = true;
    delivery.seen(scan("e1", { queued: true }));
    delivery.seen(scan("e2", { queued: true }));

    delivery.sent((id) => id === "e2");

    expect(delivery.rows.map((r) => r.queued)).toEqual([false, true]);
  });

  it("empties on Clear", () => {
    const delivery = new Delivery();
    delivery.on = true;
    delivery.seen(scan("e1", { action: "empty" }));
    expect(delivery.totals.empty).toBe(1);
    delivery.clear();
    expect(delivery.rows).toEqual([]);
    expect(delivery.on).toBe(true);
  });

  it("says the totals, with empty only when there are any", () => {
    expect(totalsText({ received: 4, opened: 0, empty: 0 })).toBe("4 new · 0 opened");
    expect(totalsText({ received: 1, opened: 2, empty: 3 })).toBe("1 new · 2 opened · 3 empty");
  });
});

describe("delivery prices", () => {
  const on = (): Delivery => {
    const delivery = new Delivery();
    delivery.on = true;
    return delivery;
  };

  it("asks nothing while Delivery is off", async () => {
    const delivery = new Delivery();

    expect(await delivery.ask(plaBasic, 1999)).toBeNull();
    expect(delivery.prompt).toBeNull();
  });

  it("asks for the price, filled in with the default price", async () => {
    const delivery = on();
    const price = delivery.ask(plaBasic, 1999);

    expect(delivery.prompt).toEqual({ step: "price", line: "PLA Basic", fill: 1999 });
    delivery.enter(2499);
    expect(delivery.prompt).toEqual({ step: "rest", line: "PLA Basic", fill: 1999 });
    delivery.useForRest(false);

    expect(await price).toBe(2499);
    expect(delivery.prompt).toBeNull();
  });

  it("lets the price be skipped, and asks again for the next spool", async () => {
    const delivery = on();
    const first = delivery.ask(plaBasic, null);
    delivery.skip();

    expect(await first).toBeNull();
    expect(delivery.prompt).toBeNull();
    void delivery.ask(plaBasic, null);
    expect(delivery.prompt?.step).toBe("price");
  });

  it("uses a line's price for the rest of the delivery after Yes", async () => {
    const delivery = on();
    const first = delivery.ask(plaBasic, null);
    delivery.enter(2499);
    delivery.useForRest(true);
    await first;

    expect(await delivery.ask(plaBasic, 1999)).toBe(2499);
    expect(delivery.prompt).toBeNull();
    expect(delivery.remembered).toEqual([{ materialId: "GFA00", line: "PLA Basic", price: 2499 }]);
  });

  it("asks again for the first spool of another line", async () => {
    const delivery = on();
    const first = delivery.ask(plaBasic, null);
    delivery.enter(2499);
    delivery.useForRest(true);
    await first;

    void delivery.ask(petgHf, null);

    expect(delivery.prompt).toEqual({ step: "price", line: "PETG HF", fill: null });
  });

  it("names a line with no detailed type by its filament type", () => {
    const delivery = on();
    void delivery.ask(untypedPla, null);
    expect(delivery.prompt?.line).toBe("PLA");
  });

  it("asks for every spool of a line after No, without asking about the rest again", async () => {
    const delivery = on();
    const first = delivery.ask(plaBasic, null);
    delivery.enter(2499);
    delivery.useForRest(false);
    await first;

    const second = delivery.ask(plaBasic, null);
    expect(delivery.prompt?.step).toBe("price");
    delivery.enter(1999);

    expect(delivery.prompt).toBeNull();
    expect(await second).toBe(1999);
    expect(delivery.remembered).toEqual([]);
  });

  it("always asks for a spool with no readable line, and never offers the rest", async () => {
    const delivery = on();
    const first = delivery.ask(noMaterial, null);
    expect(delivery.prompt).toEqual({ step: "price", line: null, fill: null });
    delivery.enter(2499);
    expect(await first).toBe(2499);

    void delivery.ask([], null);
    expect(delivery.prompt?.step).toBe("price");
  });

  it("gives nothing back when the prompt is cancelled", async () => {
    const delivery = on();
    const first = delivery.ask(plaBasic, null);
    delivery.enter(2499);
    delivery.cancel();

    expect(await first).toBeUndefined();
    expect(delivery.prompt).toBeNull();
    void delivery.ask(plaBasic, null);
    expect(delivery.prompt?.step).toBe("price");
  });

  it("changes a line's price for later scans only", async () => {
    const delivery = on();
    const first = delivery.ask(plaBasic, null);
    delivery.enter(2499);
    delivery.useForRest(true);
    await first;
    delivery.seen(scan("e1", { priceMinor: 2499 }));

    delivery.changePrice("GFA00", 2199);

    expect(await delivery.ask(plaBasic, null)).toBe(2199);
    expect(delivery.rows[0].priceMinor).toBe(2499);
  });

  it("shows each row's price", () => {
    const delivery = on();
    delivery.seen(scan("e1", { priceMinor: 2499 }));
    delivery.seen(scan("e2", { action: "opened" }));

    expect(delivery.rows.map((r) => r.priceMinor)).toEqual([2499, null]);
  });

  it("forgets the remembered prices on Clear", async () => {
    const delivery = on();
    const first = delivery.ask(plaBasic, null);
    delivery.enter(2499);
    delivery.useForRest(true);
    await first;

    delivery.clear();

    expect(delivery.remembered).toEqual([]);
    void delivery.ask(plaBasic, null);
    expect(delivery.prompt?.step).toBe("price");
  });

  it("asks about the rest of the delivery by the line's name", () => {
    expect(restQuestion("PLA Basic")).toBe(
      "Use this price for the rest of this delivery's PLA Basic?",
    );
  });
});
