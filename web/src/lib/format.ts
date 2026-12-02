/** Display helpers shared by the pages. */

import type { EventOut, SpoolState } from "#lib/api/types.ts";

/** The whole numbers a field takes: "Spools: a whole number, 1 to 999." */
export interface WholeRange {
  label: string;
  min: number;
  max: number;
  /** What the number counts, when the label doesn't say: "grams". */
  unit?: string;
}

/** What is wrong with a field's whole number, or null. */
export function wholeProblem(value: number | null, range: WholeRange): string | null {
  const { label, min, max, unit } = range;
  if (value !== null && Number.isInteger(value) && value >= min && value <= max) return null;
  const number = unit ? `a whole number of ${unit}` : "a whole number";
  return `${label}: ${number}, ${min.toLocaleString("en-US")} to ${max.toLocaleString("en-US")}.`;
}

/** "RRGGBB" from an RRGGBBAA color, as the swatch lists take it. */
export function rgbHex(rgba: string): string {
  return rgba.slice(0, 6).toUpperCase();
}

/** "#RRGGBB" from the tag's RRGGBBAA color, for the swatch; grey if it is malformed. */
export function swatchColor(rgba: string): string {
  return /^[0-9a-f]{6}/i.test(rgba) ? `#${rgbHex(rgba)}` : "#808080";
}

/** "RRGGBB", as printed next to the swatch. */
export function hexText(rgba: string): string {
  return swatchColor(rgba).slice(1);
}

/** The UI says "Empty" for the empty state, the glossary's word (GLOSSARY.md). */
export const STATE_LABELS: Record<SpoolState, string> = {
  sealed: "Sealed",
  open: "Open",
  empty: "Empty",
  unknown: "Unknown",
};

function formatsFor(timeZone: string | undefined) {
  return {
    day: new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", timeZone }),
    dayYear: new Intl.DateTimeFormat("en-US", {
      month: "short",
      day: "numeric",
      year: "numeric",
      timeZone,
    }),
    time: new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit", timeZone }),
    // "2026-11-09": the calendar day, for comparing days.
    ymd: new Intl.DateTimeFormat("en-CA", {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      timeZone,
    }),
  };
}

let zone: string | undefined;
let formats = formatsFor(undefined);

/** Show every time in the server's time zone (from the signed-in user), whatever the
 * device uses. Unset, or a name this browser does not know: the device's own. */
export function setTimeZone(timeZone: string | null | undefined): void {
  try {
    formats = formatsFor(timeZone || undefined);
    zone = timeZone || undefined;
  } catch {
    formats = formatsFor(undefined);
    zone = undefined;
  }
}

/** The time zone in use, or undefined for the device's own. */
export function currentTimeZone(): string | undefined {
  return zone;
}

/** The calendar day in the time zone in use, as "2026-11-09". */
export function calendarDay(at: number | Date): string {
  return formats.ymd.format(at);
}

/** "Oct 12", or "Oct 12, 2025" outside the current year; "—" for none. */
export function shortDate(iso: string | null, now: Date = new Date()): string {
  if (!iso) return "—";
  const date = new Date(iso);
  const sameYear = calendarDay(date).slice(0, 4) === calendarDay(now).slice(0, 4);
  return (sameYear ? formats.day : formats.dayYear).format(date);
}

/** "17 Nov 2026"; "—" for none. */
export function longDate(iso: string | null): string {
  if (!iso) return "—";
  const parts = formats.dayYear.formatToParts(new Date(iso));
  const part = (type: string) => parts.find((p) => p.type === type)?.value ?? "";
  return `${part("day")} ${part("month")} ${part("year")}`;
}

/** "4:05 PM" */
export function clockTime(at: number | Date): string {
  return formats.time.format(at);
}

/** "Oct 12, 4:05 PM" */
export function dateTime(iso: string, now: Date = new Date()): string {
  return `${shortDate(iso, now)}, ${clockTime(new Date(iso))}`;
}

const EVENT_TITLES: Record<string, string> = {
  received: "Received",
  opened: "Opened",
  empty: "Empty",
  revert: "Undo",
};

export function eventTitle(type: string): string {
  return EVENT_TITLES[type] ?? type;
}

/** Who recorded an event: a person in the web app or with their own phone, a scanner, a
 * machine token, or a token the server can't name ("a token"). */
export function eventBy(event: EventOut): string {
  if (event.username && event.device_name) return `${event.username} (${event.device_name})`;
  if (event.username) return `${event.username} (web)`;
  if (event.device_name) return event.device_name;
  if (event.source === "ams") return "AMS";
  if (event.source === "machine_token") return `${event.token_name ?? "a token"} (machine token)`;
  return event.token_name ?? event.source;
}
