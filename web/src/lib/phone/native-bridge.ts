/** The real phone bridge: the Android app's Kotlin plugin, reached through Capacitor.
 *
 * The plugin (android/app/src/main/java/.../RollCallPlugin.kt) reads tags, scans QR
 * codes and keeps values encrypted with the Android Keystore. The salt goes in; derived keys
 * never come back out. It also registers for phone notifications through the phone's route
 * and reports tapped ones, passes on shares from other apps, and picks and uploads model
 * files itself. Capacitor's official App plugin reports Back presses and sends the app to the
 * background.
 */

import { App } from "@capacitor/app";
import { Capacitor, registerPlugin, type PluginListenerHandle } from "@capacitor/core";
import {
  setBridge,
  type NfcStatus,
  type FirebaseClient,
  type PhoneBridge,
  type PushEndpoint,
  type PhoneFile,
  type PhoneNotificationPermission,
  type PhoneUploadResult,
  type PushRoute,
  type Share,
  type TagRead,
} from "#lib/phone/bridge.ts";
import { isModelFileName } from "#lib/requests/form.ts";
import { firstWebAddress } from "#lib/share/share.ts";

/** What the plugin sends for a share: the text, a file it copied into the app's cache, with
 * the copy's path, its display name and its size, or that it couldn't copy the file. A model
 * can be up to 95 MB, so the bytes never cross the bridge. A file comes with any text shared
 * alongside it; the web app chooses between them (`shareOf`). */
export type SharedEvent =
  | { text: string }
  | { path: string; name: string; size: number; text?: string }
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
  /** Choose a document in Android's picker: its address, name and size, or nothing. */
  pickModel(): Promise<{ source?: string; name?: string; size?: number }>;
  /** Stream a shared file's copy or a picked document to `url`, reporting `uploadProgress`
   * for `id`. Rejects when cancelled or when it fails. */
  uploadModel(options: {
    id: string;
    source: string;
    url: string;
    headers: Record<string, string>;
  }): Promise<{ status: number; body: string }>;
  cancelUpload(options: { id: string }): Promise<void>;
  addListener(
    eventName: "uploadProgress",
    listener: (event: { id: string; percent: number }) => void,
  ): Promise<PluginListenerHandle>;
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
 * address. A file that couldn't be copied gives way to a link in the text too, or is
 * unreadable. A file taken stays in the cache, to upload from, until it is let go of
 * (`letGo`); one not taken is cleared.
 */
function shareOf(plugin: RollCallPlugin, event: SharedEvent): Share {
  const link: Share | null =
    event.text !== undefined && firstWebAddress(event.text) !== null
      ? { kind: "text", text: event.text }
      : null;
  if ("unreadable" in event) return link ?? UNREADABLE;
  if (!("path" in event)) return { kind: "text", text: event.text };
  if (link && !isModelFileName(event.name)) {
    clearCopy(plugin, event.path);
    return link;
  }
  const file: PhoneFile = { source: event.path, name: event.name, size: event.size, shared: true };
  return { kind: "file", file };
}

function clearCopy(plugin: RollCallPlugin, path: string): void {
  void plugin.clearShared({ path }).catch(() => {});
}

let uploads = 0;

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
    onShare: (listener) =>
      stopping(plugin.addListener("shared", (event) => listener(shareOf(plugin, event)))),
    notificationPermission: async () => (await plugin.notificationPermission()).permission,
    requestNotificationPermission: async () =>
      (await plugin.requestNotificationPermission()).permission,
    pushRouteName: async () => (await plugin.pushRouteName()).name ?? null,
    pickFile: async () => {
      const { source, name, size } = await plugin.pickModel();
      if (source === undefined || name === undefined || size === undefined) return null;
      return { source, name, size, shared: false };
    },
    upload: (file, url, headers, onprogress) => {
      const id = String(++uploads);
      let cancelled = false;
      const progress = plugin.addListener("uploadProgress", (event) => {
        if (event.id === id) onprogress(event.percent);
      });
      const done = (async (): Promise<PhoneUploadResult> => {
        try {
          await progress;
          // Cancelled before the plugin heard of it: it would not know the id to cancel.
          if (cancelled) return { failed: "cancelled" };
          const { status, body } = await plugin.uploadModel({
            id,
            source: file.source,
            url,
            headers,
          });
          return { status, body };
        } catch {
          return { failed: cancelled ? "cancelled" : "dropped" };
        } finally {
          void progress.then((listening) => listening.remove());
        }
      })();
      return {
        done,
        cancel: () => {
          cancelled = true;
          void plugin.cancelUpload({ id }).catch(() => {});
        },
      };
    },
    letGo: (file) => {
      if (file.shared) clearCopy(plugin, file.source);
    },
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
