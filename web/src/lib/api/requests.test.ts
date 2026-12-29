import { afterEach, describe, expect, it, vi } from "vitest";
import {
  API_TIMEOUT_MS,
  ApiError,
  onUnauthorized,
  setAccessToken,
  setApiBase,
} from "#lib/api/client.ts";
import {
  addPhotos,
  changePriority,
  editRequest,
  fetchPhoto,
  fileUrl,
  getRequest,
  listRequests,
  markNextToPrint,
  moveRequest,
  photoUrl,
  problemsOf,
  removePhoto,
  setJobCount,
  submitRequest,
  submittedCount,
  uploadModel,
  uploadPhoto,
  type RequestEdit,
} from "#lib/api/requests.ts";
import {
  browserBridge,
  setBridge,
  type PhoneFile,
  type PhoneUploadResult,
} from "#lib/phone/bridge.ts";
import { fakeFetch } from "../../test/fixtures.ts";

afterEach(() => vi.unstubAllGlobals());

describe("Next to print", () => {
  it("marks a request on a printer, and changes its job count", async () => {
    const fetch = fakeFetch({
      "POST /requests/41/next-to-print": { id: 41 },
      "PUT /requests/41/job-count": { id: 41 },
    });
    vi.stubGlobal("fetch", fetch);

    await markNextToPrint(41, "queued", 2, 6);
    await setJobCount(41, "printing", 8);

    expect(fetch.calls.map((c) => [c.method, c.path, c.body])).toEqual([
      [
        "POST",
        "/requests/41/next-to-print",
        { from_status: "queued", printer_id: 2, job_count: 6 },
      ],
      ["PUT", "/requests/41/job-count", { from_status: "printing", job_count: 8 }],
    ]);
  });
});

describe("the request calls", () => {
  it("list, read, submit, edit and reprioritise requests", async () => {
    const body = { title: "Lamp" } as RequestEdit;
    const fetch = fakeFetch({
      "GET /requests": [],
      "GET /requests/41": { id: 41 },
      "POST /requests": { id: 42 },
      "PATCH /requests/41": { id: 41 },
      "POST /requests/41/priority": { id: 41 },
      "GET /requests/count": { submitted: 3 },
    });
    vi.stubGlobal("fetch", fetch);

    await listRequests();
    await getRequest(41);
    await submitRequest(body);
    await editRequest(41, body);
    await changePriority(41, "urgent");
    expect(await submittedCount()).toBe(3);

    expect(fetch.calls.map((c) => [c.method, c.path, c.body])).toEqual([
      ["GET", "/requests", undefined],
      ["GET", "/requests/41", undefined],
      ["POST", "/requests", body],
      ["PATCH", "/requests/41", body],
      ["POST", "/requests/41/priority", { priority: "urgent" }],
      ["GET", "/requests/count", undefined],
    ]);
    expect(fileUrl(41)).toMatch(/\/api\/v1\/requests\/41\/file$/);
  });

  it("list a tab with the status filter and Only mine, leaving out what is off", async () => {
    const fetch = fakeFetch({
      "GET /requests?tab=closed": [],
      "GET /requests?tab=active&status=queued&status=failed&mine=true": [],
    });
    vi.stubGlobal("fetch", fetch);

    await listRequests({ tab: "closed", statuses: [], mine: false });
    await listRequests({ tab: "active", statuses: ["queued", "failed"], mine: true });

    expect(fetch.calls.map((c) => c.path)).toEqual([
      "/requests?tab=closed",
      "/requests?tab=active&status=queued&status=failed&mine=true",
    ]);
  });
});

/** Stands in for XMLHttpRequest: records what is sent, and the test answers. */
class FakeXhr {
  static last: FakeXhr;
  method = "";
  url = "";
  headers: Record<string, string> = {};
  body: unknown = null;
  withCredentials = false;
  status = 0;
  responseText = "";
  upload: { onprogress: ((event: ProgressEvent) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;
  abort = vi.fn(() => this.onabort?.());

  constructor() {
    FakeXhr.last = this;
  }

  open(method: string, url: string): void {
    this.method = method;
    this.url = url;
  }

  setRequestHeader(name: string, value: string): void {
    this.headers[name] = value;
  }

  send(body: unknown): void {
    this.body = body;
  }

  answer(status: number, body: unknown): void {
    this.status = status;
    this.responseText = JSON.stringify(body);
    this.onload?.();
  }
}

const Xhr = FakeXhr as unknown as typeof XMLHttpRequest;

function start(onprogress = vi.fn()) {
  const file = new File(["solid part"], "my part.stl");
  const handle = uploadModel(file, onprogress, Xhr);
  return { file, handle, xhr: FakeXhr.last, onprogress };
}

describe("uploadModel", () => {
  it("sends the file as the body, named in the address, with the CSRF header", async () => {
    const { file, handle, xhr } = start();

    expect(xhr.method).toBe("POST");
    expect(xhr.url).toMatch(/\/requests\/uploads\?name=my%20part\.stl$/);
    expect(xhr.body).toBe(file);
    expect(xhr.withCredentials).toBe(true);
    expect(xhr.headers).toMatchObject({
      "Content-Type": "application/octet-stream",
      "X-Requested-With": "rollcall",
    });
    xhr.answer(201, { id: "u1", name: "my part.stl", size: 10, kind: "stl" });
    await expect(handle.done).resolves.toEqual({
      id: "u1",
      name: "my part.stl",
      size: 10,
      kind: "stl",
    });
  });

  it("reports progress as a percentage", () => {
    const { xhr, onprogress } = start();

    xhr.upload.onprogress?.({ lengthComputable: true, loaded: 38, total: 100 } as ProgressEvent);
    xhr.upload.onprogress?.({ lengthComputable: false, loaded: 1, total: 0 } as ProgressEvent);

    expect(onprogress.mock.calls).toEqual([[38]]);
  });

  it("rejects with the server's message about the file", async () => {
    const { handle, xhr } = start();

    xhr.answer(422, { detail: { problems: { file: "That isn't a 3MF or STL file." } } });

    await expect(handle.done).rejects.toMatchObject({
      status: 422,
      message: "That isn't a 3MF or STL file.",
    });
  });

  it("rejects with any other refusal", async () => {
    const { handle, xhr } = start();

    xhr.answer(413, { detail: "request body too large" });

    await expect(handle.done).rejects.toMatchObject({ status: 413 });
  });

  it("rejects when the connection drops or it is cancelled", async () => {
    const dropped = start();
    dropped.xhr.onerror?.();
    await expect(dropped.handle.done).rejects.toMatchObject({ status: 0 });

    const cancelled = start();
    cancelled.handle.cancel();
    expect(cancelled.xhr.abort).toHaveBeenCalled();
    await expect(cancelled.handle.done).rejects.toMatchObject({ message: "Upload cancelled" });
  });
});

describe("uploadModel in the phone app", () => {
  const FILE: PhoneFile = {
    source: "/data/cache/shared/1",
    name: "my part.stl",
    size: 84_397_671,
    shared: true,
  };

  /** The phone's upload: what it was asked, and the test ends it. */
  function phoneUpload() {
    let end: (result: PhoneUploadResult) => void = () => {};
    const cancel = vi.fn();
    const upload = vi.fn(
      (
        _file: PhoneFile,
        _url: string,
        _headers: Record<string, string>,
        _onprogress: (percent: number) => void,
      ) => ({
        done: new Promise<PhoneUploadResult>((resolve) => (end = resolve)),
        cancel,
      }),
    );
    setBridge({ ...browserBridge, app: true, upload });
    const onprogress = vi.fn();
    const handle = uploadModel(FILE, onprogress, Xhr);
    return { handle, upload, cancel, onprogress, end: (result: PhoneUploadResult) => end(result) };
  }

  afterEach(() => {
    setBridge(browserBridge);
    setApiBase("");
    setAccessToken(null);
  });

  it("hands the file to the phone to stream, with the browser's headers, not to XMLHttpRequest", async () => {
    setApiBase("https://rollcall.example.com");
    setAccessToken({ clientId: "id", clientSecret: "secret" });
    FakeXhr.last = undefined as unknown as FakeXhr;

    const { handle, upload, end } = phoneUpload();

    expect(FakeXhr.last).toBeUndefined();
    expect(upload).toHaveBeenCalledWith(
      FILE,
      "https://rollcall.example.com/api/v1/requests/uploads?name=my%20part.stl",
      {
        Accept: "application/json",
        "Content-Type": "application/octet-stream",
        "X-Requested-With": "rollcall",
        "CF-Access-Client-Id": "id",
        "CF-Access-Client-Secret": "secret",
      },
      expect.any(Function),
    );
    end({ status: 201, body: JSON.stringify({ id: "u1", name: "my part.stl" }) });
    await expect(handle.done).resolves.toEqual({ id: "u1", name: "my part.stl" });
  });

  it("passes the phone's progress on", () => {
    const { upload, onprogress } = phoneUpload();

    upload.mock.calls[0]?.[3](42);

    expect(onprogress).toHaveBeenCalledWith(42);
  });

  it("rejects with the server's message about the file, or the status", async () => {
    const refused = phoneUpload();
    refused.end({
      status: 422,
      body: JSON.stringify({ detail: { problems: { file: "That isn't a 3MF or STL file." } } }),
    });
    await expect(refused.handle.done).rejects.toMatchObject({
      status: 422,
      message: "That isn't a 3MF or STL file.",
    });

    const proxy = phoneUpload();
    proxy.end({ status: 502, body: "<html>Bad gateway</html>" });
    await expect(proxy.handle.done).rejects.toMatchObject({
      status: 502,
      message: "Upload failed (502)",
    });
  });

  it("tells the unauthorized listeners about a 401", async () => {
    const listener = vi.fn();
    const stop = onUnauthorized(listener);
    const { handle, end } = phoneUpload();

    end({ status: 401, body: JSON.stringify({ detail: "Not signed in" }) });

    await expect(handle.done).rejects.toMatchObject({ status: 401 });
    expect(listener).toHaveBeenCalledOnce();
    stop();
  });

  it("rejects as the browser does when the connection drops", async () => {
    const { handle, end } = phoneUpload();

    end({ failed: "dropped" });

    await expect(handle.done).rejects.toMatchObject({
      status: 0,
      message: "The connection dropped",
    });
  });

  it("cancels the phone's upload, and rejects as cancelled", async () => {
    const { handle, cancel, end } = phoneUpload();

    handle.cancel();
    end({ failed: "cancelled" });

    expect(cancel).toHaveBeenCalled();
    await expect(handle.done).rejects.toMatchObject({ status: 0, message: "Upload cancelled" });
  });
});

describe("problemsOf", () => {
  it("reads the field problems from a refused request only", () => {
    const problems = { title: "Enter a title." };
    expect(problemsOf(new ApiError(422, "x", { problems }))).toEqual(problems);
    expect(problemsOf(new ApiError(422, "x", "plain"))).toBeNull();
    expect(problemsOf(new ApiError(400, "x", { problems }))).toBeNull();
    expect(problemsOf(new Error("x"))).toBeNull();
  });
});

describe("the photo calls", () => {
  it("move to Done with photos, add them later, remove one, and show one", async () => {
    const fetch = fakeFetch({
      "POST /requests/41/moves": { id: 41 },
      "POST /requests/41/photos": { id: 41 },
      "DELETE /requests/41/photos/p1": { id: 41 },
    });
    vi.stubGlobal("fetch", fetch);

    await moveRequest(41, "printing", "done", "", ["p1"]);
    await addPhotos(41, ["p2"]);
    await removePhoto(41, "p1");

    expect(fetch.calls.map((c) => [c.method, c.path, c.body])).toEqual([
      [
        "POST",
        "/requests/41/moves",
        { from_status: "printing", to_status: "done", note: "", photo_ids: ["p1"] },
      ],
      ["POST", "/requests/41/photos", { photo_ids: ["p2"] }],
      ["DELETE", "/requests/41/photos/p1", undefined],
    ]);
    expect(photoUrl(41, "p1")).toMatch(/\/api\/v1\/requests\/41\/photos\/p1$/);
  });

  it("uploads a photo as the body, and rejects with the server's message about it", async () => {
    const file = new File(["jpeg"], "front.jpg", { type: "image/jpeg" });
    const done = uploadPhoto(file, Xhr);
    const xhr = FakeXhr.last;
    expect(xhr.url).toMatch(/\/requests\/photo-uploads\?name=front\.jpg$/);
    expect(xhr.body).toBe(file);
    xhr.answer(201, { id: "p1", name: "front.jpg" });
    await expect(done).resolves.toEqual({ id: "p1", name: "front.jpg" });

    const refused = uploadPhoto(file, Xhr);
    FakeXhr.last.answer(422, {
      detail: { problems: { photo: "That isn't a JPEG or PNG photo." } },
    });
    await expect(refused).rejects.toMatchObject({ message: "That isn't a JPEG or PNG photo." });
  });
});

describe("downloading a photo for the phone app", () => {
  afterEach(() => vi.useRealTimers());

  const image = (body: BodyInit | null) =>
    new Response(body, { headers: { "Content-Type": "image/png" } });
  const never = new AbortController().signal;

  it("gives the photo's bytes as they came, with its type", async () => {
    const bytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x00, 0xff]);
    const parts = new ReadableStream({
      start(stream) {
        stream.enqueue(bytes.slice(0, 2));
        stream.enqueue(bytes.slice(2));
        stream.close();
      },
    });

    const photo = await fetchPhoto(41, "p1", never, () => Promise.resolve(image(parts)));

    expect(photo.type).toBe("image/png");
    expect(new Uint8Array(await photo.arrayBuffer())).toEqual(bytes);
  });

  it.each([
    ["a missing photo", new Response("{}", { status: 404 }), 404],
    [
      "an image sent with an error",
      new Response("x", { status: 502, headers: { "Content-Type": "image/png" } }),
      502,
    ],
    ["an answer with no type", new Response(new Uint8Array([1])), 0],
    ["an empty image", image(null), 0],
  ])("fails on %s", async (_what, response, status) => {
    const failure = fetchPhoto(41, "p1", never, () => Promise.resolve(response));

    await expect(failure).rejects.toBeInstanceOf(ApiError);
    await expect(failure).rejects.toMatchObject({ status });
  });

  it("gives up when the server never answers, even if the abort is ignored", async () => {
    vi.useFakeTimers();
    let signal: AbortSignal | null | undefined;
    const failure = fetchPhoto(41, "p1", never, (_url, init) => {
      signal = init?.signal;
      return new Promise(() => {});
    });
    const failed = expect(failure).rejects.toMatchObject({ status: 0 });

    await vi.advanceTimersByTimeAsync(API_TIMEOUT_MS);

    await failed;
    expect(signal?.aborted).toBe(true);
  });

  it("waits for a slow photo while it keeps arriving, and gives up once it stops", async () => {
    vi.useFakeTimers();
    let stream!: ReadableStreamDefaultController;
    const slow = new ReadableStream({ start: (controller) => void (stream = controller) });
    let state = "waiting";
    fetchPhoto(41, "p1", never, () => Promise.resolve(image(slow))).then(
      () => (state = "done"),
      () => (state = "failed"),
    );

    for (let part = 0; part < 3; part += 1) {
      await vi.advanceTimersByTimeAsync(API_TIMEOUT_MS - 1000);
      stream.enqueue(new Uint8Array([part]));
    }
    await vi.advanceTimersByTimeAsync(API_TIMEOUT_MS - 1000);
    expect(state).toBe("waiting");

    await vi.advanceTimersByTimeAsync(1000);
    expect(state).toBe("failed");
  });
});
