/** The phone's pairing (server, token, device ID), the tag key constant, the Cloudflare
 * Access service token, whether the phone records actions, whether it is a user's phone, the
 * household currency, the server chosen before it is set up and the opening screen, kept in the bridge's encrypted
 * storage and nowhere else. */

import type { AccessToken } from "#lib/api/client.ts";
import { bridge } from "#lib/phone/bridge.ts";

export interface Pairing {
  url: string;
  token: string;
  deviceId: string;
}

const PAIRING_KEY = "pairing";
const SALT_KEY = "kdf_salt";
const ACCESS_KEY = "cf_access";
const RECORDS_KEY = "records";
const USER_PHONE_KEY = "user_phone";
const CURRENCY_KEY = "currency";
const SERVER_KEY = "server";
const OPEN_ON_KEY = "open_on";

/** Where the app opens: Inventory ("stock") or Scan. */
export type OpenOn = "stock" | "scan";

export async function loadPairing(): Promise<Pairing | null> {
  const text = await bridge().secureGet(PAIRING_KEY);
  if (!text) return null;
  try {
    const value = JSON.parse(text) as Partial<Pairing>;
    if (
      typeof value.url === "string" &&
      typeof value.token === "string" &&
      typeof value.deviceId === "string"
    ) {
      return { url: value.url, token: value.token, deviceId: value.deviceId };
    }
  } catch {
    // Unreadable: treat as not paired.
  }
  return null;
}

export async function savePairing(pairing: Pairing, salt: string): Promise<void> {
  await bridge().secureSet(PAIRING_KEY, JSON.stringify(pairing));
  await bridge().secureSet(SALT_KEY, salt);
}

export function loadSalt(): Promise<string | null> {
  return bridge().secureGet(SALT_KEY);
}

export async function saveSalt(salt: string): Promise<void> {
  await bridge().secureSet(SALT_KEY, salt);
}

export async function loadAccess(): Promise<AccessToken | null> {
  const text = await bridge().secureGet(ACCESS_KEY);
  if (!text) return null;
  try {
    const value = JSON.parse(text) as Partial<AccessToken>;
    if (typeof value.clientId === "string" && typeof value.clientSecret === "string") {
      return { clientId: value.clientId, clientSecret: value.clientSecret };
    }
  } catch {
    // Unreadable: treat as no token; the next visit home fetches it again.
  }
  return null;
}

/** Keep the server's Access token, or forget it when the server has none. */
export async function saveAccess(access: AccessToken | null): Promise<void> {
  if (access) await bridge().secureSet(ACCESS_KEY, JSON.stringify(access));
  else await bridge().secureRemove(ACCESS_KEY);
}

/** Whether this phone records actions: false for a Viewer's phone. True until told. */
export async function loadRecords(): Promise<boolean> {
  return (await bridge().secureGet(RECORDS_KEY)) !== "false";
}

export async function saveRecords(records: boolean): Promise<void> {
  await bridge().secureSet(RECORDS_KEY, String(records));
}

/** Whether this is a user's phone (set up by signing in), not a shared phone. False until
 * told, so a phone never registers for phone notifications before the server says so. */
export async function loadUserPhone(): Promise<boolean> {
  return (await bridge().secureGet(USER_PHONE_KEY)) === "true";
}

export async function saveUserPhone(userPhone: boolean): Promise<void> {
  await bridge().secureSet(USER_PHONE_KEY, String(userPhone));
}

/** The currency every price shows in, as the server last said; null until told. */
export function loadCurrency(): Promise<string | null> {
  return bridge().secureGet(CURRENCY_KEY);
}

/** Keep the server's currency, or forget it when an older server doesn't say. */
export async function saveCurrency(currency: string | null): Promise<void> {
  if (currency) await bridge().secureSet(CURRENCY_KEY, currency);
  else await bridge().secureRemove(CURRENCY_KEY);
}

/** The server chosen on the first-start screen, before the phone is set up. */
export function loadServer(): Promise<string | null> {
  return bridge().secureGet(SERVER_KEY);
}

export async function saveServer(url: string | null): Promise<void> {
  if (url) await bridge().secureSet(SERVER_KEY, url);
  else await bridge().secureRemove(SERVER_KEY);
}

export async function loadOpenOn(): Promise<OpenOn | null> {
  const value = await bridge().secureGet(OPEN_ON_KEY);
  return value === "stock" || value === "scan" ? value : null;
}

export async function saveOpenOn(value: OpenOn): Promise<void> {
  await bridge().secureSet(OPEN_ON_KEY, value);
}

export async function forgetPairing(): Promise<void> {
  for (const key of [
    PAIRING_KEY,
    SALT_KEY,
    ACCESS_KEY,
    RECORDS_KEY,
    USER_PHONE_KEY,
    CURRENCY_KEY,
    SERVER_KEY,
    OPEN_ON_KEY,
  ]) {
    await bridge().secureRemove(key);
  }
}
