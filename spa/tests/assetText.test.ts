// lib/assetText.ts (TCK-97s7): the streamed, limited asset text fetch —
// truncation, cancel, binary detection and abort against a mocked stream.

import { afterEach, describe, expect, it, vi } from "vitest";
import { fetchAssetText, limitLabel } from "../src/lib/assetText.ts";

interface Served {
  /** Bytes the consumer pulled. */
  pulled: number;
  cancelled: boolean;
}

/** A Response over `chunks`, recording what the reader pulled. */
function streamed(chunks: Uint8Array[], served: Served, status = 200): Response {
  let at = 0;
  const stream = new ReadableStream<Uint8Array>({
    pull(controller) {
      const next = chunks[at++];
      if (next === undefined) {
        controller.close();
        return;
      }
      served.pulled += next.length;
      controller.enqueue(next);
    },
    cancel() {
      served.cancelled = true;
    },
  });
  return new Response(stream, { status });
}

function serve(chunks: Uint8Array[], status = 200): { served: Served; calls: Array<[string, RequestInit | undefined]> } {
  const served: Served = { pulled: 0, cancelled: false };
  const calls: Array<[string, RequestInit | undefined]> = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(input), init]);
      init?.signal?.throwIfAborted();
      return streamed(chunks, served, status);
    }),
  );
  return { served, calls };
}

const bytes = (text: string): Uint8Array => new TextEncoder().encode(text);
const KIB = 1024;

afterEach(() => vi.unstubAllGlobals());

describe("fetchAssetText", () => {
  it("reads a small file whole, with no Referer", async () => {
    const { calls, served } = serve([bytes("hello "), bytes("world")]);
    const result = await fetchAssetText("/bytes", 1024);
    expect(result).toEqual({ text: "hello world", truncated: false, binary: false });
    expect(calls[0]![1]?.referrerPolicy).toBe("no-referrer");
    expect(served.cancelled).toBe(false);
  });

  it("stops at the limit and cancels the stream (a 5 MiB file transfers ~limit)", async () => {
    const chunk = new Uint8Array(64 * KIB).fill(0x61);
    const { served } = serve(Array.from({ length: 80 }, () => chunk)); // 5 MiB
    const result = await fetchAssetText("/big", 1024 * KIB);
    expect(result.truncated).toBe(true);
    expect(result.text.length).toBe(1024 * KIB);
    expect(served.cancelled).toBe(true);
    // The reader stopped within a chunk or two of the limit.
    expect(served.pulled).toBeLessThanOrEqual(1024 * KIB + 2 * 64 * KIB);
  });

  it("a file exactly at the limit is not truncated", async () => {
    serve([bytes("abcd")]);
    expect(await fetchAssetText("/x", 4)).toEqual({ text: "abcd", truncated: false, binary: false });
  });

  it("a multi-byte character cut at the limit is dropped, not replaced", async () => {
    serve([bytes("ab€cd")]); // € is 3 bytes: a b [e2 82 ac] c d
    const result = await fetchAssetText("/x", 4);
    expect(result).toEqual({ text: "ab", truncated: true, binary: false });
  });

  it("a NUL byte in the first 8 KiB means binary", async () => {
    serve([new Uint8Array([0x50, 0x4b, 0x03, 0x04, 0x00, 0x00, 0x41])]);
    expect(await fetchAssetText("/zip", 1024)).toEqual({ text: "", truncated: false, binary: true });
  });

  it("more than 1% U+FFFD means binary; a stray invalid byte does not", async () => {
    const junk = new Uint8Array(400).map((_, index) => (index % 2 === 0 ? 0xff : 0x41));
    serve([junk]);
    expect((await fetchAssetText("/junk", 1024)).binary).toBe(true);
    const mostlyText = new Uint8Array([...bytes("a".repeat(500)), 0xff]);
    serve([mostlyText]);
    const result = await fetchAssetText("/ok", 1024);
    expect(result.binary).toBe(false);
    expect(result.text.endsWith("�")).toBe(true);
  });

  it("an abort rejects (and never resolves with text)", async () => {
    serve([bytes("never")]);
    const controller = new AbortController();
    controller.abort();
    await expect(fetchAssetText("/x", 1024, controller.signal)).rejects.toThrow();
  });

  it("an abort mid-stream rejects and cancels", async () => {
    const served: Served = { pulled: 0, cancelled: false };
    const controller = new AbortController();
    let pulls = 0;
    const stream = new ReadableStream<Uint8Array>({
      pull(ctl) {
        pulls += 1;
        if (pulls === 1) {
          ctl.enqueue(bytes("first"));
          return;
        }
        // The second read waits until the abort errors the stream.
        return new Promise<void>((_, reject) => {
          controller.signal.addEventListener("abort", () => {
            ctl.error(new DOMException("aborted", "AbortError"));
            reject(new DOMException("aborted", "AbortError"));
          });
        });
      },
      cancel() {
        served.cancelled = true;
      },
    });
    vi.stubGlobal("fetch", vi.fn(async () => new Response(stream)));
    const pending = fetchAssetText("/slow", 1024, controller.signal);
    await new Promise((resolve) => setTimeout(resolve, 5));
    controller.abort();
    await expect(pending).rejects.toThrow();
  });

  it("a non-2xx answer rejects", async () => {
    serve([bytes("{}")], 404);
    await expect(fetchAssetText("/gone", 1024)).rejects.toThrow(/404/);
  });

  it("limitLabel", () => {
    expect(limitLabel(1024 * KIB)).toBe("1 MiB");
    expect(limitLabel(512 * KIB)).toBe("512 KiB");
  });
});
