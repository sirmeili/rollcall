// Shares from other apps in the phone app: a link shared to RollCall, the choice between a
// print request and filament, the new request form it opens, and leaving it.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { createRawSnippet, type Component } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Me } from "#lib/api/types.ts";
import { browserBridge, setBridge, type PhoneFile } from "#lib/phone/bridge.ts";
import { savePairing } from "#lib/phone/pairing-store.ts";
import { fakeBridge, fakeFetch, PAIRING, type FakeBridge } from "../test/fake-bridge.ts";
import { me, product, summary } from "../test/fixtures.ts";
import { request } from "../test/request-fixtures.ts";
import { shoppingList } from "../test/shopping-fixtures.ts";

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
const ShoppingListPage = (await import("./shopping-list/+page.svelte")).default;

/** The pages a share leads to, by path. */
const PAGES: Record<string, Component> = {
  "/share": SharePage,
  "/requests/new": NewRequestPage,
  "/shopping-list": ShoppingListPage,
};

const children = createRawSnippet(() => ({ render: () => "<p>page content</p>" }));
const LINK_TEXT = "Check out this model on MakerWorld! https://makerworld.com/en/models/123 #3dp";
const REQUESTER = me("viewer", { id: 2, username: "sam", requester: true });

let native: FakeBridge;
let submitted: unknown[];
/** What the shopping list's Add form sent, by path. */
let shopped: { path: string; body: unknown }[];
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
  shopped = [];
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
      "GET /api/v1/shopping-list": () => ({ status: 200, body: shoppingList() }),
      "GET /api/v1/products": () => ({
        status: 200,
        body: [product({ id: 7, display_name: "Blue PLA" })],
      }),
      "POST /api/v1/shopping-list/hand-reasons": (body) => {
        shopped.push({ path: "hand-reasons", body });
        return { status: 201, body: shoppingList() };
      },
      "POST /api/v1/shopping-list/suggestions": (body) => {
        shopped.push({ path: "suggestions", body });
        return { status: 201, body: shoppingList() };
      },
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

describe("filament from a shared link", () => {
  const ROLES = [
    { role: "viewer", requester: true, button: "Suggest", path: "suggestions" },
    { role: "viewer", requester: false, button: "Suggest", path: "suggestions" },
    { role: "editor", requester: true, button: "Add", path: "hand-reasons" },
    { role: "editor", requester: false, button: "Add", path: "hand-reasons" },
    { role: "admin", requester: true, button: "Add", path: "hand-reasons" },
    { role: "admin", requester: false, button: "Add", path: "hand-reasons" },
  ] as const;

  /** Share a link as filament: Filament on the choice screen for a Requester, or straight
   * to the shopping list for anyone else. */
  async function openForm(requester = true): Promise<HTMLElement> {
    await share(LINK_TEXT);
    if (requester) await userEvent.click(screen.getByRole("button", { name: "Filament" }));
    await waitFor(() => expect(wentTo()).toEqual(["/shopping-list", { replaceState: true }]));
    follow();
    return screen.findByRole("form", { name: "Add to shopping list" });
  }

  /** Pick Blue PLA in the open Add form and send it with `button`. */
  async function pickAndSend(button: string): Promise<void> {
    await userEvent.type(screen.getByRole("searchbox"), "Blue");
    await userEvent.click(await screen.findByRole("radio", { name: /Blue PLA/ }));
    await userEvent.click(screen.getByRole("button", { name: button }));
    await waitFor(() => expect(shopped).toHaveLength(1));
  }

  it.each(ROLES)(
    "opens the $button form for a $role (Requester: $requester), and submits as it does today",
    async ({ role, requester, button, path }) => {
      signIn(me(role, { requester }));
      await openForm(requester);

      await pickAndSend(button);

      expect(shopped[0]).toEqual({ path, body: { product_id: 7, spools: 1 } });
      expect(JSON.stringify(shopped[0])).not.toContain("Check out this model");
      await waitFor(() =>
        expect(
          screen.queryByRole("form", { name: "Add to shopping list" }),
        ).not.toBeInTheDocument(),
      );
    },
  );

  it.each(ROLES.filter((r) => !r.requester))(
    "gives a $role who isn't a Requester no choice screen",
    async ({ role }) => {
      signIn(me(role, { requester: false }));
      await share(LINK_TEXT);

      expect(screen.queryByRole("button", { name: "Filament" })).not.toBeInTheDocument();
      await waitFor(() => expect(wentTo()).toEqual(["/shopping-list", { replaceState: true }]));
    },
  );

  it("starts with nothing picked and shows the full shared text as a reminder", async () => {
    await openForm();

    expect(screen.getByRole("searchbox")).toHaveValue("");
    expect(screen.queryByRole("radio", { checked: true })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Suggest" })).toBeDisabled();
    expect(screen.getByRole("note", { name: "Shared" })).toHaveTextContent(LINK_TEXT);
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

  it("leaves Back to go back a page once the form is submitted", async () => {
    const back = vi.spyOn(history, "back").mockImplementation(() => {});
    await openForm();
    await pickAndSend("Suggest");
    await waitFor(() =>
      expect(screen.queryByRole("note", { name: "Shared" })).not.toBeInTheDocument(),
    );
    nav.goto.mockReset();

    native.pressBack(true);

    expect(back).toHaveBeenCalled();
    expect(nav.goto).not.toHaveBeenCalled();
    back.mockRestore();
  });

  it("has no form open, and no reminder, when the shopping list is opened by hand", async () => {
    await share(LINK_TEXT);
    open("/shopping-list");

    expect(await screen.findByRole("button", { name: "Add to shopping list" })).toBeInTheDocument();
    expect(screen.queryByRole("form", { name: "Add to shopping list" })).not.toBeInTheDocument();
    expect(screen.queryByRole("note", { name: "Shared" })).not.toBeInTheDocument();
  });
});

describe("a share with no one signed in", () => {
  /** Sign out, share `text`, and follow the app to the sign-in page it asks for. */
  async function shareSignedOut(text: string = LINK_TEXT): Promise<void> {
    cleanup();
    session.user = null;
    nav.goto.mockReset();
    at("/scan");
    render(Layout, { children });
    native.share({ kind: "text", text });
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));
    cleanup();

    // The share page opened: signed out, the app asks to sign in and comes back to it.
    nav.goto.mockReset();
    at("/share");
    render(Layout, { children });
    await waitFor(() =>
      expect(nav.goto).toHaveBeenCalledWith("/login?next=%2Fshare", { replaceState: true }),
    );
  }

  it("asks to sign in, then carries on to the choice screen for a Requester", async () => {
    await shareSignedOut();

    signIn(me("editor", { requester: true }));
    open("/share");

    expect(screen.getByRole("button", { name: "Print request" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Filament" })).toBeInTheDocument();
  });

  it("carries on as the user who signed in, following their Requester permission", async () => {
    await shareSignedOut();

    signIn(me("viewer", { requester: false }));
    open("/share");

    await waitFor(() => expect(wentTo()).toEqual(["/shopping-list", { replaceState: true }]));
    follow();
    expect(await screen.findByRole("form", { name: "Add to shopping list" })).toBeInTheDocument();
    expect(screen.getByRole("note", { name: "Shared" })).toHaveTextContent(LINK_TEXT);
  });

  it("carries a message through sign-in", async () => {
    await shareSignedOut("no address here");

    signIn(REQUESTER);
    open("/share");

    expect(screen.getByRole("alert")).toHaveTextContent("RollCall can take a file or a link");
  });

  it("keeps the share in memory only, never in the phone's storage", async () => {
    await shareSignedOut();

    const stored = [...native.storage.values(), JSON.stringify({ ...localStorage })].join("\n");
    expect(stored).not.toContain("makerworld");
  });
});

describe("a share on a phone that isn't paired", () => {
  /** Unpair the phone (with `server` chosen to sign in to, and `user` signed in, while it is
   * being set up), share a link from Pairing, and open the share page it leads to. */
  async function shareUnpaired(server: string | null = null, user: Me | null = null) {
    cleanup();
    await phone.unpair();
    if (server) await phone.chooseServer(server);
    session.user = user;
    nav.goto.mockReset();
    at("/pair");
    render(Layout, { children });
    native.share({ kind: "text", text: LINK_TEXT });
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));
    cleanup();

    nav.goto.mockReset();
    at("/share");
    render(Layout, { children });
    await screen.findByText("page content");
    open("/share");
  }

  it.each([
    { setup: "a new phone", server: null, user: null },
    { setup: "a phone with a server chosen", server: PAIRING.url, user: null },
    { setup: "a phone being set up by a signed-in user", server: PAIRING.url, user: REQUESTER },
  ])("says to set RollCall up first on $setup, and opens no form", async ({ server, user }) => {
    await shareUnpaired(server, user);

    expect(screen.getByRole("alert")).toHaveTextContent("Set up RollCall first");
    expect(screen.queryByRole("button", { name: "Print request" })).not.toBeInTheDocument();
    expect(nav.goto).not.toHaveBeenCalledWith("/pair", { replaceState: true });
    expect(nav.goto).not.toHaveBeenCalledWith(expect.stringMatching(/^\/login/), {
      replaceState: true,
    });
  });

  it("goes to Pairing on OK", async () => {
    await shareUnpaired();

    await userEvent.click(screen.getByRole("button", { name: "OK" }));

    expect(wentTo()).toEqual(["/pair", { replaceState: true }]);
  });

  it("goes to Pairing on Back", async () => {
    await shareUnpaired();

    native.pressBack(true);

    expect(wentTo()).toEqual(["/pair", { replaceState: true }]);
  });

  it("drops the share: finishing Pairing doesn't bring it back", async () => {
    await shareUnpaired();
    await userEvent.click(screen.getByRole("button", { name: "OK" }));

    await savePairing(PAIRING, "AABB");
    await phone.load();
    signIn(REQUESTER);

    expectDropped();
  });
});

describe("a shared file RollCall couldn't read", () => {
  async function shareUnreadable(): Promise<void> {
    nav.goto.mockReset();
    native.share({ kind: "unreadable" });
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));
    follow();
  }

  it.each([
    { who: "a Requester", user: REQUESTER, says: "RollCall couldn't read that file" },
    {
      who: "someone who isn't a Requester",
      user: me("editor", { requester: false }),
      says: "You can't submit print requests",
    },
  ])("tells $who what stops it, and opens no form", async ({ user, says }) => {
    signIn(user);
    await shareUnreadable();

    expect(screen.getByRole("alert")).toHaveTextContent(says);
    expect(screen.queryByRole("button", { name: "Print request" })).not.toBeInTheDocument();
    expect(nav.goto).not.toHaveBeenCalledWith("/requests/new", expect.anything());
    expect(nav.goto).not.toHaveBeenCalledWith("/shopping-list", expect.anything());
  });

  it("goes to the opening screen and drops the share on OK", async () => {
    await shareUnreadable();

    await userEvent.click(screen.getByRole("button", { name: "OK" }));

    expect(wentTo()).toEqual(["/scan", { replaceState: true }]);
    expectDropped();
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
    "opens the new request form for a %s who is a Requester",
    async (role) => {
      signIn(me(role, { requester: true }));
      await openForm();

      expect(screen.getByRole("progressbar", { name: "Uploading dragon.3mf" })).toBeVisible();
    },
  );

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

describe("a model file the phone uploads itself", () => {
  const SHARED: PhoneFile = {
    source: "/data/cache/shared/1",
    name: "dragon.3mf",
    size: 84_397_671,
    shared: true,
  };
  const PICKED: PhoneFile = {
    source: "content://docs/document/7",
    name: "castle.stl",
    size: 104_857_600,
    shared: false,
  };
  const UPLOADED = JSON.stringify({ id: "u1", name: "dragon.3mf", size: 3, kind: "3mf" });

  beforeEach(() => {
    // The phone app never uploads a model through XMLHttpRequest, which its native HTTP carries.
    vi.stubGlobal("XMLHttpRequest", function refused() {
      throw new Error("XMLHttpRequest used");
    });
  });

  async function openShared(file: PhoneFile = SHARED): Promise<void> {
    nav.goto.mockReset();
    native.share({ kind: "file", file });
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));
    follow();
    await waitFor(() => expect(wentTo()).toEqual(["/requests/new", { replaceState: true }]));
    follow();
    await screen.findByLabelText("Title");
  }

  it("uploads a shared file from the phone's copy, with its progress", async () => {
    await openShared();

    expect(native.uploads).toHaveLength(1);
    expect(native.uploads[0]?.file).toEqual(SHARED);
    expect(native.uploads[0]?.url).toBe(
      "https://filament.example.com/api/v1/requests/uploads?name=dragon.3mf",
    );
    native.uploads[0]?.progress(37);
    expect(await screen.findByText("Uploading… 37% · 80.5 MB")).toBeVisible();
    expect(native.letGoOf).toEqual([]);
  });

  it("deletes the shared copy once it has uploaded", async () => {
    await openShared();

    native.uploads[0]?.end({ status: 201, body: UPLOADED });

    expect(await screen.findByText("1 KB · uploaded")).toBeVisible();
    expect(native.letGoOf).toEqual([SHARED]);
  });

  it("says an upload that dropped failed, keeps the copy for Try again, and deletes it on Remove", async () => {
    await openShared();
    native.uploads[0]?.progress(52);

    native.uploads[0]?.end({ failed: "dropped" });

    expect(await screen.findByText("Upload failed at 52%: Cannot reach the server.")).toBeVisible();
    expect(native.letGoOf).toEqual([]);
    await userEvent.click(screen.getByRole("button", { name: "Try uploading dragon.3mf again" }));
    expect(native.uploads).toHaveLength(2);
    expect(native.uploads[1]?.file).toEqual(SHARED);
    native.uploads[1]?.end({
      status: 422,
      body: JSON.stringify({ detail: { problems: { file: "That isn't a 3MF or STL file." } } }),
    });
    await userEvent.click(await screen.findByRole("button", { name: "Remove dragon.3mf" }));
    expect(native.letGoOf).toEqual([SHARED]);
  });

  it("cancels the phone's upload and deletes the copy", async () => {
    await openShared();

    await userEvent.click(screen.getByRole("button", { name: "Cancel uploading dragon.3mf" }));

    expect(native.uploads[0]?.cancelled).toBe(true);
    expect(native.letGoOf).toEqual([SHARED]);
    expect(screen.getByText("Drag a 3MF or STL file here")).toBeVisible();
  });

  it("deletes the copy when the form is left before it uploads", async () => {
    await openShared();

    shown?.unmount();
    shown = null;

    expect(native.letGoOf).toEqual([SHARED]);
  });

  it("deletes the copy of a shared file that isn't a 3MF or STL", async () => {
    const photo = { ...SHARED, name: "IMG_2041.jpg" };
    await openShared(photo);

    expect(
      screen.getByText("IMG_2041.jpg isn't a 3MF or STL file. Choose a .3mf or .stl file."),
    ).toBeVisible();
    expect(native.uploads).toHaveLength(0);
    expect(native.letGoOf).toEqual([photo]);
  });

  it("deletes the copy of a shared file replaced by a newer share before a form took it", async () => {
    nav.goto.mockReset();
    native.share({ kind: "file", file: SHARED });
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));

    native.share({ kind: "text", text: LINK_TEXT });

    await waitFor(() => expect(native.letGoOf).toEqual([SHARED]));
  });

  it("deletes the copy when New request is left before its form shows", async () => {
    nav.goto.mockReset();
    native.share({ kind: "file", file: SHARED });
    await waitFor(() => expect(nav.goto).toHaveBeenCalledWith("/share"));
    follow();
    await waitFor(() => expect(wentTo()).toEqual(["/requests/new", { replaceState: true }]));
    // The form's options never load, so it never shows.
    vi.stubGlobal("fetch", () => new Promise(() => {}));
    follow();
    expect(screen.getByText("Loading…")).toBeVisible();

    shown?.unmount();
    shown = null;

    expect(native.letGoOf).toEqual([SHARED]);
  });

  describe("Choose file", () => {
    async function openByHand(): Promise<void> {
      open("/requests/new");
      await screen.findByLabelText("Title");
    }

    it("opens Android's document picker and uploads the picked file from the phone", async () => {
      native.picks = [{ ...PICKED, size: 3_000_000 }];
      await openByHand();

      await userEvent.click(screen.getByRole("button", { name: /Choose file/ }));

      expect(
        await screen.findByRole("progressbar", { name: "Uploading castle.stl" }),
      ).toBeVisible();
      expect(native.uploads[0]?.file).toEqual({ ...PICKED, size: 3_000_000 });
      native.uploads[0]?.end({ status: 201, body: UPLOADED });
      expect(await screen.findByText("1 KB · uploaded")).toBeVisible();
    });

    it("does nothing when nothing is picked, or the picker fails", async () => {
      let asked = 0;
      native.pickFile = () =>
        ++asked === 1 ? Promise.resolve(null) : Promise.reject(new Error("no picker"));
      await openByHand();

      await userEvent.click(screen.getByRole("button", { name: /Choose file/ }));
      await userEvent.click(screen.getByRole("button", { name: /Choose file/ }));

      expect(asked).toBe(2);
      expect(native.uploads).toHaveLength(0);
      expect(screen.getByText("Drag a 3MF or STL file here")).toBeVisible();
    });

    it("lets go of a file picked after the form was left, and uploads nothing", async () => {
      let answer: (file: PhoneFile | null) => void = () => {};
      native.pickFile = () => new Promise((resolve) => (answer = resolve));
      await openByHand();
      await userEvent.click(screen.getByRole("button", { name: /Choose file/ }));

      shown?.unmount();
      shown = null;
      answer({ ...PICKED, size: 3 });

      await waitFor(() => expect(native.letGoOf).toEqual([{ ...PICKED, size: 3 }]));
      expect(native.uploads).toHaveLength(0);
    });

    it("checks the picked file's size before uploading", async () => {
      native.picks = [PICKED];
      await openByHand();

      await userEvent.click(screen.getByRole("button", { name: /Choose file/ }));

      expect(
        await screen.findByText("castle.stl is 100.0 MB. Files can be up to 95 MB."),
      ).toBeVisible();
      expect(native.uploads).toHaveLength(0);
    });

    it("replaces an uploaded file with one picked", async () => {
      await openShared();
      native.uploads[0]?.end({ status: 201, body: UPLOADED });
      native.picks = [{ ...PICKED, size: 3 }];

      await userEvent.click(await screen.findByRole("button", { name: "Replace dragon.3mf" }));

      expect(
        await screen.findByRole("progressbar", { name: "Uploading castle.stl" }),
      ).toBeVisible();
      expect(native.uploads[1]?.file.name).toBe("castle.stl");
    });
  });
});
