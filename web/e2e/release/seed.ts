// Seed a release candidate's fresh stack for the release specs, the way a household would:
// first-start setup makes the Admin, the API adds a Requester and a scanner, the scan
// simulator receives the spools, and the Requester submits a print request. e2e/release/
// stack.ts runs it once the stack is up; seeded.ts names what it adds.

import { ADMIN, BLACK, PASSWORD, RED, REQUESTER, REQUEST_TITLE, SCANNER } from "./seeded.ts";

/** Receive one new spool by scanning a fresh simulated tag of this color (RGBA hex) with the
 * scanner: the stack runs the scan simulator, rc-sim, where it can reach the server. */
export type ReceiveSpool = (color: string, scanner: { id: string; token: string }) => void;

const CSRF = { "X-Requested-With": "rollcall" };

/** A browser's session with the server: its cookie, kept between requests. */
class Session {
  private cookie = "";
  private readonly api: string;

  constructor(server: string) {
    this.api = `${server.replace(/\/$/, "")}/api/v1`;
  }

  async send(method: string, path: string, body?: unknown): Promise<unknown> {
    const request = () =>
      fetch(`${this.api}${path}`, {
        method,
        headers: { ...CSRF, "Content-Type": "application/json", Cookie: this.cookie },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
    let response: Response;
    try {
      response = await request();
    } catch (error) {
      // The server closed a kept-alive connection that sat idle while the simulator scanned,
      // before reading this request: send it again, once, on a new connection.
      if ((error as { cause?: { code?: string } }).cause?.code !== "UND_ERR_SOCKET") throw error;
      response = await request();
    }
    const cookies = response.headers.getSetCookie().map((c) => c.split(";")[0]);
    if (cookies.length > 0) this.cookie = cookies.join("; ");
    const text = await response.text();
    if (!response.ok) throw new Error(`${method} ${path}: HTTP ${response.status} ${text}`);
    return text ? JSON.parse(text) : null;
  }
}

interface Product {
  id: number;
  display_name: string;
  color_rgba: string;
}

export async function seed(
  server: string,
  setupCode: string,
  receive: ReceiveSpool,
): Promise<void> {
  const admin = new Session(server);
  await admin.send("POST", "/setup", { code: setupCode, username: ADMIN, password: PASSWORD });
  await admin.send("POST", "/users", {
    username: REQUESTER,
    password: PASSWORD,
    role: "viewer",
    requester: true,
  });
  const { token } = (await admin.send("POST", "/devices", SCANNER)) as { token: string };

  for (const stock of [BLACK, RED]) {
    for (let i = 0; i < stock.spools; i++) receive(stock.color, { id: SCANNER.id, token });
  }
  const products = (await admin.send("GET", "/products")) as Product[];
  const product = (color: string): Product => {
    const found = products.find((p) => p.color_rgba === color);
    if (!found) throw new Error(`no product for the scanned color ${color}`);
    return found;
  };
  await admin.send("PATCH", `/products/${product(BLACK.color).id}`, {
    display_name: BLACK.name,
    low_stock_threshold: BLACK.threshold,
  });
  await admin.send("PATCH", `/products/${product(RED.color).id}`, { display_name: RED.name });

  const requester = new Session(server);
  await requester.send("POST", "/auth/login", { username: REQUESTER, password: PASSWORD });
  await requester.send("POST", "/requests", {
    title: REQUEST_TITLE,
    link: "https://example.com/models/release-check-bracket",
    choices: [{ product_id: product(RED.color).id }],
  });
}
