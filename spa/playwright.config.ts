// Playwright smoke (spec "Acceptance plumbing") against the REAL server:
// `ticket serve` serving the BUILT dist (crates/ticket/spa/dist). The
// binary must exist first (`cargo build`); the SPA must be built
// (`npm run build`). The shared server is HERMETIC (TCK-mrnc): config
// load builds a throwaway world — HOME, registry and models dir in a temp
// folder, KITE seeded by scripts/dev-world.sh (the `just dev` fixture) —
// and serves it, so a plain `npx playwright test` never reads the real
// ~/.config/ticket or the repo's dogfood project, locally or in CI. Specs
// that mutate spawn their own servers on their own temp projects.

import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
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

// One world per run: the config is re-evaluated in every worker, which
// inherits the runner's env — so only the first evaluation builds it.
if (!process.env.TICKET_E2E_WORLD) {
  const world = mkdtempSync(join(tmpdir(), "ticket-e2e-world-"));
  execFileSync("bash", [join(repoRoot, "scripts", "dev-world.sh"), "seed", world], {
    env: { ...process.env, TICKET_BIN: bin },
    stdio: ["ignore", "ignore", "inherit"],
  });
  process.env.TICKET_E2E_WORLD = world;
  process.on("exit", () => rmSync(world, { recursive: true, force: true }));
}
const world = process.env.TICKET_E2E_WORLD!;
// HOME etc. go to the server ONLY: the runner keeps the real HOME so
// Playwright still finds its browser cache.
const serverEnv: Record<string, string> = {
  ...(process.env as Record<string, string>),
  HOME: join(world, "home"),
  TICKET_REGISTRY: join(world, "registry"),
  TICKET_EMBED_MODELS_DIR: join(world, "models"),
  TICKET_SPA_DIR: dist,
};
delete serverEnv.TICKET_PROJECT; // a stray override would escape the world
delete serverEnv.TICKET_WORKTREE;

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
    cwd: join(world, "kite"),
    timeout: 60_000,
    // Never reuse: whatever already listens on the port may be serving
    // the dogfood project or a real registry. A busy port fails loudly.
    reuseExistingServer: false,
    env: serverEnv,
  },
});
