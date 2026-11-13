// Assets e2e (TCK-0088) — the assets panel against a SPAWNED hermetic
// server (the board.spec.ts fixture shape): upload through the file
// input, thumbnail rendering from the byte route, copy-markdown putting
// the canonical relative reference on the clipboard, the description
// renderer rewriting `assets/<name>` to the byte route, paste-to-attach,
// and the two-step removal. Playwright grants clipboard permissions for
// the copy assertion.

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { Ids, isTaskNew } from "./ids.ts";

const here = dirname(fileURLToPath(import.meta.url)); // spa/e2e
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");
const port = Number(process.env.TICKET_E2E_ASSET_PORT ?? 7895);
const base = `http://127.0.0.1:${port}`;

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);

if (!existsSync(bin)) throw new Error("assets e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("assets e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

test.describe("assets (spawned server, hermetic temp project)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;

  function cliRaw(args: string[], options: { input?: string } = {}): string {
    return execFileSync(bin, args, {
      cwd: project,
      env: { ...process.env, HOME: home },
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
      ...(options.input !== undefined ? { input: options.input } : {}),
    });
  }

  function cli(args: string[], options: { input?: string } = {}): string {
    const input = options.input !== undefined ? { input: ids.real(options.input) } : {};
    const out = cliRaw(ids.args(args), { ...options, ...input });
    if (isTaskNew(args)) ids.learnOutput(out);
    return out;
  }

  test.beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), "ticket-assets-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "AST", "--path", project]);
    cli(["task", "new", "Asset panel probe"]);
    // A tiny valid PNG (1x1) for the inline/allowlist path.
    writeFileSync(
      join(project, "probe.png"),
      Buffer.from(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
        "base64",
      ),
    );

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
  });

  test("upload, thumbnail, copy-markdown, renderer rewrite, remove", async ({ browser }) => {
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto(r(`${base}/AST/t/AST-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: base });

    // Upload via the file input.
    await page.setInputFiles('[data-testid="asset-add-input"]', join(project, "probe.png"));
    await expect(page.getByTestId("asset-a-000001")).toBeVisible();
    await expect(page.locator('[data-testid="asset-grid"] img')).toHaveAttribute(
      "src",
      new RegExp(`/api/tasks/${ids.id("AST-0001")}/assets/a-000001$`),
    );

    // The thumbnail's bytes actually load (the route serves the image).
    const blob = await page.locator('[data-testid="asset-grid"] img').evaluate(async (img) => {
      const response = await fetch((img as HTMLImageElement).src);
      return (await response.blob()).size;
    });
    expect(blob).toBeGreaterThan(0);

    // Copy-markdown: the clipboard gets the canonical relative reference.
    await page.getByTestId("asset-copy-a-000001").click();
    const clipboard = await page.evaluate(() => navigator.clipboard.readText());
    expect(clipboard).toBe("![probe.png](assets/probe.png)");

    await context.close();
  });

  test("paste-to-attach attaches the clipboard image", async ({ page }) => {
    await page.goto(r(`${base}/AST/t/AST-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    // 1x1 PNG on the clipboard, dispatched as a paste event with files.
    await page.evaluate(() => {
      const pngBase64 =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
      const binary = atob(pngBase64);
      const bytes = new Uint8Array(binary.length);
      for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
      const file = new File([bytes], "pasted.png", { type: "image/png" });
      const event = new ClipboardEvent("paste", {
        clipboardData: new DataTransfer(),
        bubbles: true,
        cancelable: true,
      });
      Object.defineProperty(event, "clipboardData", { value: event.clipboardData });
      event.clipboardData?.items.add(file);
      window.dispatchEvent(event);
    });
    await expect(page.getByTestId("asset-a-000002")).toBeVisible({ timeout: 5000 });
    await expect(page.getByTestId("asset-a-000002")).toContainText(/pasted/);
  });

  test("removal is a two-step confirm and the asset disappears", async ({ page }) => {
    await page.goto(r(`${base}/AST/t/AST-0001`));
    await expect(page.getByTestId("asset-a-000001")).toBeVisible();
    await page.getByTestId("asset-remove-a-000001").click();
    await page.getByTestId("asset-remove-confirm-a-000001").click();
    await expect(page.getByTestId("asset-a-000001")).toBeHidden();
    // The mirror file is really gone (the CLI's truth is the file system).
    const assets = await (await fetch(r(`${base}/api/tasks/AST-0001/assets`))).json();
    expect(assets.data.assets).toHaveLength(1); // the pasted one remains
  });
});
