import { fireEvent, render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelDetails, Upload } from "#lib/api/requests.ts";
import type { Me } from "#lib/api/types.ts";
import { setTimeZone } from "#lib/format.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me } from "../test/fixtures.ts";
import { projectDetails, request, slicedDetails } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "41" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const api = vi.hoisted(() => ({ getRequest: vi.fn(), uploadModel: vi.fn() }));
vi.mock("#lib/api/requests.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/requests.ts")>()),
  ...api,
}));
const stock = vi.hoisted(() => ({ getInventory: vi.fn() }));
vi.mock("#lib/api/stock.ts", () => stock);
const catalogApi = vi.hoisted(() => ({ getCatalog: vi.fn() }));
vi.mock("#lib/api/catalog.ts", () => catalogApi);

const { session } = await import("#lib/auth/session.svelte.ts");
const NewPage = (await import("./requests/new/+page.svelte")).default;
const DetailPage = (await import("./requests/[id]/+page.svelte")).default;
const EditPage = (await import("./requests/[id]/edit/+page.svelte")).default;

const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });
const DANA = me("editor", { id: 3, username: "dana" });
const NOT_SLICED = "Not sliced: no grams or time in this file.";

function signIn(user: Me): void {
  session.user = user;
  session.loaded = true;
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-18T15:00:00Z") });
  setTimeZone("UTC");
  signIn(SAM);
  viewport().phone = false;
  stock.getInventory.mockResolvedValue([]);
  catalogApi.getCatalog.mockRejectedValue(new Error("no catalog"));
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

async function section(): Promise<HTMLElement> {
  const heading = await screen.findByRole("heading", { name: "From the model file" });
  return heading.closest("section")!;
}

/** The text of each item of the list named `list`, its own nested lists included. */
function items(root: HTMLElement, list: string): string[] {
  return within(root)
    .getAllByRole("listitem")
    .filter((item) => item.closest("ul")?.getAttribute("aria-label") === list)
    .map(words);
}

/** An element's text, with a space between the texts of its elements. */
function words(element: Element): string {
  const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  const found: string[] = [];
  while (walker.nextNode()) found.push(walker.currentNode.textContent ?? "");
  return found.join(" ").replace(/\s+/g, " ").trim();
}

describe("From the model file, on the request", () => {
  it("shows a sliced file's slicer, plates with their time and grams, and model filaments", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(request({ model_details: slicedDetails() }));
    render(DetailPage);

    const found = await section();

    expect(found).toHaveTextContent("OrcaSlicer 2.5.2");
    expect(items(found, "Plates")).toEqual([
      "Plate 1 · 13 min · 4 g tile.stl",
      "Plate 2 · 1 h 5 min · 1 g peg.stl",
    ]);
    expect(found).toHaveTextContent("Total · 1 h 18 min · 5 g");
    expect(items(found, "Model filaments")).toEqual([
      "Filament 1 · PLA · 3 g",
      "Filament 2 · PLA · 1 g",
      "Filament 3 · PETG · 1 g",
    ]);
    expect(within(found).getByLabelText("Filament 3 color #C12E1F")).toBeVisible();
    expect(found).not.toHaveTextContent(NOT_SLICED);
  });

  it("shows a project file's parts on each plate, and that it isn't sliced", async () => {
    api.getRequest.mockResolvedValue(request({ model_details: projectDetails() }));
    render(DetailPage);

    const found = await section();

    expect(found).toHaveTextContent(NOT_SLICED);
    expect(items(found, "Plates")).toEqual([
      "Plate 1 tile.stl · Filament 1 badge.stl · Filament 2",
      "Plate 2 peg.stl · Filament 3",
    ]);
    expect(items(found, "Model filaments")).toEqual([
      "Filament 1 · PLA",
      "Filament 2 · PLA",
      "Filament 3 · PLA",
    ]);
    expect(found).not.toHaveTextContent("Total");
  });

  it("leaves out what the file doesn't say", async () => {
    api.getRequest.mockResolvedValue(
      request({
        model_details: slicedDetails({
          slicer: null,
          plates: [
            { number: 1, seconds: 20, grams: 0, objects: [] },
            { number: 2, seconds: 7_200, grams: null, objects: ["a.stl", "b.stl"] },
          ],
          model_filaments: [{ number: 4, type: null, color: null, grams: 0, similar: [] }],
          warnings: ["Couldn't read the parts list."],
        }),
      }),
    );
    render(DetailPage);

    const found = await section();

    expect(found).not.toHaveTextContent("Slicer");
    expect(items(found, "Plates")).toEqual([
      "Plate 1 · under 1 min · 0 g",
      "Plate 2 · 2 h a.stl, b.stl",
    ]);
    expect(found).toHaveTextContent("Total · 2 h · 0 g");
    expect(items(found, "Model filaments")).toEqual(["Filament 4 · 0 g"]);
    expect(within(found).getByText("Couldn't read the parts list.")).toBeVisible();
  });

  it("shows only the slicer of a file that names nothing else", async () => {
    api.getRequest.mockResolvedValue(
      request({
        model_details: projectDetails({
          slicer: { name: "SomeSlicer", version: null },
          plates: [],
          model_filaments: [],
          parts: [],
          warnings: [],
        }),
      }),
    );
    render(DetailPage);

    const found = await section();

    expect(found).toHaveTextContent("Slicer: SomeSlicer");
    expect(within(found).queryByRole("list")).toBeNull();
  });

  it("isn't there for a request with no details", async () => {
    api.getRequest.mockResolvedValue(request());
    render(DetailPage);

    await screen.findByRole("heading", { name: "Wingspan insert" });

    expect(screen.queryByRole("heading", { name: "From the model file" })).toBeNull();
  });
});

const UNREADABLE = "RollCall couldn't read this model's details.";
const NO_ESTIMATES =
  "Couldn't read the slicer's estimates: grams and time will be entered by hand.";
const NO_PARTS = "Couldn't read the parts list.";
const NO_FILAMENTS = "Couldn't read the filament list.";
const NO_SLICER = "This file has no slicer details: only its objects are shown.";

/** A file for each warning the server gives (the table in #79), as the server reads it. */
const WARNED: [string, ModelDetails][] = [
  [
    "a model that can't be read",
    projectDetails({
      slicer: null,
      plates: [],
      model_filaments: [],
      parts: [],
      warnings: [UNREADABLE],
    }),
  ],
  ["a project file", projectDetails()],
  [
    "estimates that can't be read",
    slicedDetails({
      plates: [{ number: 1, seconds: null, grams: 4, objects: ["tile.stl"] }],
      warnings: [NO_ESTIMATES],
    }),
  ],
  [
    "a parts list that can't be read",
    projectDetails({
      plates: [],
      model_filaments: [],
      parts: [],
      warnings: [NOT_SLICED, NO_PARTS, NO_FILAMENTS],
    }),
  ],
  [
    "no model filaments",
    slicedDetails({ model_filaments: [], warnings: [NO_ESTIMATES, NO_FILAMENTS] }),
  ],
  [
    "a plain 3MF",
    projectDetails({
      slicer: { name: "PrusaSlicer", version: "2.8.1" },
      plates: [{ number: 1, seconds: null, grams: null, objects: ["Cube"] }],
      model_filaments: [],
      parts: [],
      warnings: [NO_SLICER],
    }),
  ],
];

describe("What the file doesn't say", () => {
  it.each(WARNED)("shows the warnings for %s on the request", async (_, details) => {
    api.getRequest.mockResolvedValue(request({ model_details: details }));
    render(DetailPage);

    expect(items(await section(), "What the file doesn't say")).toEqual(details.warnings);
  });

  it.each(WARNED)("shows the warnings for %s on the form", async (_, details) => {
    finishedUpload({ id: "u1", name: "model.3mf", size: 3, kind: "3mf", details });
    render(NewPage);
    await screen.findByLabelText("Title");

    await pickFile("model.3mf");

    expect(items(await section(), "What the file doesn't say")).toEqual(details.warnings);
  });

  it("shows only the warning for a model that can't be read", async () => {
    api.getRequest.mockResolvedValue(request({ model_details: WARNED[0][1] }));
    render(DetailPage);

    const found = await section();

    expect(within(found).getAllByRole("list")).toHaveLength(1);
    expect(found).toHaveTextContent(/^From the model file\s*RollCall couldn't read/);
  });
});

function finishedUpload(upload: Upload): void {
  api.uploadModel.mockReturnValue({ done: Promise.resolve(upload), cancel: vi.fn() });
}

async function pickFile(name: string): Promise<void> {
  await fireEvent.change(screen.getByLabelText("Model file"), {
    target: { files: [new File(["abc"], name)] },
  });
}

describe("From the model file, on the form", () => {
  it("shows the summary right after a 3MF uploads", async () => {
    finishedUpload({
      id: "u1",
      name: "badge.3mf",
      size: 3,
      kind: "3mf",
      details: projectDetails(),
    });
    render(NewPage);
    await screen.findByLabelText("Title");

    await pickFile("badge.3mf");

    const found = await section();
    expect(found).toHaveTextContent(NOT_SLICED);
    expect(items(found, "Model filaments")).toHaveLength(3);
  });

  it("shows nothing for an STL", async () => {
    finishedUpload({ id: "u1", name: "cube.stl", size: 3, kind: "stl", details: null });
    render(NewPage);
    await screen.findByLabelText("Title");

    await pickFile("cube.stl");

    expect(await screen.findByText("1 KB · uploaded")).toBeVisible();
    expect(screen.queryByRole("heading", { name: "From the model file" })).toBeNull();
  });

  it("shows the kept file's details while editing, until the file is removed", async () => {
    api.getRequest.mockResolvedValue(request({ can_edit: true, model_details: slicedDetails() }));
    render(EditPage);

    expect(await section()).toHaveTextContent("Total · 1 h 18 min · 5 g");
    await userEvent.click(screen.getByRole("button", { name: "Remove wingspan.3mf" }));

    expect(screen.queryByRole("heading", { name: "From the model file" })).toBeNull();
  });
});
