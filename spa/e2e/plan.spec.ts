// Plan view e2e (TCK-0138) — on a SPAWNED `ticket serve` over a HERMETIC
// temp project (never the dogfood; the stale.spec.ts shape): a plan written
// on the CLI renders as waves of stream columns, the nav tab reaches it,
// and a CLI write (a status move, a stream claim) reaches the open view
// through SSE without a reload.

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { Ids, isTaskNew } from "./ids.ts";

const here = dirname(fileURLToPath(import.meta.url)); // spa/e2e
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");
// unique; see TCK-thyp
const port = Number(process.env.TICKET_E2E_PLAN_PORT ?? 7892);
const base = `http://127.0.0.1:${port}`;

const ids = new Ids();
const r = (text: string): string => ids.real(text);

if (!existsSync(bin)) throw new Error("plan e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("plan e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

test.describe("plan view (spawned server, hermetic temp project)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;

  function cli(args: string[], options: { input?: string; actor?: string } = {}): string {
    const env: NodeJS.ProcessEnv = { ...process.env, HOME: home };
    delete env.TICKET_ACTOR;
    if (options.actor) env.TICKET_ACTOR = options.actor;
    const out = execFileSync(bin, ids.args(args), {
      cwd: project,
      env,
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
      ...(options.input !== undefined ? { input: ids.real(options.input) } : {}),
    });
    if (isTaskNew(args)) ids.learnOutput(out);
    return out;
  }

  test.beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), "ticket-plan-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "PLN", "--path", project]);
    for (const title of ["Schema", "Store", "Api", "Spa", "Docs", "Left out"]) {
      cli(["task", "new", title, "--status", "todo"]);
    }
    cli(["plan", "set"], {
      input: "## A\n- PLN-0001\n- PLN-0002\n## B after A\n- PLN-0003\n## C after A\n- PLN-0004\n## D after B, C\n- PLN-0005\n",
    });

    server = spawn(bin, ["serve", "--port", String(port), "--no-open"], {
      cwd: project,
      env: { ...process.env, HOME: home, TICKET_SPA_DIR: dist },
      stdio: ["ignore", "pipe", "pipe"],
    });
    server.stdout?.on("data", () => undefined);
    server.stderr?.on("data", () => undefined);
    const deadline = Date.now() + 30_000;
    for (;;) {
      try {
        const response = await fetch(`${base}/api/health`);
        if (response.ok) break;
      } catch {
        // not up yet
      }
      if (Date.now() > deadline) throw new Error("fixture server never became healthy");
      await new Promise((resolve_) => setTimeout(resolve_, 200));
    }
  });

  test.afterAll(async () => {
    server?.kill("SIGTERM");
    await new Promise((resolve_) => {
      const timer = setTimeout(resolve_, 2000);
      server?.once("exit", () => {
        clearTimeout(timer);
        resolve_(null);
      });
    });
    if (home) rmSync(home, { recursive: true, force: true });
  });

  test("the nav tab opens the plan: waves, ordered cards, unplanned side list", async ({ page }) => {
    await page.goto(`${base}/PLN`);
    await page.getByTestId("nav-plan").click();
    await expect(page).toHaveURL(`${base}/PLN/plan`);
    await expect(page.getByTestId("nav-plan")).toHaveAttribute("aria-current", "page");
    await expect(page.getByTestId("plan-wave")).toHaveCount(3);
    const second = page.getByTestId("plan-wave").nth(1);
    await expect(second.getByTestId("plan-stream")).toHaveCount(2);
    const a = page.locator('[data-testid="plan-stream"][data-stream="A"]');
    await expect(a.getByTestId("plan-stream-state")).toHaveText("Ready");
    await expect(a.getByTestId("plan-card")).toHaveCount(2);
    await expect(a.getByTestId("plan-card").first()).toHaveAttribute("data-id", r("PLN-0001"));
    await expect(a.getByTestId("plan-card").first()).toHaveAttribute("aria-current", "step");
    const d = page.locator('[data-testid="plan-stream"][data-stream="D"]');
    await expect(d.getByTestId("plan-stream-state")).toHaveText("Waiting on A, B, C");
    await expect(page.getByTestId("plan-unplanned-item")).toHaveCount(1);
    await expect(page.getByTestId("plan-unplanned")).toContainText("Left out");
    // A card is a link to the ticket.
    await a.getByTestId("plan-card").first().click();
    await expect(page).toHaveURL(r(`${base}/PLN/t/PLN-0001`));
  });

  test("CLI writes reach the open view live (status move, stream claim)", async ({ page }) => {
    await page.goto(`${base}/PLN/plan`);
    const a = page.locator('[data-testid="plan-stream"][data-stream="A"]');
    await expect(a.getByTestId("plan-stream-progress")).toHaveText("0/2 done");
    cli(["task", r("PLN-0001"), "move", "done"]);
    await expect(a.getByTestId("plan-stream-progress")).toHaveText("1/2 done", { timeout: 5000 });
    await expect(a.getByTestId("plan-card").nth(1)).toHaveAttribute("aria-current", "step");
    cli(["plan", "claim", "A"], { actor: "agent-e2e" });
    await expect(a.getByTestId("plan-stream-claim")).toContainText("agent-e2e", { timeout: 5000 });
    await expect(a.getByTestId("plan-stream-state")).toHaveText("Active");
    cli(["plan", "clear"]);
    await expect(page.getByTestId("plan-empty")).toBeVisible({ timeout: 5000 });
  });
});
