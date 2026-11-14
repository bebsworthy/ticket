// The parallel work plan (TCK-0138) — `GET /api/plan`, the `ticket plan
// --json` data: streams with their computed state, the waves, the
// unplanned todo tickets. The web UI is read-only: plans are written on
// the CLI (`ticket plan set`).

import { request } from "./envelope.ts";
import type { PlanData } from "./types.ts";

export function planGet(): Promise<PlanData> {
  return request<PlanData>("GET", "/api/plan");
}
