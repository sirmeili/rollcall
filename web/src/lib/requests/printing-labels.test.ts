import { describe, expect, it } from "vitest";
import type { HistoryEntry } from "#lib/api/requests.ts";
import { historyDetail, historyTitle, progressText } from "#lib/requests/labels.ts";

function entry(fields: Partial<HistoryEntry>): HistoryEntry {
  return {
    kind: "status_changed",
    username: null,
    token_name: null,
    at: "2026-11-18T10:00:00Z",
    fields: null,
    from_value: "queued",
    to_value: "printing",
    note: null,
    automatic: true,
    printer_name: null,
    ...fields,
  };
}

describe("the progress badge's words", () => {
  it("says k of N printed, and how many failed when any did", () => {
    expect(progressText({ finished: 2, failed: 1, job_count: 6 })).toEqual({
      printed: "2 of 6 printed",
      failed: "· 1 failed",
    });
    expect(progressText({ finished: 0, failed: 0, job_count: 1 })).toEqual({
      printed: "0 of 1 printed",
      failed: null,
    });
    expect(progressText(null)).toBeNull();
  });
});

describe("the printing stage in request history", () => {
  it("names the printer whose print job made a move", () => {
    const moved = entry({ printer_name: "P1S" });
    expect(historyTitle(moved)).toBe("Started printing, by the printer: P1S");
    expect(historyDetail(moved)).toBe("Queued → Printing");
  });

  it("keeps other automatic moves as they were", () => {
    expect(historyTitle(entry({ from_value: "approved", to_value: "queued" }))).toBe(
      "Queued automatically",
    );
  });

  it("says who marked it next to print, and on which printer", () => {
    const marked = entry({
      kind: "next_to_print",
      username: "dana",
      from_value: null,
      to_value: "P1S",
      automatic: false,
    });
    expect(historyTitle(marked)).toBe("Next to print by dana");
    expect(historyDetail(marked)).toBe("On P1S");
    const unmarked = { ...marked, kind: "unmarked" as const };
    expect(historyTitle(unmarked)).toBe("No longer next to print by dana");
    expect(historyDetail(unmarked)).toBe("On P1S");
  });

  it("shows a job count change from and to", () => {
    const changed = entry({
      kind: "job_count_changed",
      username: "dana",
      from_value: "1",
      to_value: "6",
      automatic: false,
    });
    expect(historyTitle(changed)).toBe("Job count changed by dana");
    expect(historyDetail(changed)).toBe("1 → 6");
  });
});

describe("fixing print jobs in request history", () => {
  it("says who linked or unlinked a print job, and its printer", () => {
    const linked = entry({
      kind: "job_linked",
      username: "dana",
      from_value: null,
      to_value: "12",
      automatic: false,
      printer_name: "P1S",
    });
    expect(historyTitle(linked)).toBe("Print job linked by dana");
    expect(historyDetail(linked)).toBe("On P1S");
    const unlinked = { ...linked, kind: "job_unlinked" as const };
    expect(historyTitle(unlinked)).toBe("Print job unlinked by dana");
    expect(historyDetail(unlinked)).toBe("On P1S");
  });

  it("shows a corrected result from and to", () => {
    const corrected = entry({
      kind: "result_corrected",
      username: "dana",
      from_value: "end_not_seen",
      to_value: "finished",
      automatic: false,
      printer_name: "P1S",
    });
    expect(historyTitle(corrected)).toBe("Print job result corrected by dana");
    expect(historyDetail(corrected)).toBe("On P1S: End not seen → Finished");
  });
});
