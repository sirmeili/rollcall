/** The phone app's running scanner: pairing, queue, scan flow, heartbeat and retries.
 *
 * Started when the app opens (if it is paired) and stopped when it closes. Every 5 minutes,
 * and when the app comes back to the front, it sends a heartbeat with the queue size.
 * Queued scans are retried when due, and all of them at once as soon as the server answers
 * again (a heartbeat, a lookup or any other request). Away from home the server answers
 * but refuses scans, so they stay queued until the phone is home.
 *
 * At start and whenever the app comes back to the front, the first heartbeat that reaches
 * the server at home also fetches the tag key constant, the Access token and the household
 * currency again, so a token replaced on the server reaches the phone without pairing again.
 * The currency is kept, so prices show in it offline too. A user's phone also
 * registers for phone notifications (push.ts), and asks once for Android's permission to show
 * them (permission.ts).
 *
 * Away from home that heartbeat is refused, so with a user signed in the phone reports its
 * app version through the session instead (own-phone.ts), and learns from the answer that it
 * is a user's phone, with the same registering and asking. If no user is known yet, it
 * reports in once one signs in, until the next start or return to the front.
 */

import { setAccessToken, type AccessToken } from "#lib/api/client.ts";
import { session as auth } from "#lib/auth/session.svelte.ts";
import { bridge, type PhoneBridge } from "#lib/phone/bridge.ts";
import { DeviceApi, reachOf, type Reach, type ScanResult } from "#lib/phone/device-api.ts";
import {
  loadAccess,
  loadCurrency,
  loadPairing,
  loadRecords,
  loadSalt,
  loadUserPhone,
  saveAccess,
  saveCurrency,
  saveRecords,
  saveSalt,
  saveUserPhone,
  type Pairing,
} from "#lib/phone/pairing-store.ts";
import { reportSeen } from "#lib/phone/own-phone.ts";
import { askPermissionOnce } from "#lib/phone/permission.ts";
import { PhonePush } from "#lib/phone/push.ts";
import { OfflineQueue, type QueueStore } from "#lib/phone/queue.ts";
import { ScanFlow, type FlowDeps } from "#lib/phone/scan-flow.ts";

export const HEARTBEAT_MS = 5 * 60_000;
const QUEUE_KEY = "queue";

export function queueStore(native: PhoneBridge): QueueStore {
  return {
    load: () => native.secureGet(QUEUE_KEY),
    save: (text) => native.secureSet(QUEUE_KEY, text),
  };
}

export class PhoneSession {
  readonly flow: ScanFlow;
  /** Registering for phone notifications, on a user's phone. */
  readonly push: PhonePush;
  /** Whether this is a user's phone; a shared phone never gets phone notifications. */
  userPhone = false;
  /** How the last request reached the server; null until the first answer. */
  reach: Reach | null = null;
  /** The Access token sent with every request, when the server has one. */
  access: AccessToken | null = null;
  /** Whether this phone records actions: false for a Viewer's phone (it only looks up). */
  records = true;
  /** The currency every price shows in, as the server last said; null until told. */
  currency: string | null = null;
  /** Where a New scan gets its price (the Delivery prompt); no price when unset. */
  pricing: FlowDeps["price"] | null = null;
  private reachListeners = new Set<(reach: Reach) => void>();
  private answerListeners = new Set<(eventId: string, result: ScanResult) => void>();
  private refreshDue = true;
  /** Reporting in through the signed-in session: "due" when the next heartbeat is the one
   * on start or on coming back to the front, which reports in if it is refused as away from
   * home; "waitingForSignIn" when that heartbeat was refused as away before a signed-in user
   * was known, so the phone reports in once one is, until the next start or front. */
  private report: "idle" | "due" | "waitingForSignIn" = "idle";
  private stopSignIn: (() => void) | null = null;
  /** Counts stops and answers to provisioning, so a report answered after either is
   * known to be late. */
  private turn = 0;
  private heartbeatTimer: ReturnType<typeof setInterval> | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private unsubscribe: (() => void) | null = null;
  private flushing: Promise<void> | null = null;
  private asking: Promise<void> | null = null;
  private readonly onVisible = () => {
    if (document.visibilityState !== "visible") return;
    this.refreshDue = true;
    this.report = "due";
    void this.beat();
  };

  constructor(
    readonly pairing: Pairing,
    public salt: string,
    readonly api: DeviceApi,
    readonly queue: OfflineQueue,
    private readonly native: PhoneBridge,
    private readonly fetchFn?: typeof fetch,
  ) {
    this.push = new PhonePush(native, pairing.deviceId, () => this.userPhone, fetchFn);
    this.flow = new ScanFlow({
      api,
      queue,
      pairing,
      appVersion: native.appVersion,
      onReach: (reach) => this.reached(reach),
      records: () => this.records,
      price: (read, card) => (this.pricing ? this.pricing(read, card) : null),
    });
  }

  /** Follow the Online / Offline / Away status; called at once with the current one. */
  subscribeReach(listener: (reach: Reach) => void): () => void {
    this.reachListeners.add(listener);
    if (this.reach !== null) listener(this.reach);
    return () => this.reachListeners.delete(listener);
  }

  /** Told each queued scan's answer, once it has been sent. */
  subscribeAnswers(listener: (eventId: string, result: ScanResult) => void): () => void {
    this.answerListeners.add(listener);
    return () => this.answerListeners.delete(listener);
  }

  private reached(reach: Reach): void {
    if (this.reach === reach) return;
    this.reach = reach;
    this.reachListeners.forEach((listener) => listener(reach));
    // The server is back: send what was queued now, not when its backoff runs out.
    if (reach === "online" && this.queue.size > 0) void this.retry(true);
  }

  /** The session for this phone, or null if it has not been paired. */
  static async open(
    native: PhoneBridge = bridge(),
    fetchFn?: typeof fetch,
  ): Promise<PhoneSession | null> {
    const pairing = await loadPairing();
    const salt = await loadSalt();
    if (!pairing || !salt) return null;
    const queue = await OfflineQueue.open(queueStore(native));
    const api = new DeviceApi(pairing, fetchFn);
    const session = new PhoneSession(pairing, salt, api, queue, native, fetchFn);
    session.access = await loadAccess();
    session.records = await loadRecords();
    session.userPhone = await loadUserPhone();
    session.currency = await loadCurrency();
    return session;
  }

  start(): void {
    setAccessToken(this.access);
    auth.deviceCurrency = this.currency;
    this.unsubscribe = this.queue.subscribe(() => this.scheduleRetry());
    this.report = "due";
    this.stopSignIn = auth.onSignedIn(() => {
      if (this.report !== "waitingForSignIn") return;
      this.report = "idle";
      void this.reportIn();
    });
    void this.beat();
    this.heartbeatTimer = setInterval(() => void this.beat(), HEARTBEAT_MS);
    this.scheduleRetry();
    document.addEventListener("visibilitychange", this.onVisible);
    this.push.start();
    if (this.userPhone) this.askPermission();
  }

  /** Ask for Android's notification permission, once on a user's phone (permission.ts). */
  private askPermission(): void {
    this.asking ??= askPermissionOnce(this.native).catch(() => {});
  }

  stop(): void {
    this.turn++;
    document.removeEventListener("visibilitychange", this.onVisible);
    this.stopSignIn?.();
    this.stopSignIn = null;
    if (this.heartbeatTimer !== null) clearInterval(this.heartbeatTimer);
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.heartbeatTimer = this.retryTimer = null;
    this.unsubscribe?.();
    this.flow.stop();
    this.push.stop();
  }

  /** Send a heartbeat, then retry the queue if the server answered. */
  async beat(): Promise<void> {
    const reporting = this.report === "due";
    if (reporting) this.report = "idle";
    try {
      await this.api.heartbeat(this.native.appVersion, this.queue.size);
    } catch (error) {
      const reach = reachOf(error);
      this.reached(reach);
      if (reach === "away" && reporting) await this.reportIn();
      return; // The next heartbeat tries again.
    }
    this.reached("online");
    await this.refresh();
    await this.retry(true);
  }

  /** Away from home, with a user signed in (or once one is): report the app version
   * through the session, and learn from a 204 that this is a user's phone, if it did not
   * know already. Any other answer changes nothing; a phone stops being a user's phone only
   * through provisioning at home. If the phone stops, or provisioning at home answers,
   * while the report is on its way, its late answer changes nothing either: provisioning
   * is the newer word. */
  private async reportIn(): Promise<void> {
    if (!auth.user) {
      this.report = "waitingForSignIn";
      return;
    }
    const turn = this.turn;
    if (!(await reportSeen(this.pairing.deviceId, this.native.appVersion, this.fetchFn))) return;
    if (this.turn !== turn || this.userPhone) return;
    await saveUserPhone(true);
    if (this.turn !== turn) return;
    this.becameUserPhone();
  }

  /** On first learning this is a user's phone: register for phone notifications and ask
   * once for Android's permission. */
  private becameUserPhone(): void {
    this.userPhone = true;
    void this.push.sync();
    this.askPermission();
  }

  /** Fetch the tag key constant and the Access token again, once per start or return to the
   * front. A failure leaves the stored ones in use and tries again on the next heartbeat. */
  private async refresh(): Promise<void> {
    if (!this.refreshDue) return;
    this.refreshDue = false;
    try {
      const fresh = await this.api.provisioning();
      this.turn++;
      await saveSalt(fresh.salt);
      await saveAccess(fresh.access);
      await saveRecords(fresh.records);
      await saveUserPhone(fresh.userPhone);
      await saveCurrency(fresh.currency);
      this.records = fresh.records;
      this.currency = auth.deviceCurrency = fresh.currency;
      if (fresh.userPhone && !this.userPhone) this.becameUserPhone();
      else this.userPhone = fresh.userPhone;
      this.salt = fresh.salt;
      this.access = fresh.access;
      setAccessToken(fresh.access);
    } catch {
      this.refreshDue = true;
    }
  }

  /** Send the queue: what is due, or everything with `all`. One send runs at a time. */
  async retry(all = false): Promise<void> {
    if (this.flushing) return this.flushing;
    this.flushing = (async () => {
      try {
        await this.queue.flush(
          async (event) => {
            const result = await this.api.scan(event);
            this.answerListeners.forEach((listener) => listener(event.event_id, result));
          },
          Date.now(),
          all,
        );
      } finally {
        this.flushing = null;
      }
    })();
    return this.flushing;
  }

  private scheduleRetry(): void {
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    const due = this.queue.nextDue();
    if (due === null) return;
    this.retryTimer = setTimeout(
      () => {
        this.retryTimer = null;
        void this.retry().then(() => this.scheduleRetry());
      },
      Math.max(due - Date.now(), 0),
    );
  }
}
