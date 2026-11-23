// The asset upload queue (TCK-sf0w): one per project + ticket, at module
// level, so an upload outlives the panel that started it (a route change, a
// closed peek drawer) and an editor can enqueue into the same one
// (TCK-xfx1). Files go one at a time, by XHR (`api/assets.ts`), each with
// its own progress, cancel and error row; `add` returns the row it became.
//
// - Nothing is sent for an empty file or one over the server's 16 MiB cap.
// - A name a live asset has asks first (`clash`): a new version of that
//   asset, a second file, or neither.
// - A replace carries the sha256 it replaces; a 412 leaves the row `stale`
//   until `replaceAnyway` or `dismiss`.
// - `add`'s promise settles once: with the asset, or rejects at the first
//   failure (the row stays for a retry), a cancel or a skip.

import { assetReplace, assetUpload, staleAssetSha } from "../api/assets.ts";
import { ApiError } from "../api/envelope.ts";
import type { AssetRow } from "../api/types.ts";
import { invalidate, projectKey } from "../state/queries.svelte.ts";
import { humanSize } from "./assetKind.ts";

/** The server's per-file cap (the Rust `ASSET_MAX_BYTES`). */
export const UPLOAD_LIMIT = 16 * 1024 * 1024;

/** The bytes replace this version of a live asset. */
export interface ReplaceTarget {
  aid: string;
  sha256: string;
  version: number;
}

export class UploadItem {
  loaded = $state(0);
  status = $state<"clash" | "queued" | "uploading" | "done" | "error">("queued");
  error = $state<string | null>(null);
  /** Sending it again can work (not for a file the cap refuses). */
  retryable = $state(true);
  /** A replace the server refused (412): the sha256 that is current now. */
  stale = $state<string | null>(null);
  replaces = $state<ReplaceTarget | null>(null);
  /** The live asset that has this file's name, until the human chooses. */
  clash = $state.raw<{ row: AssetRow; keepName: string } | null>(null);
  /** The uploaded asset. */
  asset = $state.raw<AssetRow | null>(null);
  readonly abort = new AbortController();
  readonly result: Promise<AssetRow>;
  settle!: { resolve: (row: AssetRow) => void; reject: (cause: unknown) => void };

  constructor(
    readonly key: number,
    readonly file: File,
    /** The name it is stored under (a replace keeps the asset's). */
    readonly name: string,
  ) {
    this.result = new Promise((resolve, reject) => (this.settle = { resolve, reject }));
    // A caller that only watches the row leaves the rejection unhandled.
    this.result.catch(() => undefined);
  }
}

export interface AddOptions {
  /** Store the file under this name instead of its own. */
  name?: string;
  /** Ask when one of these has the name; without it the server adds `-2`. */
  live?: readonly AssetRow[];
  /** Replace this asset's bytes. */
  replaces?: AssetRow;
}

let seq = 0;

export class UploadQueue {
  items = $state.raw<UploadItem[]>([]);
  #running = false;

  constructor(
    readonly ticket: string,
    readonly code: string | null,
  ) {}

  add(file: File, { name, live = [], replaces }: AddOptions = {}): UploadItem {
    const item = new UploadItem(++seq, file, replaces?.filename ?? name ?? file.name);
    const taken = sanitizeAssetName(item.name);
    const row = replaces ? undefined : live.find((asset) => asset.filename === taken);
    if (replaces) item.replaces = targetOf(replaces);
    if (file.size > UPLOAD_LIMIT) {
      this.#fail(
        item,
        `Too large: ${humanSize(file.size)} — the limit is ${UPLOAD_LIMIT / 1024 / 1024} MiB per file. Nothing was uploaded.`,
        false,
      );
    } else if (file.size === 0) {
      this.#fail(item, "Empty file. Nothing was uploaded.", false);
    } else if (row) {
      item.clash = { row, keepName: dedupedName(taken, live) };
      item.status = "clash";
    }
    this.items = [...this.items, item];
    void this.#run();
    return item;
  }

  /** Answer a name clash. */
  resolveClash(item: UploadItem, choice: "replace" | "keep" | "skip"): void {
    if (item.status !== "clash" || item.clash === null) return;
    if (choice === "skip") {
      this.dismiss(item);
      return;
    }
    if (choice === "replace") item.replaces = targetOf(item.clash.row);
    item.clash = null;
    item.status = "queued";
    void this.#run();
  }

  /** Drop the row; an upload in flight is aborted. */
  dismiss(item: UploadItem): void {
    item.abort.abort();
    item.settle.reject(new DOMException("the upload was cancelled", "AbortError"));
    this.items = this.items.filter((row) => row !== item);
  }

  retry(item: UploadItem): void {
    if (item.status !== "error" || !item.retryable) return;
    item.error = null;
    item.loaded = 0;
    item.status = "queued";
    void this.#run();
  }

  /** Re-send a refused replace over the version that is current now. */
  replaceAnyway(item: UploadItem): void {
    if (item.stale === null || item.replaces === null) return;
    item.replaces = { ...item.replaces, sha256: item.stale };
    item.stale = null;
    this.retry(item);
  }

  async #run(): Promise<void> {
    if (this.#running) return;
    this.#running = true;
    try {
      for (;;) {
        const next = this.items.find((item) => item.status === "queued");
        if (next === undefined) return;
        await this.#send(next);
      }
    } finally {
      this.#running = false;
    }
  }

  async #send(item: UploadItem): Promise<void> {
    item.status = "uploading";
    const options = {
      code: this.code,
      signal: item.abort.signal,
      onProgress: (loaded: number) => (item.loaded = loaded),
    };
    try {
      const { asset } = item.replaces
        ? await assetReplace(this.ticket, item.replaces.aid, item.file, item.replaces.sha256, options)
        : await assetUpload(this.ticket, item.file, item.name, options);
      item.asset = asset;
      item.loaded = item.file.size;
      item.status = "done";
      item.settle.resolve(asset);
    } catch (cause) {
      if (item.abort.signal.aborted) {
        // The server may have taken the bytes before the abort reached it.
        void invalidate(`/api/tasks/${this.ticket}`);
        return;
      }
      item.stale = staleAssetSha(cause);
      this.#fail(
        item,
        item.stale !== null
          ? "Changed since you opened it. Nothing was replaced."
          : cause instanceof ApiError
            ? cause.message
            : `upload failed: ${String(cause)}`,
      );
      item.settle.reject(cause);
      return;
    }
    // The done row stands in until the refetch brings the asset's own.
    void invalidate(`/api/tasks/${this.ticket}`).finally(() => {
      this.items = this.items.filter((row) => row !== item);
    });
  }

  #fail(item: UploadItem, message: string, retryable = true): void {
    item.error = message;
    item.retryable = retryable;
    item.status = "error";
    if (!retryable) item.settle.reject(new Error(message));
  }
}

const targetOf = (row: AssetRow): ReplaceTarget => ({ aid: row.id, sha256: row.sha256, version: row.version });

const queues = new Map<string, UploadQueue>();

/** The queue of `ticket` in project `code`. */
export function uploadQueue(code: string | null, ticket: string): UploadQueue {
  const key = projectKey(code, ticket);
  let queue = queues.get(key);
  if (queue === undefined) queues.set(key, (queue = new UploadQueue(ticket, code)));
  return queue;
}

/** Test hook: drop every queue. */
export function resetUploads(): void {
  queues.clear();
}

/** The stored name of an upload called `raw` (the Rust
 * `sanitize_asset_filename`, minus its 80-byte cut). */
export function sanitizeAssetName(raw: string): string {
  const base = raw.split(/[/\\]/).pop() ?? raw;
  return base.replace(/\p{Cc}/gu, "").trim().replace(/^\.+/, "").replace(/\.+$/, "").trim();
}

/** `shot.png` → `shot-2.png`, counting up past `live` names (the Rust
 * `dedupe_asset_filename`). */
export function dedupedName(name: string, live: readonly AssetRow[]): string {
  const { stem, ext } = splitName(name);
  for (let n = 2; ; n += 1) {
    const candidate = `${stem}-${n}${ext}`;
    if (!live.some((row) => row.filename === candidate)) return candidate;
  }
}

/** `a.tar.gz` → `{stem: "a.tar", ext: ".gz"}` (no extension: all stem). */
export function splitName(name: string): { stem: string; ext: string } {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? { stem: name.slice(0, dot), ext: name.slice(dot) } : { stem: name, ext: "" };
}

const CLIPBOARD_EXT: Record<string, string> = {
  "image/jpeg": "jpg",
  "image/svg+xml": "svg",
  "text/plain": "txt",
  "text/markdown": "md",
};

/** The name a pasted file is stored under, and whether it was made up: a
 * screenshot has none (or the browser's `image.png`). */
export function clipboardName(file: File, now: Date = new Date()): { name: string; generated: boolean } {
  if (file.name !== "" && !/^image\.[a-z]+$/i.test(file.name)) return { name: file.name, generated: false };
  const pad = (n: number): string => String(n).padStart(2, "0");
  const stamp = [now.getFullYear(), now.getMonth() + 1, now.getDate(), now.getHours(), now.getMinutes()].map(pad).join("-");
  const ext = CLIPBOARD_EXT[file.type] ?? /^[a-z]+\/([a-z0-9]+)$/.exec(file.type)?.[1] ?? "bin";
  return { name: `pasted-${stamp}.${ext}`, generated: true };
}
