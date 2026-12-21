/** A small client for the server's JSON API under /api/v1.
 *
 * The session cookie is sent automatically (same origin). Every request carries the
 * `X-Requested-With: rollcall` header, which the server requires on changes made
 * with the cookie and which pages on other sites cannot add.
 */

export const API_PREFIX = "/api/v1";
/** How long a page waits for the server before saying it cannot be reached. */
export const API_TIMEOUT_MS = 15_000;
export const CSRF_HEADER = { "X-Requested-With": "rollcall" } as const;

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
    /** The error body's `detail`, for pages that show problems field by field. */
    readonly detail?: unknown,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

export interface RequestOptions {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  signal?: AbortSignal;
}

// In a browser the API is on the same site. In the phone app the pages come from the app
// itself, so requests go to the paired server's address instead (Capacitor's native HTTP
// keeps the session cookie for it).
let apiBase = "";

/** Send API requests to another server ("" for this site). */
export function setApiBase(url: string): void {
  apiBase = url.replace(/\/+$/, "");
}

/** A Cloudflare Access service token, which the phone app sends to pass Access in front of
 * the server when away from home. That lets the phone browse the web app from anywhere, while
 * its scans stay on the home network and queue until it is back (ADR-0006). */
export interface AccessToken {
  clientId: string;
  clientSecret: string;
}

let access: AccessToken | null = null;

/** Send this service token with every request to the paired server, or stop (null). */
export function setAccessToken(token: AccessToken | null): void {
  access = token;
}

/** The Access headers for a request to `url`: only over HTTPS, where they cannot be read on
 * the way, and only in the phone app, the one place a token is set. */
export function accessHeaders(url: string): Record<string, string> {
  if (!access || !url.toLowerCase().startsWith("https://")) return {};
  return {
    "CF-Access-Client-Id": access.clientId,
    "CF-Access-Client-Secret": access.clientSecret,
  };
}

export function apiUrl(path: string): string {
  return apiBase + API_PREFIX + path;
}

type Listener = () => void;
const unauthorizedListeners = new Set<Listener>();

/** Called when a request comes back 401: the session has ended or never existed. */
export function onUnauthorized(listener: Listener): () => void {
  unauthorizedListeners.add(listener);
  return () => unauthorizedListeners.delete(listener);
}

/** Tell the unauthorized listeners that a request came back 401. */
export function notifyUnauthorized(): void {
  unauthorizedListeners.forEach((listener) => listener());
}

/** Told as each write (any request but a GET) starts; returns what to call if the server
 * accepts that write. */
export type WriteListener = () => () => void;
const writeListeners = new Set<WriteListener>();

/** Listen for writes, until the returned function is called. */
export function onWrite(listener: WriteListener): () => void {
  writeListeners.add(listener);
  return () => writeListeners.delete(listener);
}

/** The message in a FastAPI error body: a string, or a list of validation errors. */
export function errorMessage(body: unknown, fallback: string): string {
  if (body && typeof body === "object" && "detail" in body) {
    const detail = (body as { detail: unknown }).detail;
    if (typeof detail === "string") return detail;
    if (Array.isArray(detail)) {
      const messages = detail
        .map((item) => (item && typeof item === "object" ? (item as { msg?: unknown }).msg : null))
        .filter((msg): msg is string => typeof msg === "string");
      if (messages.length) return messages.join("; ");
    }
  }
  return fallback;
}

/** Something other than the server answered: a sign-in page of Cloudflare Access, a proxy's
 * error page, a captive Wi-Fi portal. Not an answer, so it reads as "cannot reach". */
export const NOT_THE_SERVER = Symbol("not the server");

/** The body of an answer: its JSON, undefined when empty, or NOT_THE_SERVER when it is not
 * JSON, which the server always sends. */
export function parseAnswer(text: string): unknown {
  if (!text) return undefined;
  try {
    return JSON.parse(text);
  } catch {
    return NOT_THE_SERVER;
  }
}

async function readJson(response: Response): Promise<unknown> {
  return parseAnswer(await response.text());
}

/** The method, credentials, headers and JSON body of a request to the API at `url`, as
 * every API request sends them. */
export function requestInit(
  url: string,
  method: NonNullable<RequestOptions["method"]>,
  body?: unknown,
): RequestInit {
  const headers: Record<string, string> = {
    Accept: "application/json",
    ...CSRF_HEADER,
    ...accessHeaders(url),
  };
  const init: RequestInit = {
    method,
    credentials: apiBase ? "include" : "same-origin",
    headers,
  };
  if (body !== undefined) {
    headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(body);
  }
  return init;
}

export async function api<T>(
  path: string,
  options: RequestOptions = {},
  fetchFn: typeof fetch = fetch,
): Promise<T> {
  const method = options.method ?? "GET";
  const accepted = method === "GET" ? [] : [...writeListeners].map((listener) => listener());
  const init = requestInit(apiUrl(path), method, options.body);

  // A server that never answers (an address the phone cannot reach, a dropped
  // connection) would otherwise leave the page loading until the OS gives up. The timer
  // races the request because the phone's native HTTP may not honour the abort.
  const abort = new AbortController();
  init.signal = options.signal ? AbortSignal.any([options.signal, abort.signal]) : abort.signal;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => {
      abort.abort();
      reject(new Error("timed out"));
    }, API_TIMEOUT_MS);
  });
  const answer = (async () => {
    const response = await fetchFn(apiUrl(path), init);
    return { response, body: await readJson(response) };
  })();
  let response: Response;
  let body: unknown;
  try {
    ({ response, body } = await Promise.race([answer, timeout]));
  } catch {
    throw new ApiError(0, "Cannot reach the server");
  } finally {
    clearTimeout(timer);
    answer.catch(() => {});
  }
  if (body === NOT_THE_SERVER) throw new ApiError(0, "Cannot reach the server");
  if (!response.ok) {
    if (response.status === 401) notifyUnauthorized();
    const detail =
      body && typeof body === "object" ? (body as { detail?: unknown }).detail : undefined;
    throw new ApiError(
      response.status,
      errorMessage(body, `Request failed (${response.status})`),
      detail,
    );
  }
  accepted.forEach((done) => done());
  return body as T;
}
