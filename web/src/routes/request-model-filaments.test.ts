import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Catalog, SimilarColor } from "#lib/api/catalog.ts";
import { ApiError } from "#lib/api/client.ts";
import type { ModelDetails, Upload } from "#lib/api/requests.ts";
import type { Me } from "#lib/api/types.ts";
import { setTimeZone } from "#lib/format.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me, product, summary } from "../test/fixtures.ts";
import { choice, projectDetails, request, slicedDetails } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "41" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const api = vi.hoisted(() => ({
  getRequest: vi.fn(),
  submitRequest: vi.fn(),
  editRequest: vi.fn(),
  uploadModel: vi.fn(),
}));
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
const UNASSIGNED = "Choose a filament for each of the model's filaments.";

const BLACK = summary({
  product: product({ id: 7, display_name: "Black PLA", color_rgba: "000000FF" }),
  counts: { sealed: 2, open: 0, empty: 0, unknown: 0 },
});
const CHARCOAL = summary({
  product: product({
    id: 8,
    display_name: "Charcoal PETG",
    color_rgba: "1A1A1AFF",
    filament_type: "PETG",
  }),
  counts: { sealed: 0, open: 1, empty: 0, unknown: 0 },
});
const CATALOG: Catalog = {
  lines: [
    {
      uuid: "pla-basic",
      name: "PLA Basic",
      material: "PLA",
      colors: [
        {
          uuid: "hot-pink",
          name: "Hot Pink",
          hexes: ["FF69B4"],
          discontinued: false,
          multi_color: false,
          gradient: false,
          bambu_code: null,
          similar: [],
          owned: false,
          owned_products: [],
          linked_none_in_stock: [],
          on_order: 0,
        },
      ],
    },
  ],
  synced: true,
  dataset_version: "1",
  last_success_at: null,
  cutoff: 10,
  out_of_date: false,
  store_address: "https://store.example",
};

function similar(fields: Partial<SimilarColor>): SimilarColor {
  return {
    product_id: 7,
    name: "Black PLA",
    hex: "000000",
    material: "PLA",
    delta_e: 0,
    sealed: 2,
    open: 0,
    different_material: false,
    ...fields,
  };
}

/** The owner's project: filament 2 is black, and two black products are in stock. */
function details(): ModelDetails {
  const found = projectDetails();
  found.model_filaments[1].similar = [
    similar({}),
    similar({ product_id: 8, name: "Charcoal PETG", hex: "1A1A1A", material: "PETG" }),
  ];
  return found;
}

function signIn(user: Me): void {
  session.user = user;
  session.loaded = true;
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-18T15:00:00Z") });
  setTimeZone("UTC");
  signIn(SAM);
  viewport().phone = false;
  stock.getInventory.mockResolvedValue([BLACK, CHARCOAL]);
  catalogApi.getCatalog.mockResolvedValue(CATALOG);
  nav.page.params = { id: "41" };
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

function uploading(...uploads: Upload[]): void {
  for (const upload of uploads) {
    api.uploadModel.mockReturnValueOnce({ done: Promise.resolve(upload), cancel: vi.fn() });
  }
}

function threeMf(id: string, found: ModelDetails | null = details()): Upload {
  return { id, name: `${id}.3mf`, size: 3, kind: "3mf", details: found };
}

async function pickFile(name: string): Promise<void> {
  await fireEvent.change(screen.getByLabelText("Model file"), {
    target: { files: [new File(["abc"], name)] },
  });
}

async function newRequestWith(upload: Upload): Promise<void> {
  uploading(upload);
  render(NewPage);
  await userEvent.type(await screen.findByLabelText("Title"), "Badge");
  await pickFile(upload.name);
  await screen.findByRole("list", { name: "The model's filaments" });
}

function rows(): HTMLElement[] {
  return within(screen.getByRole("list", { name: "The model's filaments" }))
    .getAllByRole("listitem")
    .filter((item) => item.parentElement?.getAttribute("aria-label") === "The model's filaments");
}

function rowFor(number: number): HTMLElement {
  return rows()[number - 1];
}

describe("A filament choice for each model filament", () => {
  it("offers a row per model filament with similar products suggested, none chosen", async () => {
    await newRequestWith(threeMf("u1"));

    expect(rows()).toHaveLength(3);
    const black = rowFor(2);
    expect(black).toHaveTextContent("Filament 2 · PLA");
    expect(within(black).getByLabelText("Filament 2 color #000000")).toBeVisible();
    expect(
      within(black)
        .getAllByRole("button", { name: /^Use .* for Filament 2$/ })
        .map((b) => b.getAttribute("aria-label")),
    ).toEqual(["Use Black PLA for Filament 2", "Use Charcoal PETG for Filament 2"]);
    expect(within(rowFor(1)).queryByRole("button", { name: /^Use / })).toBeNull();
    expect(screen.queryByRole("textbox", { name: /^Note for/ })).toBeNull();
  });

  it("still offers the suggestions when the stock couldn't be loaded", async () => {
    stock.getInventory.mockRejectedValue(new ApiError(0, "down"));
    api.submitRequest.mockResolvedValue(request({ id: 43 }));
    const one = details();
    one.model_filaments = [one.model_filaments[1]];
    await newRequestWith(threeMf("u1", one));

    await userEvent.click(screen.getByRole("button", { name: "Use Charcoal PETG for Filament 2" }));

    expect(rowFor(1)).toHaveTextContent("Charcoal PETG PETG · 2 sealed");
    await userEvent.click(screen.getByRole("button", { name: "Submit request" }));
    expect(api.submitRequest).toHaveBeenCalledWith(
      expect.objectContaining({ choices: [{ product_id: 8, note: "", model_filament: 2 }] }),
    );
  });

  it("labels a sliced file's rows with their grams", async () => {
    await newRequestWith(threeMf("u1", slicedDetails()));

    expect(rows().map((row) => within(row).getByText(/^Filament \d/).textContent)).toEqual([
      "Filament 1 · PLA · 3 g",
      "Filament 2 · PLA · 1 g",
      "Filament 3 · PETG · 1 g",
    ]);
  });

  it("refuses to submit until every model filament has a choice", async () => {
    await newRequestWith(threeMf("u1"));

    await userEvent.click(screen.getByRole("button", { name: "Use Black PLA for Filament 2" }));
    await userEvent.click(screen.getByRole("button", { name: "Submit request" }));

    const summary = screen.getByRole("alert");
    expect(summary).toHaveTextContent("Fix 1 thing before submitting");
    expect(summary).toHaveTextContent(UNASSIGNED);
    expect(api.submitRequest).not.toHaveBeenCalled();
  });

  it("takes any product or catalog color for a row, and one product for two", async () => {
    api.submitRequest.mockResolvedValue(request({ id: 43 }));
    await newRequestWith(threeMf("u1"));

    await userEvent.click(screen.getByRole("button", { name: "Use Black PLA for Filament 2" }));
    await userEvent.click(
      within(rowFor(1)).getByRole("button", { name: "Search for Filament 1's filament" }),
    );
    expect(screen.getByLabelText("Add filament")).toHaveFocus();
    expect(screen.getByText(/Choosing for Filament 1\./)).toBeVisible();
    await userEvent.type(screen.getByLabelText("Add filament"), "black");
    await userEvent.click(screen.getByRole("button", { name: "Use Black PLA for Filament 1" }));
    await userEvent.click(
      within(rowFor(3)).getByRole("button", { name: "Search for Filament 3's filament" }),
    );
    await userEvent.clear(screen.getByLabelText("Add filament"));
    await userEvent.type(screen.getByLabelText("Add filament"), "pink");
    await userEvent.click(
      screen.getByRole("button", { name: "Use Hot Pink PLA Basic for Filament 3" }),
    );
    await userEvent.type(screen.getByLabelText("Note for Black PLA (Filament 2)"), "badge");
    await userEvent.click(screen.getByRole("button", { name: "Submit request" }));

    expect(api.submitRequest).toHaveBeenCalledWith(
      expect.objectContaining({
        upload_id: "u1",
        choices: [
          { product_id: 7, note: "badge", model_filament: 2 },
          { product_id: 7, note: "", model_filament: 1 },
          { catalog_color: "hot-pink", note: "", model_filament: 3 },
        ],
      }),
    );
  });

  it("is as it was for a file with no model filaments", async () => {
    uploading(threeMf("u1", slicedDetails({ model_filaments: [] })));
    render(NewPage);
    await screen.findByLabelText("Title");

    await pickFile("u1.3mf");

    await screen.findByRole("heading", { name: "From the model file" });
    expect(screen.queryByRole("list", { name: "The model's filaments" })).toBeNull();
    expect(screen.getByRole("list", { name: "Filament choices, in order" })).toBeVisible();
  });

  it("sends a choice with no model filament beside the assigned ones", async () => {
    api.submitRequest.mockResolvedValue(request({ id: 43 }));
    const one = projectDetails();
    one.model_filaments = [one.model_filaments[0]];
    await newRequestWith(threeMf("u1", one));

    await userEvent.type(screen.getByLabelText("Add filament"), "charcoal");
    await userEvent.click(screen.getByRole("button", { name: "Add Charcoal PETG" }));
    await userEvent.click(
      screen.getByRole("button", { name: "Use your Charcoal PETG choice for Filament 1" }),
    );
    await userEvent.clear(screen.getByLabelText("Add filament"));
    await userEvent.type(screen.getByLabelText("Add filament"), "black");
    await userEvent.click(screen.getByRole("button", { name: "Add Black PLA" }));
    await userEvent.click(screen.getByRole("button", { name: "Submit request" }));

    expect(api.submitRequest).toHaveBeenCalledWith(
      expect.objectContaining({
        choices: [
          { product_id: 8, note: "", model_filament: 1 },
          { product_id: 7, note: "", model_filament: null },
        ],
      }),
    );
  });

  it("shows the server's refusal of the assignments", async () => {
    api.submitRequest.mockRejectedValue(
      new ApiError(422, "invalid", { problems: { choices: UNASSIGNED } }),
    );
    const one = details();
    one.model_filaments = [one.model_filaments[1]];
    await newRequestWith(threeMf("u1", one));

    await userEvent.click(screen.getByRole("button", { name: "Use Black PLA for Filament 2" }));
    await userEvent.click(screen.getByRole("button", { name: "Submit request" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(UNASSIGNED);
  });
});

describe("Replacing or removing the file", () => {
  it("clears the assignments and keeps each choice, ready to assign again", async () => {
    uploading(threeMf("u2"));
    api.getRequest.mockResolvedValue(
      request({
        can_edit: true,
        model_details: details(),
        choices: [
          choice({ id: 1, name: "Hot Pink PLA Basic", model_filament: 1 }),
          choice({
            id: 2,
            kind: "product",
            name: "Black PLA",
            hexes: ["000000"],
            product_id: 7,
            catalog_color: null,
            model_filament: 2,
          }),
          choice({
            id: 3,
            kind: "product",
            name: "Black PLA",
            hexes: ["000000"],
            product_id: 7,
            catalog_color: null,
            model_filament: 3,
          }),
        ],
      }),
    );
    render(EditPage);

    await screen.findByRole("list", { name: "The model's filaments" });
    expect(within(rowFor(1)).getByText("Hot Pink PLA Basic")).toBeVisible();
    expect(within(rowFor(3)).getByText("Black PLA")).toBeVisible();

    await pickFile("u2.3mf");
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: /^Clear the choice/ })).toBeNull(),
    );

    const others = screen.getByRole("list", { name: "Other filament choices, in order" });
    expect(
      within(others)
        .getAllByRole("listitem")
        .map((item) =>
          within(item)
            .getByText(/Choice \d:/)
            .parentElement?.textContent?.trim(),
        ),
    ).toEqual(["Choice 1: Hot Pink PLA Basic", "Choice 2: Black PLA", "Choice 3: Black PLA"]);

    await userEvent.click(
      within(rowFor(1)).getByRole("button", {
        name: "Use your Hot Pink PLA Basic choice for Filament 1",
      }),
    );
    expect(within(rowFor(1)).getByText("Hot Pink PLA Basic")).toBeVisible();
  });

  it("keeps the assignments when an upload is cancelled", async () => {
    const cancel = vi.fn();
    api.uploadModel.mockReturnValue({ done: new Promise(() => {}), cancel });
    api.getRequest.mockResolvedValue(
      request({
        can_edit: true,
        model_details: details(),
        choices: [choice({ id: 1, name: "Hot Pink PLA Basic", model_filament: 1 })],
      }),
    );
    render(EditPage);
    await screen.findByRole("list", { name: "The model's filaments" });

    await pickFile("u2.3mf");
    await userEvent.click(await screen.findByRole("button", { name: /^Cancel/ }));

    expect(within(rowFor(1)).getByText("Hot Pink PLA Basic")).toBeVisible();
  });

  it("clears the assignments when the file is removed, and sends them cleared", async () => {
    api.editRequest.mockResolvedValue(request());
    api.getRequest.mockResolvedValue(
      request({
        can_edit: true,
        model_details: details(),
        choices: [choice({ id: 1, name: "Hot Pink PLA Basic", model_filament: 1 })],
      }),
    );
    render(EditPage);
    await screen.findByRole("list", { name: "The model's filaments" });

    await userEvent.click(screen.getByRole("button", { name: "Remove wingspan.3mf" }));
    await userEvent.click(screen.getByRole("button", { name: "Save changes" }));

    expect(screen.queryByRole("list", { name: "The model's filaments" })).toBeNull();
    expect(api.editRequest).toHaveBeenCalledWith(
      41,
      expect.objectContaining({
        remove_file: true,
        choices: [{ catalog_color: "hot-pink", note: "", model_filament: null }],
      }),
    );
  });

  it("lets a row's choice be changed", async () => {
    api.getRequest.mockResolvedValue(
      request({
        can_edit: true,
        model_details: details(),
        choices: [choice({ id: 1, name: "Hot Pink PLA Basic", model_filament: 1 })],
      }),
    );
    render(EditPage);
    await screen.findByRole("list", { name: "The model's filaments" });

    await userEvent.click(screen.getByRole("button", { name: "Clear the choice for Filament 1" }));

    expect(
      within(rowFor(1)).getByRole("button", {
        name: "Use your Hot Pink PLA Basic choice for Filament 1",
      }),
    ).toBeVisible();
  });
});

describe("The assigned choice, on the request", () => {
  it("shows each model filament's assigned choice in From the model file", async () => {
    api.getRequest.mockResolvedValue(
      request({
        model_details: projectDetails(),
        choices: [
          choice({ id: 1, name: "Hot Pink PLA Basic", model_filament: 2 }),
          choice({ id: 2, name: "Jade White PLA Basic", model_filament: null }),
        ],
      }),
    );
    render(DetailPage);

    const heading = await screen.findByRole("heading", { name: "From the model file" });
    const list = within(heading.closest("section")!).getByRole("list", {
      name: "Model filaments",
    });

    const texts = within(list)
      .getAllByRole("listitem")
      .map((item) => (item.textContent ?? "").replace(/\s+/g, " ").trim());
    expect(texts).toEqual([
      "Filament 1 · PLA",
      "Filament 2 · PLA · Chosen: Hot Pink PLA Basic",
      "Filament 3 · PLA",
    ]);
  });
});
