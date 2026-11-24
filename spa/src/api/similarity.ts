// Similarity (TCK-1qaa): tickets close to a typed text, and the index and
// model behind it.

import { request, withQuery } from "./envelope.ts";
import type { SimilarReason } from "./types.ts";

export interface MeaningRow {
  id: string;
  title: string;
  status: string;
}

/** `GET /api/similar`: `engine: "embeddings"` ranks by meaning; `"fts"` is
 * tickets holding any of the words, and `reason` says why. */
export interface MeaningData {
  engine: "fts" | "embeddings";
  reason: SimilarReason | null;
  rows: MeaningRow[];
}

export function similarSearch(q: string, limit: number): Promise<MeaningData> {
  return request("GET", withQuery("/api/similar", { q, limit }));
}

export interface IndexJob {
  state: "idle" | "queued" | "downloading" | "indexing" | "failed";
  done: number;
  total: number;
  error: string | null;
}

/** `GET /api/index`. A build without the engine has only nulls. */
export interface IndexState {
  available: boolean;
  /** The server keeps the index fresh on its own. */
  automatic: boolean;
  model: { name: string; size: number; present: boolean } | null;
  tickets: { live: number; stale: number } | null;
  job: IndexJob | null;
}

export function indexState(): Promise<IndexState> {
  return request("GET", "/api/index");
}

/** Download the model if it is missing and build this project's index. */
export function indexBuild(): Promise<IndexState> {
  return request("POST", "/api/index");
}
