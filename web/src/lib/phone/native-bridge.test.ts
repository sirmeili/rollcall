import { Capacitor, registerPlugin } from "@capacitor/core";
import { afterEach, describe, expect, it, vi } from "vitest";
import { bridge, browserBridge, setBridge, type Share } from "#lib/phone/bridge.ts";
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
    const PATH = "/data/user/0/app.example/cache/shared/1/dragon.3mf";
    const URL_OF_PATH = `https://localhost/_capacitor_file_${PATH}`;

    function serving(answer: () => Promise<Response>) {
      vi.spyOn(Capacitor, "convertFileSrc").mockImplementation(
        (path) => `https://localhost/_capacitor_file_${path}`,
      );
      const fetch = vi.fn(answer);
      vi.stubGlobal("fetch", fetch);
      return fetch;
    }

    it("is fetched from the app's cache into a file with its name, then cleared", async () => {
      const fetch = serving(async () => new Response("solid dragon"));
      const fake = fakePlugin();
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
      const shares: Share[] = [];

      native.onShare((share) => shares.push(share));
      await vi.waitFor(() => expect(fake.listeners.get("shared")?.size).toBe(1));
      fake.emit("shared", { path: PATH, name: "dragon.3mf" });

      await vi.waitFor(() => expect(shares).toHaveLength(1));
      expect(fetch).toHaveBeenCalledWith(URL_OF_PATH);
      const [share] = shares;
      expect(share?.kind).toBe("file");
      const file = share?.kind === "file" ? share.file : null;
      expect(file?.name).toBe("dragon.3mf");
      expect(await file?.text()).toBe("solid dragon");
      expect(fake.plugin.clearShared).toHaveBeenCalledWith({ path: PATH });
    });

    it("still passes the file on when its copy can't be cleared", async () => {
      serving(async () => new Response("solid dragon"));
      const fake = fakePlugin();
      fake.plugin.clearShared.mockRejectedValue(new Error("busy"));
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
      const shares: Share[] = [];

      native.onShare((share) => shares.push(share));
      await vi.waitFor(() => expect(fake.listeners.get("shared")?.size).toBe(1));
      fake.emit("shared", { path: PATH, name: "dragon.3mf" });

      await vi.waitFor(() => expect(shares).toHaveLength(1));
    });

    /** Emit `event` from the plugin and wait for the share it brings. */
    async function shareFrom(event: object) {
      const fake = fakePlugin();
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
      const shares: Share[] = [];
      native.onShare((share) => shares.push(share));
      await vi.waitFor(() => expect(fake.listeners.get("shared")?.size).toBe(1));
      fake.emit("shared", event);
      await vi.waitFor(() => expect(shares).toHaveLength(1));
      return { share: shares[0], fake };
    }

    const LINK = "Look at this https://makerworld.com/en/models/1";

    it.each(["dragon.3mf", "Dragon.STL"])(
      "is taken over the text when it's a model file (%s), even with a link",
      async (name) => {
        const fetch = serving(async () => new Response("solid dragon"));

        const { share, fake } = await shareFrom({ path: PATH, name, text: LINK });

        expect(share?.kind === "file" && share.file.name).toBe(name);
        expect(fetch).toHaveBeenCalledWith(URL_OF_PATH);
        expect(fake.plugin.clearShared).toHaveBeenCalledWith({ path: PATH });
      },
    );

    it("gives way to a link in the text when it isn't a model file, cleared unread", async () => {
      const fetch = serving(async () => new Response("jpeg"));

      const { share, fake } = await shareFrom({ path: PATH, name: "preview.jpg", text: LINK });

      expect(share).toEqual({ kind: "text", text: LINK });
      expect(fetch).not.toHaveBeenCalled();
      expect(fake.plugin.clearShared).toHaveBeenCalledWith({ path: PATH });
    });

    it("is taken when it isn't a model file and the text has no web address", async () => {
      serving(async () => new Response("jpeg"));

      const { share } = await shareFrom({ path: PATH, name: "preview.jpg", text: "A dragon" });

      expect(share?.kind === "file" && share.file.name).toBe("preview.jpg");
    });

    it.each([
      ["can't be read", () => Promise.resolve(new Response(null, { status: 404 }))],
      ["fails to fetch", () => Promise.reject(new TypeError("Failed to fetch"))],
    ])("is unreadable, and cleared, when the copy %s", async (_why, answer) => {
      serving(answer);

      const { share, fake } = await shareFrom({ path: PATH, name: "dragon.3mf" });

      expect(share).toEqual({ kind: "unreadable" });
      expect(fake.plugin.clearShared).toHaveBeenCalledWith({ path: PATH });
    });

    it("gives way to a link in the text when the copy can't be read", async () => {
      serving(async () => new Response(null, { status: 404 }));

      const { share } = await shareFrom({ path: PATH, name: "dragon.3mf", text: LINK });

      expect(share).toEqual({ kind: "text", text: LINK });
    });

    it("is dropped, and cleared, when a later share arrives before its copy is fetched", async () => {
      let answer: (response: Response) => void = () => {};
      serving(() => new Promise((resolve) => (answer = resolve)));
      const fake = fakePlugin();
      const native = nativeBridge(fake.plugin, "1.0", fakeApp().app);
      const shares: Share[] = [];
      native.onShare((share) => shares.push(share));
      await vi.waitFor(() => expect(fake.listeners.get("shared")?.size).toBe(1));

      fake.emit("shared", { path: PATH, name: "dragon.3mf" });
      fake.emit("shared", { text: LINK });
      await vi.waitFor(() => expect(shares).toHaveLength(1));
      answer(new Response("solid dragon"));

      await vi.waitFor(() => expect(fake.plugin.clearShared).toHaveBeenCalledWith({ path: PATH }));
      expect(shares).toEqual([{ kind: "text", text: LINK }]);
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
