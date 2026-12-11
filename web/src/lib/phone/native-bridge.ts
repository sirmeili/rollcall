/** The real phone bridge: the Android app's Kotlin plugin, reached through Capacitor.
 *
 * The plugin (android/app/src/main/java/.../RollCallPlugin.kt) reads tags, scans QR
 * codes and keeps values encrypted with the Android Keystore. The salt goes in; derived keys
 * never come back out. It also registers for phone notifications through the phone's route
 * and reports tapped ones, and passes on shares from other apps. Capacitor's official App plugin reports Back presses and sends the
 * app to the background.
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

/** What the plugin sends for a share: the text, or a file it copied into the app's cache,
 * with the path to fetch it from and its display name. A model can be up to 95 MB, so the
 * bytes never cross the bridge. */
export type SharedEvent = { text: string } | { path: string; name: string };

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

/** The share a `shared` event brings, or null when a shared file's copy can't be read. A
 * file's copy is fetched into memory and then cleared from the cache, read or not. */
async function shareOf(plugin: RollCallPlugin, event: SharedEvent): Promise<Share | null> {
  if ("text" in event) return { kind: "text", text: event.text };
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
    onShare: (listener) =>
      stopping(
        plugin.addListener("shared", (event) => {
          void shareOf(plugin, event).then((share) => share && listener(share));
        }),
      ),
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
