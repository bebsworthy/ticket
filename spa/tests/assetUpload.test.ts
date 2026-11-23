// The asset upload queue (TCK-sf0w, lib/assetUpload.svelte.ts) over a
// scripted XHR: one file at a time with progress, cancel, the failures that
// send nothing, retry, the name clash's three answers, and a replace's
// If-Match with its 412. Plus the names: what a paste is called and what
// the server would store.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AssetRow } from "../src/api/types.ts";
import {
  clipboardName,
  dedupedName,
  resetUploads,
  sanitizeAssetName,
  splitName,
  UPLOAD_LIMIT,
  UploadQueue,
  uploadQueue,
} from "../src/lib/assetUpload.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { fakeXhr, type FakeXhr } from "./fakeXhr.ts";
import { ok } from "./helpers.ts";

const ID = "ASU-0001";
const SHA = "ab".repeat(32);
const NEWER = "cd".repeat(32);

function asset(filename: string, overrides: Partial<AssetRow> = {}): AssetRow {
  return {
    id: "a-000001",
    ticket: ID,
    filename,
    mime: "image/png",
    kind: "image",
    size: 3,
    sha256: SHA,
    caption: null,
    reference: `![${filename}](assets/${filename})`,
    version: 1,
    former_names: [],
    created_at: "2026-11-20T00:00:00Z",
    updated_at: "2026-11-20T00:00:00Z",
    deleted_at: null,
    ...overrides,
  };
}

const file = (name: string, text = "abc", type = "image/png"): File => new File([text], name, { type });
/** A file that says it is `size` bytes. */
function sized(name: string, size: number): File {
  const big = file(name);
  Object.defineProperty(big, "size", { value: size });
  return big;
}

let sent: FakeXhr[];
let queue: UploadQueue;
const landed = (row: AssetRow) => ({ asset: row, path: `assets/${row.filename}`, reference: row.reference });
/** Let the queue's own awaits run. */
const turn = (): Promise<void> => new Promise((done) => setTimeout(done));

beforeEach(() => {
  resetQueries();
  resetUploads();
  sent = fakeXhr();
  vi.stubGlobal("fetch", vi.fn(async () => ok({})));
  queue = uploadQueue("ASU", ID);
});
afterEach(() => {
  vi.unstubAllGlobals();
});

describe("uploads", () => {
  it("POSTs the raw bytes, reports progress, resolves with the asset and drops the row", async () => {
    const item = queue.add(file("my shot.png", "hello"));
    expect(sent).toHaveLength(1);
    expect(sent[0]!.method).toBe("POST");
    expect(sent[0]!.url).toBe(`/api/projects/ASU/tasks/${ID}/assets?filename=my+shot.png`);
    expect(sent[0]!.body).toBe(item.file);
    expect(sent[0]!.headers).toEqual({});
    expect(item.status).toBe("uploading");
    sent[0]!.progress(2);
    expect(item.loaded).toBe(2);
    sent[0]!.ok(landed(asset("my shot.png")));
    await expect(item.result).resolves.toMatchObject({ id: "a-000001", reference: "![my shot.png](assets/my shot.png)" });
    expect(item.loaded).toBe(5);
    await vi.waitFor(() => expect(queue.items).toEqual([]));
  });

  it("sends one file at a time, in order", async () => {
    const [first, second] = [queue.add(file("a.png")), queue.add(file("b.png"))];
    await turn();
    expect(sent).toHaveLength(1);
    expect(second.status).toBe("queued");
    sent[0]!.ok(landed(asset("a.png")));
    await first.result;
    await vi.waitFor(() => expect(sent).toHaveLength(2));
    expect(sent[1]!.url).toContain("filename=b.png");
  });

  it("a 409 that committed (drift elsewhere) is a success", async () => {
    const item = queue.add(file("a.png"));
    sent[0]!.respond(409, { ok: true, data: landed(asset("a.png")), error: { code: "drift", message: "drift", details: null } });
    await expect(item.result).resolves.toMatchObject({ filename: "a.png" });
  });

  it("cancel aborts the request and the next file goes", async () => {
    const item = queue.add(file("a.png"));
    queue.add(file("b.png"));
    queue.dismiss(item);
    expect(sent[0]!.aborted).toBe(true);
    await expect(item.result).rejects.toMatchObject({ name: "AbortError" });
    expect(queue.items.map((row) => row.name)).toEqual(["b.png"]);
    await vi.waitFor(() => expect(sent).toHaveLength(2));
  });

  it("a queued file that is cancelled is never sent", async () => {
    const first = queue.add(file("a.png"));
    const second = queue.add(file("b.png"));
    queue.dismiss(second);
    sent[0]!.ok(landed(asset("a.png")));
    await first.result;
    await turn();
    expect(sent).toHaveLength(1);
  });

  it("an oversize or empty file errors without a request and cannot be retried", async () => {
    const big = queue.add(sized("big.mov", UPLOAD_LIMIT + 1));
    const empty = queue.add(sized("empty.txt", 0));
    expect(big.status).toBe("error");
    expect(big.error).toBe("Too large: 16.0 MiB — the limit is 16 MiB per file. Nothing was uploaded.");
    expect(empty.error).toBe("Empty file. Nothing was uploaded.");
    expect(big.retryable).toBe(false);
    queue.retry(big);
    await turn();
    expect(sent).toEqual([]);
    await expect(big.result).rejects.toThrow("Too large");
    const exact = queue.add(sized("exact.bin", UPLOAD_LIMIT));
    expect(exact.status).toBe("uploading");
  });

  it("a server error keeps the row with its message; Retry sends it again, Dismiss drops it", async () => {
    const item = queue.add(file("a.png"));
    sent[0]!.refuse(422, "invalid", "the ticket is deleted");
    await expect(item.result).rejects.toThrow("the ticket is deleted");
    expect([item.status, item.error, item.retryable]).toEqual(["error", "the ticket is deleted", true]);
    queue.retry(item);
    await vi.waitFor(() => expect(sent).toHaveLength(2));
    expect(item.error).toBeNull();
    sent[1]!.fail();
    await vi.waitFor(() => expect(item.error).toContain("cannot reach the ticket server"));
    queue.dismiss(item);
    expect(queue.items).toEqual([]);
  });

  it("an answer that is no envelope is an error, not a crash", async () => {
    const item = queue.add(file("a.png"));
    sent[0]!.status = 502;
    sent[0]!.responseText = "<html>bad gateway</html>";
    sent[0]!.onload!();
    await expect(item.result).rejects.toThrow("unexpected response (502)");
  });
});

describe("a name a live asset has", () => {
  const live = [asset("shot.png", { version: 2 }), asset("shot-2.png", { id: "a-000002" })];

  it("asks first: nothing is sent, the free name is offered", async () => {
    const item = queue.add(file("shot.png"), { live });
    await turn();
    expect(sent).toEqual([]);
    expect(item.status).toBe("clash");
    expect(item.clash).toEqual({ row: live[0], keepName: "shot-3.png" });
    expect(queue.add(file("other.png"), { live }).status).toBe("uploading");
  });

  it("Replace PUTs over the version that was asked about", async () => {
    const item = queue.add(file("shot.png"), { live });
    queue.resolveClash(item, "replace");
    expect([sent[0]!.method, sent[0]!.url]).toEqual(["PUT", `/api/projects/ASU/tasks/${ID}/assets/a-000001`]);
    expect(sent[0]!.headers).toEqual({ "If-Match": `"${SHA}"` });
  });

  it("Keep both POSTs the name (the server numbers it)", () => {
    const item = queue.add(file("shot.png"), { live });
    queue.resolveClash(item, "keep");
    expect([sent[0]!.method, sent[0]!.url]).toEqual(["POST", `/api/projects/ASU/tasks/${ID}/assets?filename=shot.png`]);
  });

  it("Skip sends nothing and settles the promise", async () => {
    const item = queue.add(file("shot.png"), { live });
    queue.resolveClash(item, "skip");
    await expect(item.result).rejects.toMatchObject({ name: "AbortError" });
    expect(queue.items).toEqual([]);
    expect(sent).toEqual([]);
  });

  it("compares the name the server would store", () => {
    expect(queue.add(file(".shot.png"), { live }).status).toBe("clash");
    expect(queue.add(file("x.png"), { live, name: "shot.png" }).status).toBe("clash");
    // Without `live` (an editor's paste) nothing is asked.
    expect(queue.add(file("shot.png")).status).not.toBe("clash");
  });
});

describe("replace", () => {
  const current = asset("shot.png", { version: 3 });

  it("PUTs under the asset's name, whatever the file is called", async () => {
    const item = queue.add(file("IMG_0001.png"), { replaces: current });
    expect(item.name).toBe("shot.png");
    expect(sent[0]!.headers["If-Match"]).toBe(`"${SHA}"`);
    sent[0]!.ok({ asset: { ...current, version: 4, sha256: NEWER }, previous: {}, reference: "" });
    await expect(item.result).resolves.toMatchObject({ version: 4 });
  });

  it("a 412 replaces nothing until Replace anyway, which sends the current sha256", async () => {
    const item = queue.add(file("shot.png"), { replaces: current });
    sent[0]!.refuse(412, "conflict", "shot.png changed", { current_sha256: NEWER });
    await expect(item.result).rejects.toMatchObject({ status: 412 });
    expect([item.status, item.stale, item.error]).toEqual(["error", NEWER, "Changed since you opened it. Nothing was replaced."]);
    expect(sent).toHaveLength(1);
    queue.replaceAnyway(item);
    await vi.waitFor(() => expect(sent).toHaveLength(2));
    expect(sent[1]!.headers["If-Match"]).toBe(`"${NEWER}"`);
    expect(item.stale).toBeNull();
  });
});

describe("queues", () => {
  it("one per project and ticket: a new panel of the ticket finds the upload in flight", () => {
    queue.add(file("a.png"));
    expect(uploadQueue("ASU", ID).items).toHaveLength(1);
    expect(uploadQueue("ASU", "ASU-0002").items).toEqual([]);
    expect(uploadQueue("OTH", ID).items).toEqual([]);
  });
});

describe("names", () => {
  it("a screenshot is named by the minute; a copied file keeps its name", () => {
    const now = new Date(2026, 10, 23, 9, 5);
    expect(clipboardName(file("image.png"), now)).toEqual({ name: "pasted-2026-11-23-09-05.png", generated: true });
    expect(clipboardName(file("", "x", "image/jpeg"), now).name).toBe("pasted-2026-11-23-09-05.jpg");
    expect(clipboardName(file("", "x", ""), now).name).toBe("pasted-2026-11-23-09-05.bin");
    expect(clipboardName(file("notes.md", "x", "text/markdown"), now)).toEqual({ name: "notes.md", generated: false });
  });

  it("mirrors the server's sanitizer and dedupe", () => {
    expect(sanitizeAssetName("C:\\tmp\\..a b\u0007.png.")).toBe("a b.png");
    expect(splitName("a.tar.gz")).toEqual({ stem: "a.tar", ext: ".gz" });
    expect(splitName(".env")).toEqual({ stem: ".env", ext: "" });
    expect(dedupedName("Makefile", [asset("Makefile-2")])).toBe("Makefile-3");
  });
});
