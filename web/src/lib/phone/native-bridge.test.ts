import { registerPlugin } from "@capacitor/core";
import { afterEach, describe, expect, it, vi } from "vitest";
import { bridge, browserBridge, isPhoneFile, setBridge, type Share } from "#lib/phone/bridge.ts";
import {
  installNativeBridge,
  nativeBridge,
  type AppPlugin,
  type RollCallPlugin,
} from "#lib/phone/native-bridge.ts";

// Capacitor's registerPlugin only reaches a plugin inside the Android app, so the tests watch
// which name it is asked for.
vi.mock("@capacitor/core", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@capacitor/core")>()),
  registerPlugin: vi.fn(),
}));

const READ = { tagUid: "01020304", blocks: ["00".repeat(16)], readOk: true };
const ENDPOINT = { url: "https://ntfy.example.com/upAbc", p256dh: "BKey", auth: "secret" };

function fakePlugin() {
  let finishRead: { resolve: (r: typeof READ) => void; reject: (e: unknown) => void } | null = null;
  let finishUpload: {
    resolve: (answer: { status: number; body: string }) => void;
    reject: (e: unknown) => void;
  } | null = null;
  const storage = new Map<string, string>();
  const listeners = new Map<string, Set<(event: never) => void>>();
  const plugin = {
    appInfo: vi.fn(async () => ({ version: "1.0" })),
    nfcStatus: vi.fn(async () => ({ status: "no_mifare" as const })),
    readTag: vi.fn(
      () =>
        new Promise<typeof READ>((resolve, reject) => {
          finishRead = { resolve, reject };
        }),
    ),
    cancelRead: vi.fn(async () => {}),
    scanQr: vi.fn(async () => ({ value: "code" as string | null })),
    secureGet: vi.fn(async ({ key }: { key: string }) => ({ value: storage.get(key) ?? null })),
    secureSet: vi.fn(async ({ key, value }: { key: string; value: string }) => {
      storage.set(key, value);
    }),
    secureRemove: vi.fn(async ({ key }: { key: string }) => {
      storage.delete(key);
    }),
    pushConfigure: vi.fn(
      async (_options: {
        firebase: unknown;
      }): Promise<{ restarting?: boolean } | undefined> => ({}),
    ),
    pushRoute: vi.fn(async () => ({ route: "unifiedpush" as const })),
    pushRegister: vi.fn(async (_options: { vapidKey: string }) => {}),
    pushUnregister: vi.fn(async () => {}),
    pushEndpoint: vi.fn(async () => ({ endpoint: ENDPOINT as typeof ENDPOINT | null })),
    notificationPermission: vi.fn(async () => ({ permission: "denied" as "granted" | "denied" })),
    requestNotificationPermission: vi.fn(async () => ({
      permission: "granted" as "granted" | "denied",
    })),
    pushRouteName: vi.fn(async () => ({ name: "ntfy" as string | null })),
    clearShared: vi.fn(async (_options: { path: string }) => {}),
    pickModel: vi.fn(async (): Promise<{ source?: string; name?: string; size?: number }> => ({
      source: "content://docs/1",
      name: "dragon.3mf",
      size: 95,
    })),
    uploadModel: vi.fn(
      (_options: { id: string; source: string; url: string; headers: Record<string, string> }) =>
        new Promise<{ status: number; body: string }>((resolve, reject) => {
          finishUpload = { resolve, reject };
        }),
    ),
    cancelUpload: vi.fn(async (_options: { id: string }) => {}),
    addListener: vi.fn(async (event: string, listener: (event: never) => void) => {
      const set = listeners.get(event) ?? new Set();
      set.add(listener);
      listeners.set(event, set);
      return { remove: async () => void set.delete(listener) };
    }),
  } satisfies RollCallPlugin;
  return {
    plugin,
    storage,
    listeners,
    /** Send an event from the plugin to whatever listens for it. */
    emit: (event: string, data: unknown) =>
      listeners.get(event)?.forEach((listener) => listener(data as never)),
    finish: (read: typeof READ) => finishRead?.resolve(read),
    fail: (error: unknown) => finishRead?.reject(error),
    endUpload: (answer: { status: number; body: string }) => finishUpload?.resolve(answer),
    failUpload: (error: unknown) => finishUpload?.reject(error),
  };
}

/** Capacitor's App plugin: Back presses delivered by `press`, and listeners counted. */
function fakeApp() {
  const listeners = new Set<(event: { canGoBack: boolean }) => void>();
  const app = {
    addListener: vi.fn(
      async (_event: "backButton", listener: (e: { canGoBack: boolean }) => void) => {
        listeners.add(listener);
        return { remove: async () => void listeners.delete(listener) };
      },
    ),
    minimizeApp: vi.fn(async () => {}),
  } satisfies AppPlugin;
  return {
    app,
    listeners,
    press: (canGoBack: boolean) => listeners.forEach((listener) => listener({ canGoBack })),
  };
}

afterEach(() => {
  setBridge(browserBridge);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("native bridge", () => {
  it("passes the salt in and returns only the read", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

    const read = native.readTag("AABB", new AbortController().signal);
    fake.finish({ ...READ, extra: "ignored" } as typeof READ);

    expect(await read).toEqual(READ);
    expect(fake.plugin.readTag).toHaveBeenCalledWith({ salt: "AABB" });
  });

  it("cancels the native read when the page stops listening", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
    const stop = new AbortController();

    const read = native.readTag("AABB", stop.signal);
    stop.abort();

    await expect(read).rejects.toMatchObject({ name: "AbortError" });
    expect(fake.plugin.cancelRead).toHaveBeenCalledOnce();
    fake.finish(READ); // too late: ignored
  });

  it("does not start a read that was already cancelled", async () => {
    const fake = fakePlugin();
    const stop = new AbortController();
    stop.abort();

    await expect(
      nativeBridge(fake.plugin, "1.0", fakeApp().app).readTag("AA", stop.signal),
    ).rejects.toThrow(/cancelled/);
    expect(fake.plugin.readTag).not.toHaveBeenCalled();
  });

  it("passes a failed read on as an error", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

    const lost = native.readTag("AA", new AbortController().signal);
    fake.fail(new Error("tag read failed"));
    await expect(lost).rejects.toThrow("tag read failed");

    const odd = native.readTag("AA", new AbortController().signal);
    fake.fail("not an error");
    await expect(odd).rejects.toThrow("tag read failed");
  });

  it("ignores a failed cancel", async () => {
    const fake = fakePlugin();
    fake.plugin.cancelRead.mockRejectedValue(new Error("gone"));
    const stop = new AbortController();
    const read = nativeBridge(fake.plugin, "1.0", fakeApp().app).readTag("AA", stop.signal);
    stop.abort();
    await expect(read).rejects.toMatchObject({ name: "AbortError" });
  });

  it("reports NFC status, QR codes and storage from the plugin", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

    expect(native.app).toBe(true);
    expect(native.appVersion).toBe("app-1.0");
    expect(await native.nfcStatus()).toBe("no_mifare");
    expect(await native.scanQr()).toBe("code");
    fake.plugin.scanQr.mockResolvedValue({ value: null });
    expect(await native.scanQr()).toBeNull();
    fake.plugin.scanQr.mockResolvedValue({} as { value: null });
    expect(await native.scanQr()).toBeNull();

    expect(await native.secureGet("pairing")).toBeNull();
    await native.secureSet("pairing", "x");
    expect(await native.secureGet("pairing")).toBe("x");
    await native.secureRemove("pairing");
    expect(fake.storage.size).toBe(0);
    fake.plugin.secureGet.mockResolvedValue({} as { value: null });
    expect(await native.secureGet("pairing")).toBeNull();
  });
});

describe("phone notifications, through the plugin", () => {
  it("reports the route and the current endpoint", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

    expect(await native.pushRoute()).toBe("unifiedpush");
    expect(await native.pushEndpoint()).toEqual(ENDPOINT);
    fake.plugin.pushEndpoint.mockResolvedValue({ endpoint: null });
    expect(await native.pushEndpoint()).toBeNull();
    fake.plugin.pushEndpoint.mockResolvedValue({} as { endpoint: null });
    expect(await native.pushEndpoint()).toBeNull();
    fake.plugin.pushRoute.mockResolvedValue({ route: "none" } as never);
    expect(await native.pushRoute()).toBe("none");
  });

  it("gives the plugin the server's Firebase settings and says when the app restarts", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
    const firebase = { project_id: "p", app_id: "a", api_key: "k", sender_id: "1" };

    expect(await native.pushConfigure(null)).toEqual({ restarting: false });
    fake.plugin.pushConfigure.mockResolvedValue({ restarting: true });
    expect(await native.pushConfigure(firebase)).toEqual({ restarting: true });

    expect(fake.plugin.pushConfigure).toHaveBeenCalledWith({ firebase: null });
    expect(fake.plugin.pushConfigure).toHaveBeenCalledWith({ firebase });
  });

  it("reads no restart when the plugin resolves with nothing, as Android does when none is needed", async () => {
    const fake = fakePlugin();
    fake.plugin.pushConfigure.mockResolvedValue(undefined);
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

    expect(await native.pushConfigure(null)).toEqual({ restarting: false });
  });

  it("registers with the server's VAPID key, and unregisters", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

    await native.pushRegister("BVapidKey");
    await native.pushUnregister();

    expect(fake.plugin.pushRegister).toHaveBeenCalledWith({ vapidKey: "BVapidKey" });
    expect(fake.plugin.pushUnregister).toHaveBeenCalledOnce();
  });

  it("passes each changed endpoint on, until unsubscribed", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
    const seen: unknown[] = [];

    const stop = native.onPushEndpoint((endpoint) => seen.push(endpoint));
    await vi.waitFor(() => expect(fake.listeners.get("pushEndpoint")?.size).toBe(1));
    fake.emit("pushEndpoint", { endpoint: ENDPOINT });
    fake.emit("pushEndpoint", { endpoint: null });
    fake.emit("pushEndpoint", {});
    stop();
    await vi.waitFor(() => expect(fake.listeners.get("pushEndpoint")?.size).toBe(0));

    expect(seen).toEqual([ENDPOINT, null, null]);
  });

  it("reports and asks for Android's notification permission", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

    expect(await native.notificationPermission()).toBe("denied");
    expect(await native.requestNotificationPermission()).toBe("granted");
    expect(fake.plugin.requestNotificationPermission).toHaveBeenCalledOnce();
  });

  it("reports the name the route is known by", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

    expect(await native.pushRouteName()).toBe("ntfy");
    fake.plugin.pushRouteName.mockResolvedValue({} as { name: null });
    expect(await native.pushRouteName()).toBeNull();
  });

  it("passes on the page of each tapped notification", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
    const paths: string[] = [];

    const stop = native.onNotificationOpen((path) => paths.push(path));
    await vi.waitFor(() => expect(fake.listeners.get("notificationOpened")?.size).toBe(1));
    fake.emit("notificationOpened", { path: "/requests/7" });
    stop();
    await vi.waitFor(() => expect(fake.listeners.get("notificationOpened")?.size).toBe(0));

    expect(paths).toEqual(["/requests/7"]);
  });

  it("passes on each shared text, as shared", async () => {
    const fake = fakePlugin();
    const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
    const shares: Share[] = [];

    const stop = native.onShare((share) => shares.push(share));
    await vi.waitFor(() => expect(fake.listeners.get("shared")?.size).toBe(1));
    fake.emit("shared", { text: "Look at this https://makerworld.com/en/models/1" });
    stop();
    await vi.waitFor(() => expect(fake.listeners.get("shared")?.size).toBe(0));

    expect(shares).toEqual([
      { kind: "text", text: "Look at this https://makerworld.com/en/models/1" },
    ]);
  });

  describe("a shared file", () => {
    const PATH = "/data/user/0/app.example/cache/shared/1";

    /** Emit `event` from the plugin and wait for the share it brings. */
    async function shareFrom(event: object) {
      const fake = fakePlugin();
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
      const shares: Share[] = [];
      native.onShare((share) => shares.push(share));
      await vi.waitFor(() => expect(fake.listeners.get("shared")?.size).toBe(1));
      fake.emit("shared", event);
      await vi.waitFor(() => expect(shares).toHaveLength(1));
      return { share: shares[0], fake, native };
    }

    const LINK = "Look at this https://makerworld.com/en/models/1";

    it("is passed on as the phone's copy, with its name and size, never read into memory", async () => {
      const fetch = vi.fn();
      vi.stubGlobal("fetch", fetch);

      const { share, fake } = await shareFrom({ path: PATH, name: "dragon.3mf", size: 84_397_671 });

      expect(share).toEqual({
        kind: "file",
        file: { source: PATH, name: "dragon.3mf", size: 84_397_671, shared: true },
      });
      expect(fetch).not.toHaveBeenCalled();
      expect(fake.plugin.clearShared).not.toHaveBeenCalled();
    });

    it("has its copy deleted once let go of, even when that fails", async () => {
      const { share, fake, native } = await shareFrom({ path: PATH, name: "dragon.3mf", size: 3 });
      fake.plugin.clearShared.mockRejectedValue(new Error("busy"));
      expect(fake.plugin.clearShared).not.toHaveBeenCalled();
      const file = share?.kind === "file" ? share.file : null;
      if (!file || !isPhoneFile(file)) throw new Error("not the phone's copy");

      native.letGo(file);

      expect(fake.plugin.clearShared).toHaveBeenCalledWith({ path: PATH });
    });

    it.each(["dragon.3mf", "Dragon.STL"])(
      "is taken over the text when it's a model file (%s), even with a link",
      async (name) => {
        const { share, fake } = await shareFrom({ path: PATH, name, size: 3, text: LINK });

        expect(share?.kind === "file" && share.file.name).toBe(name);
        expect(fake.plugin.clearShared).not.toHaveBeenCalled();
      },
    );

    it("gives way to a link in the text when it isn't a model file, its copy deleted", async () => {
      const { share, fake } = await shareFrom({
        path: PATH,
        name: "preview.jpg",
        size: 3,
        text: LINK,
      });

      expect(share).toEqual({ kind: "text", text: LINK });
      expect(fake.plugin.clearShared).toHaveBeenCalledWith({ path: PATH });
    });

    it("is taken when it isn't a model file and the text has no web address", async () => {
      const { share } = await shareFrom({
        path: PATH,
        name: "preview.jpg",
        size: 3,
        text: "A dragon",
      });

      expect(share?.kind === "file" && share.file.name).toBe("preview.jpg");
    });

    it.each([
      ["no text", {}, { kind: "unreadable" }],
      ["a link in the text", { text: LINK }, { kind: "text", text: LINK }],
      ["no web address in the text", { text: "A dragon" }, { kind: "unreadable" }],
    ])("is unreadable when the plugin couldn't copy it, with %s", async (_with, more, expected) => {
      const { share } = await shareFrom({ unreadable: true, ...more });

      expect(share).toEqual(expected);
    });
  });

  describe("a picked file", () => {
    it("is the document Android's picker gave, or null when none was picked", async () => {
      const fake = fakePlugin();
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

      expect(await native.pickFile()).toEqual({
        source: "content://docs/1",
        name: "dragon.3mf",
        size: 95,
        shared: false,
      });
      fake.plugin.pickModel.mockResolvedValue({});
      expect(await native.pickFile()).toBeNull();
    });

    it("is never deleted when let go of", () => {
      const fake = fakePlugin();
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

      native.letGo({ source: "content://docs/1", name: "dragon.3mf", size: 95, shared: false });

      expect(fake.plugin.clearShared).not.toHaveBeenCalled();
    });
  });

  describe("an upload", () => {
    const FILE = { source: "/cache/shared/1", name: "dragon.3mf", size: 95, shared: true };
    const URL = "https://rollcall.example.com/api/v1/requests/uploads?name=dragon.3mf";
    const HEADERS = { Accept: "application/json" };

    function uploading() {
      const fake = fakePlugin();
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
      const onprogress = vi.fn();
      const upload = native.upload(FILE, URL, HEADERS, onprogress);
      return { fake, upload, onprogress };
    }

    it("streams the file from where the phone holds it, and gives the server's answer", async () => {
      const { fake, upload } = uploading();

      await vi.waitFor(() => expect(fake.plugin.uploadModel).toHaveBeenCalled());
      expect(fake.plugin.uploadModel).toHaveBeenCalledWith({
        id: expect.any(String),
        source: FILE.source,
        url: URL,
        headers: HEADERS,
      });
      fake.endUpload({ status: 201, body: "{}" });

      await expect(upload.done).resolves.toEqual({ status: 201, body: "{}" });
    });

    it("passes on only its own progress, and stops listening once it ends", async () => {
      const { fake, onprogress } = uploading();
      await vi.waitFor(() => expect(fake.plugin.uploadModel).toHaveBeenCalled());
      const id = fake.plugin.uploadModel.mock.calls[0]?.[0].id;

      fake.emit("uploadProgress", { id, percent: 40 });
      fake.emit("uploadProgress", { id: `${id}-other`, percent: 90 });
      fake.endUpload({ status: 201, body: "{}" });

      expect(onprogress.mock.calls).toEqual([[40]]);
      await vi.waitFor(() => expect(fake.listeners.get("uploadProgress")?.size).toBe(0));
    });

    it("has dropped when the plugin fails it", async () => {
      const { fake, upload } = uploading();
      await vi.waitFor(() => expect(fake.plugin.uploadModel).toHaveBeenCalled());

      fake.failUpload(new Error("dropped"));

      await expect(upload.done).resolves.toEqual({ failed: "dropped" });
    });

    it("is cancelled in the plugin, and ends as cancelled", async () => {
      const { fake, upload } = uploading();
      await vi.waitFor(() => expect(fake.plugin.uploadModel).toHaveBeenCalled());
      const id = fake.plugin.uploadModel.mock.calls[0]?.[0].id;

      upload.cancel();
      fake.failUpload(new Error("cancelled"));

      expect(fake.plugin.cancelUpload).toHaveBeenCalledWith({ id });
      await expect(upload.done).resolves.toEqual({ failed: "cancelled" });
    });

    it("never starts when cancelled before the plugin is asked", async () => {
      const fake = fakePlugin();
      fake.plugin.cancelUpload.mockRejectedValue(new Error("unknown upload"));
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

      const upload = native.upload(FILE, URL, HEADERS, vi.fn());
      upload.cancel();

      await expect(upload.done).resolves.toEqual({ failed: "cancelled" });
      expect(fake.plugin.uploadModel).not.toHaveBeenCalled();
      await vi.waitFor(() => expect(fake.listeners.get("uploadProgress")?.size).toBe(0));
    });

    it("gives each upload its own id", async () => {
      const fake = fakePlugin();
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);

      native.upload(FILE, URL, HEADERS, vi.fn());
      native.upload(FILE, URL, HEADERS, vi.fn());

      await vi.waitFor(() => expect(fake.plugin.uploadModel).toHaveBeenCalledTimes(2));
      const [first, second] = fake.plugin.uploadModel.mock.calls.map(([options]) => options.id);
      expect(first).not.toBe(second);
    });
  });
});

describe("Back and the background, through the App plugin", () => {
  it("passes each Back press on, with whether there is history before the page", async () => {
    const app = fakeApp();
    const native = nativeBridge(fakePlugin().plugin, "1.0", app.app);
    const presses: boolean[] = [];

    native.onBack((press) => presses.push(press.canGoBack));
    await vi.waitFor(() => expect(app.listeners.size).toBe(1));
    app.press(true);
    app.press(false);

    expect(app.app.addListener).toHaveBeenCalledWith("backButton", expect.any(Function));
    expect(presses).toEqual([true, false]);
  });

  it("stops listening when unsubscribed", async () => {
    const app = fakeApp();
    const native = nativeBridge(fakePlugin().plugin, "1.0", app.app);
    const presses: boolean[] = [];

    const stop = native.onBack((press) => presses.push(press.canGoBack));
    stop();
    await vi.waitFor(() => expect(app.listeners.size).toBe(0));
    app.press(true);

    expect(presses).toEqual([]);
  });

  it("minimizes the app to send it to the background", async () => {
    const app = fakeApp();
    await nativeBridge(fakePlugin().plugin, "1.0", app.app).background();
    expect(app.app.minimizeApp).toHaveBeenCalledOnce();
  });
});

describe("the browser bridge", () => {
  it("has no route for phone notifications", async () => {
    expect(await browserBridge.pushRoute()).toBe("none");
    expect(await browserBridge.pushEndpoint()).toBeNull();
    await expect(browserBridge.pushRegister("key")).rejects.toThrow(/Android app/);
    await expect(browserBridge.pushUnregister()).rejects.toThrow(/Android app/);
    browserBridge.onPushEndpoint(() => {})();
    browserBridge.onNotificationOpen(() => {})();
    browserBridge.onShare(() => {})();
    expect(await browserBridge.notificationPermission()).toBe("denied");
    expect(await browserBridge.requestNotificationPermission()).toBe("denied");
    expect(await browserBridge.pushRouteName()).toBeNull();
  });

  it("never reports Back, and does nothing when asked to background", async () => {
    const listener = vi.fn();
    const stop = browserBridge.onBack(listener);
    stop();
    await expect(browserBridge.background()).resolves.toBeUndefined();
    expect(listener).not.toHaveBeenCalled();
  });
});

describe("installing the bridge", () => {
  it("does nothing in a browser", async () => {
    const plugin = vi.fn();
    expect(await installNativeBridge({ isNativePlatform: () => false }, plugin)).toBe(false);
    expect(plugin).not.toHaveBeenCalled();
    expect(bridge()).toBe(browserBridge);
  });

  it("connects to the plugin in the app, with the app's version", async () => {
    const fake = fakePlugin();
    expect(
      await installNativeBridge(
        { isNativePlatform: () => true },
        () => fake.plugin,
        () => fakeApp().app,
      ),
    ).toBe(true);
    expect(bridge().app).toBe(true);
    expect(bridge().appVersion).toBe("app-1.0");
  });

  it("uses Capacitor's App plugin for Back by default", async () => {
    const fake = fakePlugin();
    expect(await installNativeBridge({ isNativePlatform: () => true }, () => fake.plugin)).toBe(
      true,
    );
    expect(bridge().app).toBe(true);
  });

  it("registers the Kotlin plugin by its name, RollCall", async () => {
    const fake = fakePlugin();
    vi.mocked(registerPlugin).mockReturnValue(fake.plugin as never);
    await installNativeBridge({ isNativePlatform: () => true }, undefined, () => fakeApp().app);
    expect(registerPlugin).toHaveBeenCalledWith("RollCall");
  });

  it("uses Capacitor by default, which is not native under test", async () => {
    expect(await installNativeBridge()).toBe(false);
  });
});
