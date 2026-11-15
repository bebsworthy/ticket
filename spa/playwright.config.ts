// Playwright smoke (spec "Acceptance plumbing") against the REAL server:
// `ticket serve` serving the BUILT dist (crates/ticket/spa/dist). The
// binary must exist first (`cargo build`); the SPA must be built
// (`npm run build`). The shared server is HERMETIC (TCK-mrnc): config
// load builds a throwaway world — HOME, registry and models dir in a temp
// folder, KITE seeded by scripts/dev-world.sh (the `just dev` fixture) —
// and serves it, so a plain `npx playwright test` never reads the real
// ~/.config/ticket or the repo's dogfood project, locally or in CI. Specs
// that mutate spawn their own servers on their own temp projects
// (`useProject`, e2e/fixture.ts — port 0, the same scrubbed env).

import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { defineConfig, devices } from "@playwright/test";
import { BIN, REPO_ROOT, SPA_DIR, hermeticEnv } from "./e2e/fixture.ts";

const port = Number(process.env.TICKET_E2E_PORT ?? 7879);

if (!existsSync(BIN)) {
  // Fail loudly at config load, not as a confusing webServer timeout.
  throw new Error(`e2e needs the binary — run \`cargo build\` first (expected ${BIN})`);
}
if (SPA_DIR && !existsSync(join(SPA_DIR, "index.html"))) {
  throw new Error(`e2e needs the built SPA — run \`npm run build\` first (expected ${SPA_DIR})`);
}

// One world per run: the config is re-evaluated in every worker, which
// inherits the runner's env — so only the first evaluation builds it.
if (!process.env.TICKET_E2E_WORLD) {
  const world = mkdtempSync(join(tmpdir(), "ticket-e2e-world-"));
  execFileSync("bash", [join(REPO_ROOT, "scripts", "dev-world.sh"), "seed", world], {
    env: hermeticEnv(world, { TICKET_BIN: BIN }),
    stdio: ["ignore", "ignore", "inherit"],
  });
  process.env.TICKET_E2E_WORLD = world;
  process.on("exit", () => rmSync(world, { recursive: true, force: true }));
}
const world = process.env.TICKET_E2E_WORLD!;
// The scrubbed env goes to the server ONLY (e2e/fixture.ts `hermeticEnv`:
// no inherited TICKET_* key, HOME / registry / models inside the world):
// the runner keeps the real HOME so Playwright still finds its browsers.
const serverEnv = hermeticEnv(world) as Record<string, string>;

export default defineConfig({
  testDir: "./e2e",
  timeout: 30_000,
  fullyParallel: false, // one server, one project — no parallel value here
  // CI retries once so a flake is REPORTED with its trace — and then fails
  // the run (failOnFlakyTests) instead of passing silently.
  retries: process.env.CI ? 1 : 0,
  failOnFlakyTests: !!process.env.CI,
  reporter: [["list"]],
  use: {
    baseURL: `http://127.0.0.1:${port}`,
  },
  // TCK-0078: two projects. The desktop leg is the historical suite with
  // unchanged defaults; the mobile leg runs ONLY mobile.spec.ts under
  // iPhone-class emulation (touch, 390×844, coarse pointer — the emulation
  // is what turns the coarse-pointer CSS gates on). The mobile spec spawns
  // its own hermetic fixture server (`useProject`), so neither
  // project ever sees a spec written for the other.
  projects: [
    { name: "desktop", testIgnore: /mobile\.spec\.ts/ },
    {
      name: "mobile",
      testMatch: /mobile\.spec\.ts/,
      // Chromium with the iPhone descriptor: the device's default browser
      // is webkit (not installed locally or in CI) — the engine doesn't
      // matter for these assertions, the touch/coarse emulation does.
      use: { ...devices["iPhone 13"], browserName: "chromium" },
    },
  ],
  webServer: {
    command: `"${BIN}" serve --port ${port} --no-open`,
    url: `http://127.0.0.1:${port}/api/health`,
    cwd: join(world, "kite"),
    timeout: 60_000,
    // Never reuse: whatever already listens on the port may be serving
    // the dogfood project or a real registry. A busy port fails loudly.
    reuseExistingServer: false,
    env: serverEnv,
  },
});
