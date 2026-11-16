// Fetching an asset's text (TCK-97s7) for the viewer's text-backed
// previews (and TCK-sf0w's text editor): a streamed read that stops at a
// byte limit, so a 16 MiB log transfers about as much as it shows.
//
// - No Referer (`referrerPolicy: "no-referrer"`); `signal` aborts.
// - The byte route sends `Cache-Control: no-store`, so every open
//   refetches — acceptable at these limits.
// - UTF-8 only. A NUL byte in the first 8 KiB, or more than 1% U+FFFD in
//   the decoded text, means binary: the caller shows the file card.

/** text and json: the first 1 MiB is fetched and shown. */
export const TEXT_LIMIT = 1024 * 1024;
/** json pretty-prints only when the whole file fits this. */
export const JSON_PRETTY_LIMIT = 1024 * 1024;
/** markdown renders up to this size; a larger file shows as text. */
export const MARKDOWN_LIMIT = 512 * 1024;
/** mermaid's own `maxTextSize`: a longer source shows as source + warning. */
export const MERMAID_MAX_CHARS = 50_000;
/** Bytes fetched for a mermaid source (a char is at most 4 UTF-8 bytes). */
export const MERMAID_FETCH_LIMIT = MERMAID_MAX_CHARS * 4;
/** The binary sniff window. */
export const BINARY_SNIFF_BYTES = 8 * 1024;

export interface AssetText {
  /** The decoded text ("" when `binary`). */
  text: string;
  /** More bytes existed past `limit` (the stream was cancelled). */
  truncated: boolean;
  /** The bytes are not UTF-8 text. */
  binary: boolean;
}

/** The human limit text ("1 MiB", "512 KiB"). */
export function limitLabel(bytes: number): string {
  return bytes % (1024 * 1024) === 0 ? `${bytes / (1024 * 1024)} MiB` : `${Math.round(bytes / 1024)} KiB`;
}

function looksBinary(head: Uint8Array, text: string): boolean {
  const window = head.subarray(0, BINARY_SNIFF_BYTES);
  if (window.includes(0)) return true;
  if (text.length === 0) return false;
  let replaced = 0;
  for (const char of text) if (char === "�") replaced += 1;
  return replaced / text.length > 0.01;
}

function concat(chunks: Uint8Array[], total: number): Uint8Array {
  const out = new Uint8Array(total);
  let at = 0;
  for (const chunk of chunks) {
    out.set(chunk, at);
    at += chunk.length;
  }
  return out;
}

/**
 * Fetch at most `limit` bytes of `url` as UTF-8 text. Rejects on a
 * non-2xx answer, a network failure or an abort (the `AbortError`).
 */
export async function fetchAssetText(url: string, limit: number, signal?: AbortSignal): Promise<AssetText> {
  const response = await fetch(url, { referrerPolicy: "no-referrer", signal });
  if (!response.ok) throw new Error(`asset fetch failed (${response.status})`);
  const chunks: Uint8Array[] = [];
  let total = 0;
  let truncated = false;
  const reader = response.body?.getReader();
  if (reader === undefined) {
    const all = new Uint8Array(await response.arrayBuffer());
    truncated = all.length > limit;
    chunks.push(truncated ? all.subarray(0, limit) : all);
    total = Math.min(all.length, limit);
  } else {
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (total + value.length > limit) {
          chunks.push(value.subarray(0, limit - total));
          total = limit;
          truncated = true;
          break;
        }
        chunks.push(value);
        total += value.length;
      }
    } finally {
      // Stop the transfer (a no-op once the stream is done).
      if (truncated || signal?.aborted) void reader.cancel().catch(() => undefined);
    }
  }
  const bytes = concat(chunks, total);
  // `stream: true` on a cut: a multi-byte character split at the limit is
  // held back, not turned into U+FFFD.
  const text = new TextDecoder("utf-8").decode(bytes, { stream: truncated });
  if (looksBinary(bytes, text)) return { text: "", truncated, binary: true };
  return { text, truncated, binary: false };
}
