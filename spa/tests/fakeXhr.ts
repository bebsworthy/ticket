// A scripted XMLHttpRequest (TCK-sf0w): the raw-body asset sends use it for
// its upload progress. `fakeXhr()` stubs the global and lists every request
// opened; a test answers them by hand.

import { vi } from "vitest";

export class FakeXhr {
  method = "";
  url = "";
  headers: Record<string, string> = {};
  body: Blob | null = null;
  sent = false;
  aborted = false;
  status = 0;
  responseText = "";
  upload: { onprogress: ((event: { loaded: number; total: number }) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;
  onloadend: (() => void) | null = null;

  open(method: string, url: string): void {
    this.method = method;
    this.url = url;
  }
  setRequestHeader(name: string, value: string): void {
    this.headers[name] = value;
  }
  send(body: Blob): void {
    this.body = body;
    this.sent = true;
  }
  abort(): void {
    this.aborted = true;
    this.onabort?.();
    this.onloadend?.();
  }

  progress(loaded: number): void {
    this.upload.onprogress?.({ loaded, total: this.body?.size ?? 0 });
  }
  respond(status: number, envelope: unknown): void {
    this.status = status;
    this.responseText = JSON.stringify(envelope);
    this.onload?.();
    this.onloadend?.();
  }
  ok(data: unknown): void {
    this.respond(200, { ok: true, data });
  }
  refuse(status: number, code: string, message: string, details: unknown = null): void {
    this.respond(status, { ok: false, error: { code, message, details } });
  }
  fail(): void {
    this.onerror?.();
    this.onloadend?.();
  }
}

/** Stub `XMLHttpRequest` (undo with `vi.unstubAllGlobals()`). */
export function fakeXhr(): FakeXhr[] {
  const requests: FakeXhr[] = [];
  vi.stubGlobal(
    "XMLHttpRequest",
    class extends FakeXhr {
      constructor() {
        super();
        requests.push(this);
      }
    },
  );
  return requests;
}
