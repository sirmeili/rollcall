// Shares from other apps in the phone app: a link shared to RollCall, the choice between a
// print request and filament, the new request form it opens, and leaving it.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { createRawSnippet, type Component } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Me } from "#lib/api/types.ts";
import { browserBridge, setBridge } from "#lib/phone/bridge.ts";
import { savePairing } from "#lib/phone/pairing-store.ts";
import { fakeBridge, fakeFetch, PAIRING, type FakeBridge } from "../test/fake-bridge.ts";
import { me, product, summary } from "../test/fixtures.ts";
import { request } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto, beforeNavigate: vi.fn() }));

const { session } = await import("#lib/auth/session.svelte.ts");
const { phone } = await import("#lib/phone/phone-state.svelte.ts");
const Layout = (await import("./+layout.svelte")).default;
const SharePage = (await import("./share/+page.svelte")).default;
const NewRequestPage = (await import("./requests/new/+page.svelte")).default;

/** The pages a share leads to, by path. */
const PAGES: Record<string, Component> = {
  "/share": SharePage,
  "/requests/new": NewRequestPage,
};

const children = createRawSnippet(() => ({ render: () => "<p>page content</p>" }));
const LINK_TEXT = "Check out this model on MakerWorld! https://makerworld.com/en/models/123 #3dp";
const REQUESTER = me("viewer", { id: 2, username: "sam", requester: true });

let native: FakeBridge;
let submitted: unknown[];
/** The page on screen, inside the Layout's place. */
let shown: { unmount: () => void } | null;

function at(path: string): void {
  nav.page.url = new URL(path, "https://localhost");
}

function signIn(user: Me): void {
  session.user = user;
  session.loaded = true;
}

/** Where the app went last, as `goto` was asked. */
function wentTo(): unknown[] {
  return nav.goto.mock.calls.at(-1) ?? [];
}

/** Open `path`'s page in place of the one shown, as the router would. The Layout stays. */
function open(path: string): void {
  shown?.unmount();
  at(path);
  const page = PAGES[path];
  if (!page) throw new Error(`no page for ${path}`);
  shown = render(page);
}

/** Open the page the app last went to. */
function follow(): void {
  open(String(wentTo()[0]));
}

/** Share text with the app open (the Layout listening), then open the page it leads to. */
async function share(text: string): Promise<void> {
  nav.goto.mockReset();
  native.share({ kind: "text", text });
  await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));
  follow();
}

/** Open the share page again: with the share dropped, it sends the app to the opening
 * screen. */
function expectDropped(): void {
  nav.goto.mockReset();
  open("/share");
  expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
}

beforeEach(async () => {
  native = fakeBridge();
  setBridge(native);
  nav.goto.mockReset();
  submitted = [];
  shown = null;
  vi.stubGlobal(
    "fetch",
    fakeFetch({
      "GET /api/v1/devices/provisioning": () => ({ status: 200, body: { kdf_salt: "AABB" } }),
      "POST /api/v1/devices/heartbeat": () => ({ status: 204 }),
      "GET /api/v1/inventory": () => ({
        status: 200,
        body: [summary({ product: product({ id: 7, display_name: "Blue PLA" }) })],
      }),
      "GET /api/v1/catalog": () => ({ status: 503, body: { detail: "No catalog" } }),
      "POST /api/v1/requests": (body) => {
        submitted.push(body);
        return { status: 201, body: request({ id: 43 }) };
      },
    }),
  );
  await savePairing(PAIRING, "AABB");
  await phone.load();
  signIn(REQUESTER);
  at("/spools/7");
  render(Layout, { children });
  await screen.findByText("page content");
});

afterEach(async () => {
  cleanup();
  setBridge(native);
  await phone.unpair();
  phone.loaded = false;
  session.user = null;
  session.loaded = false;
  setBridge(browserBridge);
  vi.unstubAllGlobals();
});

describe("a share reaching the app", () => {
  it("is delivered once, even when sent before the app listens", async () => {
    cleanup();
    nav.goto.mockReset();
    native.share({ kind: "text", text: LINK_TEXT });

    render(Layout, { children });
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));
    cleanup();
    render(Layout, { children });
    await screen.findByText("page content");

    expect(nav.goto.mock.calls.filter(([path]) => path === "/share")).toHaveLength(1);
  });

  it("replaces what's on screen, as a newer share replaces an older one", async () => {
    await share(LINK_TEXT);
    await userEvent.click(screen.getByRole("button", { name: "Print request" }));
    follow();
    await screen.findByLabelText("Title");

    await share("Try https://www.printables.com/model/9");
    await userEvent.click(screen.getByRole("button", { name: "Print request" }));
    follow();

    expect(await screen.findByLabelText(/Link/)).toHaveValue("https://www.printables.com/model/9");
  });
});

describe("the choice screen", () => {
  it("asks a Requester sharing a link whether it's a print request or filament", async () => {
    await share(LINK_TEXT);

    expect(screen.getByRole("heading", { name: "What is this for?" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Print request" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Filament" })).toBeInTheDocument();
  });

  it.each(["viewer", "editor", "admin"] as const)("asks a %s who is a Requester", async (role) => {
    signIn(me(role, { requester: true }));
    await share(LINK_TEXT);

    expect(screen.getByRole("button", { name: "Print request" })).toBeInTheDocument();
  });

  it.each(["viewer", "editor", "admin"] as const)(
    "doesn't ask a %s who isn't a Requester, and goes to the shopping list",
    async (role) => {
      signIn(me(role, { requester: false }));
      await share(LINK_TEXT);

      await waitFor(() => expect(wentTo()).toEqual(["/shopping-list", { replaceState: true }]));
      expect(screen.queryByRole("button", { name: "Print request" })).not.toBeInTheDocument();
    },
  );

  it("goes to the shopping list for Filament", async () => {
    await share(LINK_TEXT);

    await userEvent.click(screen.getByRole("button", { name: "Filament" }));

    expect(wentTo()).toEqual(["/shopping-list", { replaceState: true }]);
  });

  it("says RollCall can take a file or a link when the text has no web address", async () => {
    await share("Remember to buy more PLA, ftp://files.example.com/a");

    expect(screen.getByRole("alert")).toHaveTextContent("RollCall can take a file or a link");
    expect(screen.queryByRole("button", { name: "Print request" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Filament" })).not.toBeInTheDocument();
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
  });

  it("goes to the opening screen and drops the share on Cancel", async () => {
    await share(LINK_TEXT);

    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
    expectDropped();
  });

  it("goes to the opening screen and drops the share on Back", async () => {
    await share(LINK_TEXT);

    native.pressBack(true);

    expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
    expectDropped();
  });

  it("goes to the opening screen this phone is set to", async () => {
    await phone.chooseOpenOn("stock");
    await share(LINK_TEXT);

    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(wentTo()).toEqual(["/", { replaceState: true }]);
  });

  it("leaves the message for the opening screen on OK", async () => {
    await share("no address here");

    await userEvent.click(screen.getByRole("button", { name: "OK" }));

    expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
  });
});

describe("a print request from a shared link", () => {
  async function openForm(text: string = LINK_TEXT): Promise<void> {
    await share(text);
    await userEvent.click(screen.getByRole("button", { name: "Print request" }));
    expect(wentTo()).toEqual(["/requests/new", { replaceState: true }]);
    follow();
    await screen.findByLabelText("Title");
  }

  it("opens the new request form with the link filled in and the title empty", async () => {
    await openForm();

    expect(screen.getByLabelText(/Link/)).toHaveValue("https://makerworld.com/en/models/123");
    expect(screen.getByLabelText("Title")).toHaveValue("");
  });

  it("takes the first http or https address in the text", async () => {
    await openForm("ftp://a.example/x then http://one.example/a and https://two.example/b");

    expect(screen.getByLabelText(/Link/)).toHaveValue("http://one.example/a");
  });

  it("leaves out the punctuation of the sentence around the address", async () => {
    await openForm("Found it (https://www.printables.com/model/9-dragon).");

    expect(screen.getByLabelText(/Link/)).toHaveValue("https://www.printables.com/model/9-dragon");
  });

  it("shows the full shared text as a reminder", async () => {
    await openForm();

    expect(screen.getByRole("note", { name: "Shared" })).toHaveTextContent(LINK_TEXT);
  });

  it("keeps the link editable and a file can still be added", async () => {
    await openForm();

    const link = screen.getByLabelText(/Link/);
    await userEvent.clear(link);
    await userEvent.type(link, "https://example.com/other");

    expect(link).toHaveValue("https://example.com/other");
    expect(screen.getByRole("button", { name: "Choose file" })).toBeEnabled();
  });

  it("submits as the form does today, without the reminder", async () => {
    await openForm();

    await userEvent.type(screen.getByLabelText("Title"), "Dragon");
    await userEvent.click(screen.getByRole("button", { name: "Add Blue PLA" }));
    await userEvent.click(screen.getByRole("button", { name: "Submit request" }));

    await waitFor(() => expect(submitted).toHaveLength(1));
    expect(submitted[0]).toEqual({
      title: "Dragon",
      notes: "",
      quantity: 1,
      needed_by: null,
      priority: "normal",
      link: "https://makerworld.com/en/models/123",
      choices: [{ product_id: 7, note: "", model_filament: null }],
      upload_id: null,
    });
    expect(JSON.stringify(submitted[0])).not.toContain("Check out this model");
    await waitFor(() => expect(wentTo()).toEqual(["/requests/43", { replaceState: true }]));
  });

  it("goes to the opening screen and drops the share on Cancel", async () => {
    await openForm();

    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
    expectDropped();
  });

  it("goes to the opening screen and drops the share on Back", async () => {
    await openForm();

    native.pressBack(true);

    expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
    expectDropped();
  });

  it("is a blank form, with no reminder, when New request is opened by hand", async () => {
    await share(LINK_TEXT);
    open("/requests/new");

    expect(await screen.findByLabelText(/Link/)).toHaveValue("");
    expect(screen.queryByRole("note", { name: "Shared" })).not.toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Cancel" })).toHaveAttribute("href", "/requests");
  });
});

describe("a print request from a shared file", () => {
  /** The model upload route, reached through XMLHttpRequest as the form uploads. The test
   * answers each upload as the server would. */
  class UploadXhr {
    static sent: UploadXhr[] = [];
    url = "";
    body: unknown = null;
    status = 0;
    responseText = "";
    withCredentials = false;
    upload: { onprogress: ((event: ProgressEvent) => void) | null } = { onprogress: null };
    onload: (() => void) | null = null;
    onerror: (() => void) | null = null;
    onabort: (() => void) | null = null;

    open(_method: string, url: string): void {
      this.url = url;
    }

    setRequestHeader(): void {}

    send(body: unknown): void {
      this.body = body;
      UploadXhr.sent.push(this);
    }

    abort(): void {
      this.onabort?.();
    }

    /** Answer the upload as uploaded. */
    uploaded(name: string): void {
      this.status = 201;
      this.responseText = JSON.stringify({ id: "u1", name, size: 12, kind: "3mf", details: null });
      this.onload?.();
    }
  }

  beforeEach(() => {
    UploadXhr.sent = [];
    vi.stubGlobal("XMLHttpRequest", UploadXhr);
  });

  function modelFile(name: string): File {
    return new File(["solid dragon"], name);
  }

  /** Share `file` with the app open, and open the page the share page leads to. */
  async function shareFile(file: File): Promise<void> {
    nav.goto.mockReset();
    native.share({ kind: "file", file });
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));
    follow();
  }

  async function openForm(file: File = modelFile("dragon.3mf")): Promise<void> {
    await shareFile(file);
    await waitFor(() => expect(wentTo()).toEqual(["/requests/new", { replaceState: true }]));
    follow();
    await screen.findByLabelText("Title");
  }

  it("opens the new request form straight away, uploading the file as if picked", async () => {
    const file = modelFile("dragon.3mf");
    await openForm(file);

    expect(screen.getByRole("progressbar", { name: "Uploading dragon.3mf" })).toBeVisible();
    expect(UploadXhr.sent).toHaveLength(1);
    expect(UploadXhr.sent[0]?.url).toContain("/api/v1/requests/uploads?name=dragon.3mf");
    expect(UploadXhr.sent[0]?.body).toBe(file);
    expect(screen.getByRole("note", { name: "Shared" })).toHaveTextContent("dragon.3mf");
  });

  it("submits the uploaded file as the form does today, without the reminder", async () => {
    await openForm();

    UploadXhr.sent[0]?.uploaded("dragon.3mf");
    expect(await screen.findByText("1 KB · uploaded")).toBeVisible();
    await userEvent.type(screen.getByLabelText("Title"), "Dragon");
    await userEvent.click(screen.getByRole("button", { name: "Add Blue PLA" }));
    await userEvent.click(screen.getByRole("button", { name: "Submit request" }));

    await waitFor(() => expect(submitted).toHaveLength(1));
    expect(submitted[0]).toEqual({
      title: "Dragon",
      notes: "",
      quantity: 1,
      needed_by: null,
      priority: "normal",
      link: null,
      choices: [{ product_id: 7, note: "", model_filament: null }],
      upload_id: "u1",
    });
    await waitFor(() => expect(wentTo()).toEqual(["/requests/43", { replaceState: true }]));
  });

  it("gives a file that isn't a 3MF or STL the upload's own error", async () => {
    await openForm(modelFile("IMG_2041.jpg"));

    expect(
      screen.getByText("IMG_2041.jpg isn't a 3MF or STL file. Choose a .3mf or .stl file."),
    ).toBeVisible();
    expect(UploadXhr.sent).toHaveLength(0);
    expect(screen.getByRole("note", { name: "Shared" })).toHaveTextContent("IMG_2041.jpg");
  });

  it("lets the file be removed and a link added", async () => {
    await openForm();
    UploadXhr.sent[0]?.uploaded("dragon.3mf");

    await userEvent.click(await screen.findByRole("button", { name: "Remove dragon.3mf" }));
    await userEvent.type(screen.getByLabelText(/Link/), "https://example.com/dragon");

    expect(screen.getByText("Drag a 3MF or STL file here")).toBeVisible();
    expect(screen.getByLabelText(/Link/)).toHaveValue("https://example.com/dragon");
  });

  it("lets the file be replaced", async () => {
    await openForm();
    UploadXhr.sent[0]?.uploaded("dragon.3mf");
    await screen.findByRole("button", { name: "Replace dragon.3mf" });

    const other = modelFile("castle.stl");
    await fireEvent.change(screen.getByLabelText("Model file"), { target: { files: [other] } });

    expect(screen.getByRole("progressbar", { name: "Uploading castle.stl" })).toBeVisible();
    expect(UploadXhr.sent[1]?.body).toBe(other);
  });

  it.each(["viewer", "editor", "admin"] as const)(
    "tells a %s who isn't a Requester they can't submit print requests",
    async (role) => {
      signIn(me(role, { requester: false }));
      await shareFile(modelFile("dragon.3mf"));

      expect(screen.getByRole("alert")).toHaveTextContent("You can't submit print requests");
      expect(nav.goto).not.toHaveBeenCalledWith("/requests/new", expect.anything());
      await userEvent.click(screen.getByRole("button", { name: "OK" }));
      expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
    },
  );

  it("goes to the opening screen and drops the share on Cancel", async () => {
    await openForm();

    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
    expectDropped();
  });
});
