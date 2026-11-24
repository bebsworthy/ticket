// The work streams (TCK-0138) — `GET /api/streams`, the `ticket stream
// --json` data: streams with their computed state, the waves, the
// todo tickets in no stream. The web UI is read-only: streams are written on
// the CLI (`ticket stream set`).

import { request } from "./envelope.ts";
import type { StreamsData } from "./types.ts";

export function streamsGet(): Promise<StreamsData> {
  return request<StreamsData>("GET", "/api/streams");
}
