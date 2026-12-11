/** The real phone bridge: the Android app's Kotlin plugin, reached through Capacitor.
 *
 * The plugin (android/app/src/main/java/.../RollCallPlugin.kt) reads tags, scans QR
 * codes and keeps values encrypted with the Android Keystore. The salt goes in; derived keys
 * never come back out. It also registers for phone notifications through the phone's route
 * and reports tapped ones, and passes on shares from other apps. Capacitor's official App
 * plugin reports Back presses and sends the app to the background.
 */

import { App } from "@capacitor/app";
import { Capacitor, registerPlugin, type PluginListenerHandle } from "@capacitor/core";
import {
  setBridge,
  type NfcStatus,
  type FirebaseClient,
  type PhoneBridge,
  type PushEndpoint,
  type PhoneNotificationPermission,
  type PushRoute,
  type Share,
  type TagRead,
} from "#lib/phone/bridge.ts";
import { isModelFileName } from "#lib/requests/form.ts";
import { firstWebAddress } from "#lib/share/share.ts";

/** What the plugin sends for a share: the text, a file it copied into the app's cache, with
 * the path to fetch it from and its display name, or that it couldn't copy the file. A model
 * can be up to 95 MB, so the bytes never cross the bridge. A file comes with any text shared
 * alongside it; the web app chooses between them (`shareOf`). */
export type SharedEvent =
  | { text: string }
  | { path: string; name: string; text?: string }
  | { unreadable: true; text?: string };

export interface RollCallPlugin {
  appInfo(): Promise<{ version: string }>;
  nfcStatus(): Promise<{ status: NfcStatus }>;
  readTag(options: { salt: string }): Promise<TagRead>;
  cancelRead(): Promise<void>;
  scanQr(): Promise<{ value: string | null }>;
  secureGet(options: { key: string }): Promise<{ value: string | null }>;
  secureSet(options: { key: string; value: string }): Promise<void>;
  secureRemove(options: { key: string }): Promise<void>;
  // Android resolves with nothing when no restart is needed.
  pushConfigure(options: {
    firebase: FirebaseClient | null;
  }): Promise<{ restarting?: boolean } | undefined>;
  pushRoute(): Promise<{ route: PushRoute }>;
  pushRegister(options: { vapidKey: string }): Promise<void>;
  pushUnregister(): Promise<void>;
  pushEndpoint(): Promise<{ endpoint: PushEndpoint | null }>;
  notificationPermission(): Promise<{ permission: PhoneNotificationPermission }>;
  requestNotificationPermission(): Promise<{ permission: PhoneNotificationPermission }>;
  pushRouteName(): Promise<{ name?: string | null }>;
  /** Delete a shared file's copy from the app's cache. */
  clearShared(options: { path: string }): Promise<void>;
  addListener(
    eventName: "pushEndpoint",
    listener: (event: { endpoint?: PushEndpoint | null }) => void,
  ): Promise<PluginListenerHandle>;
  addListener(
    eventName: "notificationOpened",
    listener: (event: { path: string }) => void,
  ): Promise<PluginListenerHandle>;
  addListener(
    eventName: "shared",
    listener: (event: SharedEvent) => void,
  ): Promise<PluginListenerHandle>;
}

/** Stop a plugin listener once it has been added. */
function stopping(handle: Promise<PluginListenerHandle>): () => void {
  return () => void handle.then((listening) => listening.remove());
}

/** The part of Capacitor's App plugin the bridge uses. */
export interface AppPlugin {
  addListener(
    eventName: "backButton",
    listener: (event: { canGoBack: boolean }) => void,
  ): Promise<PluginListenerHandle>;
  minimizeApp(): Promise<void>;
}

const UNREADABLE: Share = { kind: "unreadable" };

/**
 * The share a `shared` event brings. When a file comes with text, a 3MF or STL is taken;
 * any other file gives way to a link in the text, and is taken only when the text has no web
 * address. A file that can't be read gives way to a link in the text too, or is unreadable.
 * A file's copy is cleared from the cache, fetched into memory first when it is taken.
 */
async function shareOf(plugin: RollCallPlugin, event: SharedEvent): Promise<Share> {
  const link: Share | null =
    event.text !== undefined && firstWebAddress(event.text) !== null
      ? { kind: "text", text: event.text }
      : null;
  if ("unreadable" in event) return link ?? UNREADABLE;
  if (!("path" in event)) return { kind: "text", text: event.text };
  if (link && !isModelFileName(event.name)) {
    void plugin.clearShared({ path: event.path }).catch(() => {});
    return link;
  }
  return (await fetchCopy(plugin, event)) ?? link ?? UNREADABLE;
}

/** A shared file's copy, fetched from the cache and then cleared; null when it can't be
 * read. */
async function fetchCopy(
  plugin: RollCallPlugin,
  event: { path: string; name: string },
): Promise<Share | null> {
  try {
    const response = await fetch(Capacitor.convertFileSrc(event.path));
    if (!response.ok) return null;
    const blob = await response.blob();
    return { kind: "file", file: new File([blob], event.name, { type: blob.type }) };
  } catch {
    return null;
  } finally {
    void plugin.clearShared({ path: event.path }).catch(() => {});
  }
}

function aborted(): Error {
  return new DOMException("The read was cancelled", "AbortError");
}

export function nativeBridge(plugin: RollCallPlugin, version: string, app: AppPlugin): PhoneBridge {
  return {
    app: true,
    appVersion: `app-${version}`,
    nfcStatus: async () => (await plugin.nfcStatus()).status,
    readTag: (saltHex, signal) => {
      if (signal.aborted) return Promise.reject(aborted());
      return new Promise<TagRead>((resolve, reject) => {
        const onAbort = () => {
          reject(aborted());
          void plugin.cancelRead().catch(() => {});
        };
        signal.addEventListener("abort", onAbort, { once: true });
        plugin.readTag({ salt: saltHex }).then(
          (read) => {
            signal.removeEventListener("abort", onAbort);
            resolve({ tagUid: read.tagUid, blocks: read.blocks, readOk: read.readOk });
          },
          (error: unknown) => {
            signal.removeEventListener("abort", onAbort);
            reject(error instanceof Error ? error : new Error("tag read failed"));
          },
        );
      });
    },
    scanQr: async () => (await plugin.scanQr()).value ?? null,
    secureGet: async (key) => (await plugin.secureGet({ key })).value ?? null,
    secureSet: (key, value) => plugin.secureSet({ key, value }),
    secureRemove: (key) => plugin.secureRemove({ key }),
    onBack: (listener) =>
      stopping(app.addListener("backButton", ({ canGoBack }) => listener({ canGoBack }))),
    background: () => app.minimizeApp(),
    pushConfigure: async (firebase) => ({
      restarting: (await plugin.pushConfigure({ firebase }))?.restarting === true,
    }),
    pushRoute: async () => (await plugin.pushRoute()).route,
    pushRegister: (vapidKey) => plugin.pushRegister({ vapidKey }),
    pushUnregister: () => plugin.pushUnregister(),
    pushEndpoint: async () => (await plugin.pushEndpoint()).endpoint ?? null,
    onPushEndpoint: (listener) =>
      stopping(plugin.addListener("pushEndpoint", ({ endpoint }) => listener(endpoint ?? null))),
    onNotificationOpen: (listener) =>
      stopping(plugin.addListener("notificationOpened", ({ path }) => listener(path))),
    onShare: (listener) => {
      // A file share is passed on once its copy is fetched, which can take longer than a later
      // share: only the latest share is passed on.
      let latest = 0;
      return stopping(
        plugin.addListener("shared", (event) => {
          const arrival = ++latest;
          void shareOf(plugin, event).then((share) => {
            if (arrival === latest) listener(share);
          });
        }),
      );
    },
    notificationPermission: async () => (await plugin.notificationPermission()).permission,
    requestNotificationPermission: async () =>
      (await plugin.requestNotificationPermission()).permission,
    pushRouteName: async () => (await plugin.pushRouteName()).name ?? null,
  };
}

export interface Platform {
  isNativePlatform(): boolean;
}

/** Inside the Android app, install the native bridge; in a browser, do nothing. */
export async function installNativeBridge(
  platform: Platform = Capacitor,
  plugin: () => RollCallPlugin = () => registerPlugin<RollCallPlugin>("RollCall"),
  app: () => AppPlugin = () => App,
): Promise<boolean> {
  if (!platform.isNativePlatform()) return false;
  const native = plugin();
  const { version } = await native.appInfo();
  setBridge(nativeBridge(native, version, app()));
  return true;
}
