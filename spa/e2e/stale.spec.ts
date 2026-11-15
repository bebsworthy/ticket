// Stale-write e2e (TCK-0137) — on a SPAWNED `ticket serve` over a HERMETIC
// temp project (never the dogfood; the board.spec.ts shape): the SPA sends
// the revision it loaded with every write, so a CLI write in between makes
// the save a refused stale write — the toast appears, the draft is kept,
// and a second save is the explicit overwrite.
//
// Covers: the description editor (dirty pane + CLI `desc set` + save) and
// the title rename (open editor + CLI `update` + Enter), plus the
// assignee chip on the board card and in the Detail sidebar.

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
const port = Number(process.env.TICKET_E2E_STALE_PORT ?? 7899);
const base = `http://127.0.0.1:${port}`;

const ids = new Ids();
const r = (text: string): string => ids.real(text);

if (!existsSync(bin)) throw new Error("stale e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("stale e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

test.describe("stale writes (spawned server, hermetic temp project)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;

  function cliRaw(args: string[], options: { input?: string; actor?: string } = {}): string {
    const env: NodeJS.ProcessEnv = { ...process.env, HOME: home };
    delete env.TICKET_ACTOR;
    if (options.actor) env.TICKET_ACTOR = options.actor;
    return execFileSync(bin, args, {
      cwd: project,
      env,
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
      ...(options.input !== undefined ? { input: options.input } : {}),
    });
  }

  function cli(args: string[], options: { input?: string; actor?: string } = {}): string {
    const input = options.input !== undefined ? { input: ids.real(options.input) } : {};
    const out = cliRaw(ids.args(args), { ...options, ...input });
    if (isTaskNew(args)) ids.learnOutput(out);
    return out;
  }

  async function served(id: string): Promise<{ title: string; description: string }> {
    const response = await fetch(`${base}/api/projects/STL/tasks/${id}`);
    const body = (await response.json()) as { data: { ticket: { title: string; description: string } } };
    return body.data.ticket;
  }

  test.beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), "ticket-stale-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "STL", "--path", project]);
    cli(["task", "new", "Description target", "--status", "todo"]); // STL-0001
    cli(["task", "new", "Title target", "--status", "todo"]); // STL-0002
    cli(["task", "new", "Claimed card", "--status", "todo"]); // STL-0003
    cli(["task", r("STL-0001"), "desc", "set"], { input: "Original body.\n" });
    cli(["task", r("STL-0003"), "claim"], { actor: "agent-e2e" });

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

  test("a description save onto a ticket changed elsewhere is refused, kept, then overwrites", async ({
    page,
  }) => {
    await page.goto(r(`${base}/STL/t/STL-0001`));
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await expect(source).toHaveValue("Original body.\n");
    await source.fill("The SPA's text.\n");

    // A CLI write lands in between.
    cli(["task", r("STL-0001"), "desc", "set"], { input: "The CLI's text.\n" });
    await expect.poll(async () => (await served(r("STL-0001"))).description).toBe("The CLI's text.\n");

    await page.getByTestId("editor-save").click();
    const toast = page.getByTestId("editor-toast").filter({ hasText: "changed elsewhere" });
    await expect(toast.first()).toBeVisible({ timeout: 4000 });
    await expect(source).toHaveValue("The SPA's text.\n"); // the draft is kept
    expect((await served(r("STL-0001"))).description).toBe("The CLI's text.\n"); // nothing written

    // Saving again is the explicit overwrite.
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("editor-toast").filter({ hasText: "desc: " }).first()).toBeVisible({
      timeout: 4000,
    });
    await expect.poll(async () => (await served(r("STL-0001"))).description).toBe("The SPA's text.\n");
    const shown = cliRaw(["task", r("STL-0001"), "desc", "get"]);
    expect(shown).toBe("The SPA's text.\n");
  });

  test("a title rename onto a ticket changed elsewhere is refused, kept, then overwrites", async ({
    page,
  }) => {
    await page.goto(r(`${base}/STL/t/STL-0002`));
    await expect(page.getByTestId("detail-title")).toContainText("Title target");
    await page.getByTestId("title-edit").click();
    const input = page.getByTestId("title-input");
    await input.fill("Renamed in the SPA");

    cli(["task", r("STL-0002"), "update"], { input: JSON.stringify({ release: 9 }) });
    await expect.poll(async () => (await fetch(`${base}/api/projects/STL/tasks/${r("STL-0002")}`)).ok).toBe(true);

    await input.press("Enter");
    await expect(
      page.getByTestId("editor-toast").filter({ hasText: "changed elsewhere" }).first(),
    ).toBeVisible({ timeout: 4000 });
    await expect(input).toHaveValue("Renamed in the SPA"); // still editing
    expect((await served(r("STL-0002"))).title).toBe("Title target");

    await input.press("Enter");
    await expect(input).toHaveCount(0, { timeout: 4000 });
    await expect(page.getByTestId("detail-title")).toContainText("Renamed in the SPA");
    await expect.poll(async () => (await served(r("STL-0002"))).title).toBe("Renamed in the SPA");
    expect(cliRaw(["--json", "task", r("STL-0002")])).toContain('"title":"Renamed in the SPA"');
  });

  test("the assignee shows on the card and in the sidebar", async ({ page }) => {
    await page.goto(`${base}/STL`);
    const card = page.locator(r('[data-id="STL-0003"]'));
    await expect(card.getByTestId("card-assignee")).toHaveText("agent-e2e");
    await expect(page.locator(r('[data-id="STL-0001"] [data-testid="card-assignee"]'))).toHaveCount(0);
    await page.goto(r(`${base}/STL/t/STL-0003`));
    await expect(page.getByTestId("meta-assignee")).toContainText("agent-e2e");
  });
});
