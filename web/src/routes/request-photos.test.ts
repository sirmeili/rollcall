import { render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, onUnauthorized, setAccessToken, setApiBase } from "#lib/api/client.ts";
import type { Move, Photo } from "#lib/api/requests.ts";
import type { Me } from "#lib/api/types.ts";
import { setTimeZone } from "#lib/format.ts";
import { listenForBack } from "#lib/phone/back.ts";
import { browserBridge, setBridge } from "#lib/phone/bridge.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { type FakeBridge, fakeBridge, fakeFetch, PAIRING } from "../test/fake-bridge.ts";
import { me } from "../test/fixtures.ts";
import { request } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "41" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const api = vi.hoisted(() => ({
  getRequest: vi.fn(),
  moveRequest: vi.fn(),
  uploadPhoto: vi.fn(),
  addPhotos: vi.fn(),
  removePhoto: vi.fn(),
}));
vi.mock("#lib/api/requests.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/requests.ts")>()),
  ...api,
}));

const { session } = await import("#lib/auth/session.svelte.ts");
const DetailPage = (await import("./requests/[id]/+page.svelte")).default;

const FRANK = me("admin", { id: 1, username: "frank" });
const DANA = me("editor", { id: 3, username: "dana" });
const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });

const DONE_OR_FAILED: Move[] = [
  { to_status: "done", reason_required: false, photos: true },
  { to_status: "failed", reason_required: false, photos: false },
];

function photo(id: string, name: string): Photo {
  return { id, name, uploaded_at: "2026-11-18T14:00:00Z" };
}

function image(name: string, type = "image/jpeg", size = 1000): File {
  const file = new File(["x"], name, { type });
  Object.defineProperty(file, "size", { value: size });
  return file;
}

function signIn(user: Me): void {
  session.user = user;
  session.loaded = true;
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-18T15:00:00Z") });
  setTimeZone("UTC");
  viewport().phone = false;
  nav.page.params = { id: "41" };
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

async function openDone(user: Me = FRANK): Promise<HTMLElement> {
  signIn(user);
  api.getRequest.mockResolvedValue(request({ status: "printing", moves: DONE_OR_FAILED }));
  render(DetailPage);
  await userEvent.click(await screen.findByRole("button", { name: "Mark Done" }));
  return screen.getByRole("dialog");
}

describe("The Done dialog", () => {
  it.each([
    ["an Admin", FRANK],
    ["an Editor", DANA],
  ])("lets %s add photos, uploading them and saving them with the move", async (_who, user) => {
    const dialog = await openDone(user);
    api.uploadPhoto.mockImplementation((file: File) =>
      Promise.resolve({ id: `id-${file.name}`, name: file.name }),
    );
    api.moveRequest.mockResolvedValue(
      request({
        status: "done",
        photos: [photo("id-front.jpg", "front.jpg"), photo("id-side.png", "side.png")],
      }),
    );

    await userEvent.upload(within(dialog).getByLabelText("Add photos"), [
      image("front.jpg"),
      image("side.png", "image/png"),
    ]);
    expect(within(dialog).getByText("front.jpg")).toBeVisible();
    expect(within(dialog).getByText("side.png")).toBeVisible();
    await userEvent.click(within(dialog).getByRole("button", { name: "Mark Done" }));

    expect(api.uploadPhoto).toHaveBeenCalledTimes(2);
    expect(api.moveRequest).toHaveBeenCalledWith(41, "printing", "done", "", [
      "id-front.jpg",
      "id-side.png",
    ]);
    expect(screen.queryByRole("dialog")).toBeNull();
    const photos = screen.getByRole("region", { name: "Photos" });
    expect(
      within(photos)
        .getAllByRole("img")
        .map((i) => i.getAttribute("alt")),
    ).toEqual(["front.jpg", "side.png"]);
  });

  it("lets a chosen photo be taken off again", async () => {
    const dialog = await openDone();

    await userEvent.upload(within(dialog).getByLabelText("Add photos"), [image("blurry.jpg")]);
    await userEvent.click(within(dialog).getByRole("button", { name: "Remove blurry.jpg" }));

    expect(within(dialog).queryByText("blurry.jpg")).toBeNull();
  });

  it("takes up to 4 photos", async () => {
    const dialog = await openDone();
    const five = ["a", "b", "c", "d", "e"].map((n) => image(`${n}.jpg`));

    await userEvent.upload(within(dialog).getByLabelText("Add photos"), five);

    expect(within(dialog).getAllByRole("button", { name: /^Remove / })).toHaveLength(4);
    expect(within(dialog).getByText("A request can have up to 4 photos.")).toBeVisible();
    expect(within(dialog).getByLabelText("Add photos")).toBeDisabled();
  });

  it("refuses a file that isn't a JPEG or PNG, or is over 20 MB, before uploading", async () => {
    const dialog = await openDone();
    const input = within(dialog).getByLabelText("Add photos");

    await userEvent.upload(input, [image("print.gif", "image/gif")], { applyAccept: false });
    expect(within(dialog).getByText("print.gif isn't a JPEG or PNG photo.")).toBeVisible();
    await userEvent.upload(input, [image("huge.jpg", "image/jpeg", 21 * 1024 * 1024)]);
    expect(within(dialog).getByText("huge.jpg is over 20 MB.")).toBeVisible();

    expect(within(dialog).queryAllByRole("button", { name: /^Remove / })).toHaveLength(0);
  });

  it("shows why a photo was refused and keeps the request as it was", async () => {
    const dialog = await openDone();
    api.uploadPhoto.mockRejectedValue(
      new ApiError(422, "That isn't a JPEG or PNG photo.", {
        problems: { photo: "That isn't a JPEG or PNG photo." },
      }),
    );

    await userEvent.upload(within(dialog).getByLabelText("Add photos"), [image("fake.jpg")]);
    await userEvent.click(within(dialog).getByRole("button", { name: "Mark Done" }));

    expect(
      await within(dialog).findByText("fake.jpg: That isn't a JPEG or PNG photo."),
    ).toBeVisible();
    expect(api.moveRequest).not.toHaveBeenCalled();
  });

  it("has no Add photos on moves that take none", async () => {
    await openDone();
    await userEvent.keyboard("{Escape}");

    await userEvent.click(screen.getByRole("button", { name: "Mark Failed" }));

    expect(within(screen.getByRole("dialog")).queryByLabelText("Add photos")).toBeNull();
  });
});

describe("The photos section", () => {
  const TWO = [photo("p1", "front.jpg"), photo("p2", "side.png")];

  it.each([
    ["the requester", SAM],
    ["an Editor", DANA],
  ])(
    "shows %s thumbnails that open full size, and nothing to change where the server says so",
    async (_who, user) => {
      signIn(user);
      api.getRequest.mockResolvedValue(request({ status: "done", photos: TWO }));
      render(DetailPage);

      const photos = await screen.findByRole("region", { name: "Photos" });
      const links = within(photos).getAllByRole("link");
      expect(links.map((a) => a.getAttribute("href"))).toEqual([
        "/api/v1/requests/41/photos/p1",
        "/api/v1/requests/41/photos/p2",
      ]);
      expect(links[0]).toHaveAttribute("target", "_blank");
      expect(within(links[0]).getByRole("img")).toHaveAttribute(
        "src",
        "/api/v1/requests/41/photos/p1",
      );
      expect(within(photos).queryByRole("button")).toBeNull();
      expect(within(photos).queryByLabelText("Add photos")).toBeNull();
    },
  );

  it("is left out when there are no photos and the caller can't add any", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(request({ status: "done" }));
    render(DetailPage);

    await screen.findByRole("heading", { name: "Wingspan insert" });
    expect(screen.queryByRole("region", { name: "Photos" })).toBeNull();
  });

  it.each([
    ["an Admin", FRANK],
    ["an Editor", DANA],
  ])("lets %s add photos while the request is Done or Picked Up", async (_who, user) => {
    signIn(user);
    api.getRequest.mockResolvedValue(
      request({ status: "picked_up", photos: [], can_change_photos: true }),
    );
    api.uploadPhoto.mockResolvedValue({ id: "p3", name: "later.jpg" });
    api.addPhotos.mockResolvedValue(
      request({ status: "picked_up", photos: [photo("p3", "later.jpg")], can_change_photos: true }),
    );
    render(DetailPage);

    const photos = await screen.findByRole("region", { name: "Photos" });
    expect(within(photos).getByText("No photos yet.")).toBeVisible();
    await userEvent.upload(within(photos).getByLabelText("Add photos"), [image("later.jpg")]);

    expect(api.addPhotos).toHaveBeenCalledWith(41, ["p3"]);
    expect(await within(photos).findByRole("img", { name: "later.jpg" })).toBeVisible();
  });

  it.each([
    ["an Admin", FRANK],
    ["an Editor", DANA],
  ])("lets %s remove a photo", async (_who, user) => {
    signIn(user);
    api.getRequest.mockResolvedValue(
      request({ status: "done", photos: TWO, can_change_photos: true }),
    );
    api.removePhoto.mockResolvedValue(
      request({ status: "done", photos: [TWO[0]], can_change_photos: true }),
    );
    render(DetailPage);

    const photos = await screen.findByRole("region", { name: "Photos" });
    await userEvent.click(within(photos).getByRole("button", { name: "Remove side.png" }));

    expect(api.removePhoto).toHaveBeenCalledWith(41, "p2");
    expect(within(photos).queryByRole("img", { name: "side.png" })).toBeNull();
  });

  it("says why a photo wasn't removed", async () => {
    signIn(FRANK);
    api.getRequest.mockResolvedValue(
      request({ status: "done", photos: TWO, can_change_photos: true }),
    );
    api.removePhoto.mockRejectedValue(new ApiError(0, "The connection dropped"));
    render(DetailPage);

    const photos = await screen.findByRole("region", { name: "Photos" });
    await userEvent.click(within(photos).getByRole("button", { name: "Remove side.png" }));

    expect(await within(photos).findByRole("alert")).toBeVisible();
    expect(within(photos).getByRole("img", { name: "side.png" })).toBeVisible();
  });

  it("offers no Add photos once a request has 4", async () => {
    signIn(FRANK);
    const four = ["a", "b", "c", "d"].map((n) => photo(n, `${n}.jpg`));
    api.getRequest.mockResolvedValue(
      request({ status: "done", photos: four, can_change_photos: true }),
    );
    render(DetailPage);

    const photos = await screen.findByRole("region", { name: "Photos" });
    expect(within(photos).getAllByRole("button", { name: /^Remove / })).toHaveLength(4);
    expect(within(photos).queryByLabelText("Add photos")).toBeNull();
  });

  it("shows why an added photo was refused", async () => {
    signIn(FRANK);
    api.getRequest.mockResolvedValue(
      request({ status: "done", photos: [], can_change_photos: true }),
    );
    api.uploadPhoto.mockRejectedValue(
      new ApiError(422, "That photo is too large. Use one under 40 megapixels."),
    );
    render(DetailPage);

    const photos = await screen.findByRole("region", { name: "Photos" });
    await userEvent.upload(within(photos).getByLabelText("Add photos"), [image("pano.jpg")]);

    expect(
      await within(photos).findByText(
        "pano.jpg: That photo is too large. Use one under 40 megapixels.",
      ),
    ).toBeVisible();
    expect(api.addPhotos).not.toHaveBeenCalled();
  });
});

describe("The photos section in the phone app", () => {
  const TOKEN = { clientId: "client-id", clientSecret: "client-secret" };
  const PHOTO = "GET /api/v1/requests/41/photos/p1";
  const jpeg = () => ({ status: 200, text: "jpeg", headers: { "Content-Type": "image/jpeg" } });
  let phone: FakeBridge;
  /** The object URLs not freed yet, with what each shows. */
  let objectUrls: Map<string, Blob>;
  let made: number;

  beforeEach(() => {
    phone = fakeBridge();
    setBridge(phone);
    setApiBase(PAIRING.url);
    setAccessToken(TOKEN);
    objectUrls = new Map();
    made = 0;
    vi.spyOn(URL, "createObjectURL").mockImplementation((blob) => {
      const url = `blob:https://localhost/${++made}`;
      objectUrls.set(url, blob as Blob);
      return url;
    });
    vi.spyOn(URL, "revokeObjectURL").mockImplementation((url) => void objectUrls.delete(url));
  });
  afterEach(() => {
    setBridge(browserBridge);
    setApiBase("");
    setAccessToken(null);
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  function open(photos = [photo("p1", "front.jpg")]) {
    signIn(FRANK);
    api.getRequest.mockResolvedValue(request({ status: "done", photos, can_change_photos: true }));
    return render(DetailPage);
  }

  /** A fetch whose answers the test gives, one for each request, in order. */
  function heldFetch() {
    const asked: { init: RequestInit; answer: (response: Response) => void }[] = [];
    vi.stubGlobal(
      "fetch",
      (_url: string, init: RequestInit) =>
        new Promise<Response>((resolve) => asked.push({ init, answer: resolve })),
    );
    return asked;
  }
  const jpegResponse = () => new Response("jpeg", { headers: { "Content-Type": "image/jpeg" } });
  /** Long enough for an answer that is wrongly used to have been. */
  const settle = () => new Promise((resolve) => setTimeout(resolve, 20));

  it("shows a photo it downloaded with the session and the Access headers", async () => {
    const fetch = fakeFetch({ [PHOTO]: jpeg });
    vi.stubGlobal("fetch", fetch);
    open();

    const shown = await screen.findByRole("img", { name: "front.jpg" });
    const src = shown.getAttribute("src")!;
    expect(objectUrls.get(src)?.type).toBe("image/jpeg");
    expect(objectUrls.get(src)?.size).toBe(4);
    expect(fetch.calls).toHaveLength(1);
    expect(fetch.calls[0].url).toBe(`${PAIRING.url}/api/v1/requests/41/photos/p1`);
    expect(fetch.calls[0].init.credentials).toBe("include");
    expect(fetch.calls[0].init.headers).toEqual({
      Accept: "image/*",
      "X-Requested-With": "rollcall",
      "CF-Access-Client-Id": "client-id",
      "CF-Access-Client-Secret": "client-secret",
    });
    // Nothing opens the phone's own browser, which isn't signed in.
    const photos = screen.getByRole("region", { name: "Photos" });
    expect(within(photos).queryByRole("link")).toBeNull();
  });

  it("sends no Access headers over plain HTTP", async () => {
    setApiBase("http://192.168.1.20:8000");
    const fetch = fakeFetch({ [PHOTO]: jpeg });
    vi.stubGlobal("fetch", fetch);
    open();

    await screen.findByRole("img", { name: "front.jpg" });
    expect(fetch.calls[0].init.headers).toEqual({
      Accept: "image/*",
      "X-Requested-With": "rollcall",
    });
    expect(JSON.stringify(fetch.calls)).not.toContain("client-");
  });

  it.each([
    [
      "a sign-in page of Cloudflare Access",
      () => ({
        status: 200,
        text: "<html>Sign in</html>",
        headers: { "Content-Type": "text/html" },
        server: false,
      }),
    ],
    ["an ended session", () => ({ status: 401, body: { detail: "Not signed in" } })],
    ["a dropped connection", () => new TypeError("Failed to fetch")],
  ])("says a photo couldn't load after %s, and tries again", async (_what, answer) => {
    let next: () => ReturnType<typeof answer> | ReturnType<typeof jpeg> = answer;
    const fetch = fakeFetch({ [PHOTO]: () => next() });
    vi.stubGlobal("fetch", fetch);
    open();

    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't load front.jpg.");
    expect(screen.queryByRole("img", { name: "front.jpg" })).toBeNull();
    expect(objectUrls.size).toBe(0);

    next = jpeg;
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));

    expect(await screen.findByRole("img", { name: "front.jpg" })).toBeVisible();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(fetch.calls).toHaveLength(2);
  });

  it("says the session has ended when the photo is refused with a 401", async () => {
    const ended = vi.fn();
    const stop = onUnauthorized(ended);
    vi.stubGlobal("fetch", fakeFetch({ [PHOTO]: () => ({ status: 401 }) }));
    open();

    await screen.findByRole("alert");
    expect(ended).toHaveBeenCalledOnce();
    stop();
  });

  it("says it is loading until the photo is there", async () => {
    const asked = heldFetch();
    open();

    expect(await screen.findByRole("status")).toHaveTextContent("Loading front.jpg…");
    asked[0].answer(jpegResponse());

    expect(await screen.findByRole("img", { name: "front.jpg" })).toBeVisible();
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("says so when the phone can't draw the photo, and frees it on Try again", async () => {
    vi.stubGlobal("fetch", fakeFetch({ [PHOTO]: jpeg }));
    open();

    const shown = await screen.findByRole("img", { name: "front.jpg" });
    shown.dispatchEvent(new Event("error"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't load front.jpg.");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));

    await screen.findByRole("img", { name: "front.jpg" });
    expect([...objectUrls.keys()]).toEqual(["blob:https://localhost/2"]);
  });

  it("frees a photo that is removed, keeping the others without downloading them again", async () => {
    const fetch = fakeFetch({ "GET /api/v1/requests/41/photos/": jpeg });
    vi.stubGlobal("fetch", fetch);
    // The request comes back as new objects, as from the server.
    api.removePhoto.mockResolvedValue(
      request({ status: "done", photos: [photo("p1", "front.jpg")], can_change_photos: true }),
    );
    open([photo("p1", "front.jpg"), photo("p2", "side.png")]);

    const kept = (await screen.findByRole("img", { name: "front.jpg" })).getAttribute("src");
    await screen.findByRole("img", { name: "side.png" });
    expect(objectUrls.size).toBe(2);
    await userEvent.click(screen.getByRole("button", { name: "Remove side.png" }));

    await waitFor(() => expect(screen.queryByRole("img", { name: "side.png" })).toBeNull());
    expect([...objectUrls.keys()]).toEqual([kept]);
    expect(screen.getByRole("img", { name: "front.jpg" })).toHaveAttribute("src", kept);
    expect(fetch.calls).toHaveLength(2);
  });

  it("frees the photo when the page is left", async () => {
    vi.stubGlobal("fetch", fakeFetch({ [PHOTO]: jpeg }));
    const { unmount } = open();

    await screen.findByRole("img", { name: "front.jpg" });
    expect(objectUrls.size).toBe(1);
    unmount();

    expect(objectUrls.size).toBe(0);
  });

  it("stops the download when the page is left, and ignores a late answer", async () => {
    const asked = heldFetch();
    const { unmount } = open();
    await screen.findByRole("status");
    expect(asked[0].init.signal!.aborted).toBe(false);

    unmount();
    expect(asked[0].init.signal!.aborted).toBe(true);
    asked[0].answer(jpegResponse());
    await settle();

    expect(made).toBe(0);
  });

  describe("enlarged", () => {
    async function enlarge(): Promise<HTMLElement> {
      vi.stubGlobal("fetch", fakeFetch({ [PHOTO]: jpeg }));
      open();
      await userEvent.click(await screen.findByRole("button", { name: "Enlarge front.jpg" }));
      return screen.getByRole("dialog", { name: "front.jpg" });
    }

    it("shows the same photo over the page, with Close focused", async () => {
      const viewer = await enlarge();

      expect(within(viewer).getByRole("img", { name: "front.jpg" })).toHaveAttribute(
        "src",
        "blob:https://localhost/1",
      );
      const close = within(viewer).getByRole("button", { name: "Close" });
      expect(close).toHaveFocus();
      await userEvent.tab();
      expect(viewer).toContainElement(document.activeElement as HTMLElement);
    });

    it.each([
      ["Close", () => userEvent.click(screen.getByRole("button", { name: "Close" }))],
      [
        "a tap on the photo",
        () => userEvent.click(screen.getByRole("button", { name: "Close front.jpg" })),
      ],
      ["Escape", () => userEvent.keyboard("{Escape}")],
    ])("closes with %s, leaving the photo on the page", async (_how, close) => {
      await enlarge();

      await close();

      expect(screen.queryByRole("dialog")).toBeNull();
      expect(screen.getByRole("img", { name: "front.jpg" })).toBeVisible();
      expect(objectUrls.size).toBe(1);
    });

    it("closes with the phone's Back, which then goes on as usual", async () => {
      const back = vi.spyOn(history, "back").mockImplementation(() => {});
      const stop = listenForBack(() => false);
      await enlarge();

      phone.pressBack(true);
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      expect(back).not.toHaveBeenCalled();

      phone.pressBack(true);
      expect(back).toHaveBeenCalledOnce();
      stop();
    });
  });
});

describe("Photo history", () => {
  it("says who added and removed a photo, and which", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(
      request({
        status: "done",
        history: [
          {
            kind: "photo_removed",
            username: "frank",
            token_name: null,
            at: "2026-11-18T14:30:00Z",
            fields: null,
            from_value: null,
            to_value: null,
            note: "blurry.jpg",
            automatic: false,
            printer_name: null,
          },
          {
            kind: "photo_added",
            username: "frank",
            token_name: null,
            at: "2026-11-18T14:00:00Z",
            fields: null,
            from_value: null,
            to_value: null,
            note: "blurry.jpg",
            automatic: false,
            printer_name: null,
          },
        ],
      }),
    );
    render(DetailPage);

    expect(await screen.findByText("Photo removed by frank")).toBeVisible();
    expect(screen.getByText("Photo added by frank")).toBeVisible();
    expect(screen.getAllByText("blurry.jpg")).toHaveLength(2);
  });
});
