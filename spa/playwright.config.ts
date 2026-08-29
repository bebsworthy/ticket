// Playwright smoke (spec "Acceptance plumbing") against the REAL server:
// `ticket serve` serving the BUILT dist (crates/ticket/spa/dist). The
// binary must exist first (`cargo build`); the SPA must be built
// (`npm run build`). Locally the server runs against the repo's own
// dogfood project READ-ONLY (the specs only GET; the conflict 409 is
// route-mocked with the Rust-pinned shape — seeding a live conflict would
// mutate the dogfood project, which is forbidden). CI runs the same thing
// on a fresh checkout after `cargo build`.

import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, devices } from "@playwright/test";

const port = Number(process.env.TICKET_E2E_PORT ?? 7879);
const here = dirname(fileURLToPath(import.meta.url)); // ESM: no __dirname
const repoRoot = resolve(here, "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");

if (!existsSync(bin)) {
  // Fail loudly at config load, not as a confusing webServer timeout.
  throw new Error(`e2e needs the debug binary — run \`cargo build\` first (expected ${bin})`);
}
if (!existsSync(join(dist, "index.html"))) {
  throw new Error(`e2e needs the built SPA — run \`npm run build\` first (expected ${dist})`);
}

export default defineConfig({
  testDir: "./e2e",
  timeout: 30_000,
  fullyParallel: false, // one server, one project — no parallel value here
  retries: process.env.CI ? 1 : 0,
  reporter: [["list"]],
  use: {
    baseURL: `http://127.0.0.1:${port}`,
  },
  // TCK-0078: two projects. The desktop leg is the historical suite with
  // unchanged defaults; the mobile leg runs ONLY mobile.spec.ts under
  // iPhone-class emulation (touch, 390×844, coarse pointer — the emulation
  // is what turns the coarse-pointer CSS gates on). The mobile spec spawns
  // its own hermetic fixture server (the board.spec pattern), so neither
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
    command: `"${bin}" serve --port ${port} --no-open`,
    url: `http://127.0.0.1:${port}/api/health`,
    cwd: repoRoot,
    timeout: 60_000,
    reuseExistingServer: !process.env.CI,
    env: { ...process.env, TICKET_SPA_DIR: dist },
  },
});
