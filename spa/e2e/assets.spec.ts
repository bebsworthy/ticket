// Assets e2e (TCK-0088) — the assets panel against a SPAWNED hermetic
// server (the board.spec.ts fixture shape): upload through the file
// input, thumbnail rendering from the byte route, copy-markdown putting
// the canonical relative reference on the clipboard, the description
// renderer rewriting `assets/<name>` to the byte route, paste-to-attach,
// and the two-step removal. Playwright grants clipboard permissions for
// the copy assertion.

import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

/** The short sha256 a reference to the file's bytes carries. */
const sha8 = (path: string): string =>
  createHash("sha256").update(readFileSync(path)).digest("hex").slice(0, 8);

// A 2x1 PNG: told from the 1x1 probe by its width.
const PNG_2X1 =
  "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8DwH4QBEfcD/ePF9e8AAAAASUVORK5CYII=";

test.describe("assets (spawned server, hermetic temp project)", () => {
  const p = useProject("AST", () => {
    cli(["task", "new", "Asset panel probe"]);
    // A tiny valid PNG (1x1) for the inline/allowlist path.
    writeFileSync(
      join(p.dir, "probe.png"),
      Buffer.from(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
        "base64",
      ),
    );

    // TCK-4wqq: an HTML artifact — detected by name, referenced as a link.
    writeFileSync(join(p.dir, "mock.html"), "<!doctype html><p>mock</p>\n");

    // TCK-nmah: a second registered project, not the one serve boots in.
    const other = join(p.world, "other");
    mkdirSync(other, { recursive: true });
    cli(["init", "ASB", "--path", other]);
    cli(["--project", "ASB", "task", "new", "Other project asset"]);
    cli(["--project", "ASB", "task", "ASB-0001", "asset", "add", join(p.dir, "probe.png")]);
    cli(["--project", "ASB", "task", "ASB-0001", "desc", "set"], {
      input: "Embedded: ![probe](assets/probe.png)\n\nLinked: [the probe file](assets/probe.png)\n",
    });
  });
  const { cli, ids, r } = p;

  /** The id of the live asset named `filename` (TCK-5yyv: ids are random). */
  const assetId = async (filename: string): Promise<string> => {
    const body = await (await fetch(r(`${p.base}/api/projects/AST/tasks/AST-0001/assets`))).json();
    const row = body.data.assets.find((asset: { filename: string }) => asset.filename === filename);
    expect(row, filename).toBeTruthy();
    return row.id;
  };

  test("upload, thumbnail, copy-markdown, renderer rewrite, remove", async ({ browser }) => {
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto(r(`${p.base}/AST/t/AST-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: p.base });

    // Upload via the file input.
    await page.setInputFiles('[data-testid="asset-add-input"]', join(p.dir, "probe.png"));
    await expect(page.locator('[data-testid="asset-grid"] img')).toBeVisible();
    const aid = await assetId("probe.png");
    expect(aid).toMatch(/^a-[0-9a-z]{7,}$/);
    await expect(page.getByTestId(`asset-${aid}`)).toBeVisible();
    await expect(page.locator('[data-testid="asset-grid"] img')).toHaveAttribute(
      "src",
      new RegExp(`/api/projects/AST/tasks/${ids.id("AST-0001")}/assets/${aid}$`),
    );

    // The thumbnail's bytes actually load (the route serves the image).
    const blob = await page.locator('[data-testid="asset-grid"] img').evaluate(async (img) => {
      const response = await fetch((img as HTMLImageElement).src);
      return (await response.blob()).size;
    });
    expect(blob).toBeGreaterThan(0);

    // Copy-markdown: the clipboard gets the canonical relative reference.
    await page.getByTestId(`asset-copy-${aid}`).click();
    const clipboard = await page.evaluate(() => navigator.clipboard.readText());
    expect(clipboard).toBe("![probe.png](assets/probe.png)");

    await context.close();
  });

  test("a non-boot project's assets load by URL alone: thumbnail, new tab, embed, link (TCK-nmah)", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/ASB/t/ASB-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    const bytesPath = r(`/api/projects/ASB/tasks/ASB-0001/assets/a-000001`);
    // A reference carries the bytes' short sha256 (TCK-33rh).
    const versionedPath = `${bytesPath}?v=${sha8(join(p.dir, "probe.png"))}`;

    // The thumbnail: an <img src> sends no custom header — the path names ASB.
    const thumb = page.locator('[data-testid="asset-grid"] img');
    await expect(thumb).toHaveAttribute("src", bytesPath);
    await thumb.scrollIntoViewIfNeeded();
    await expect
      .poll(() => thumb.evaluate((img) => (img as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);

    // The description's embedded `![…](assets/probe.png)` renders from ASB…
    const embedded = page.getByTestId("md-render").locator(`img[src="${versionedPath}"]`).first();
    await expect(embedded).toBeVisible();
    await expect
      .poll(() => embedded.evaluate((img) => (img as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);
    // …and the `[…](assets/probe.png)` link points at the same byte route.
    await expect(page.getByTestId("md-render").locator("a", { hasText: "the probe file" }).first()).toHaveAttribute(
      "href",
      versionedPath,
    );

    // TCK-97s7: the viewer's "Open in new tab": a plain navigation answers 200 PNG.
    await page.getByTestId(`asset-${r("a-000001")}`).locator("button.thumb").click();
    const viewer = page.getByTestId("asset-viewer");
    await expect(viewer).toBeVisible();
    const [popup, response] = await Promise.all([
      page.waitForEvent("popup"),
      page
        .context()
        .waitForEvent(
          "response",
          (reply) => reply.url().endsWith(versionedPath) && reply.request().isNavigationRequest(),
        ),
      viewer.getByRole("link", { name: "Open in new tab" }).click(),
    ]);
    expect(response.status()).toBe(200);
    expect(response.headers()["content-type"]).toBe("image/png");
    await popup.close();
  });

  test("a renamed asset's old reference still renders; new bytes reload it (TCK-33rh)", async ({ page }) => {
    await page.goto(r(`${p.base}/ASB/t/ASB-0001`));
    const bytesPath = r(`/api/projects/ASB/tasks/ASB-0001/assets/a-000001`);
    const doc = page.getByTestId("md-render").first();
    const embedded = doc.locator("img.md-img").first();
    const link = doc.locator("a", { hasText: "the probe file" }).first();
    const loads = (width: number) =>
      expect.poll(() => embedded.evaluate((img) => (img as HTMLImageElement).naturalWidth)).toBe(width);
    const before = `${bytesPath}?v=${sha8(join(p.dir, "probe.png"))}`;
    await expect(embedded).toHaveAttribute("src", before);

    // The open page follows both edits; the description keeps the old name.
    cli(["--project", "ASB", "task", "ASB-0001", "asset", "update", "a-000001", "--name", "renamed.png"]);
    await expect(page.locator('[data-testid="asset-grid"]')).toContainText("renamed.png");
    await expect(embedded).toHaveAttribute("src", before);
    await loads(1);

    writeFileSync(join(p.dir, "wide.png"), Buffer.from(PNG_2X1, "base64"));
    cli(["--project", "ASB", "task", "ASB-0001", "asset", "replace", "a-000001", join(p.dir, "wide.png")]);
    const after = `${bytesPath}?v=${sha8(join(p.dir, "wide.png"))}`;
    await expect(embedded).toHaveAttribute("src", after);
    await expect(link).toHaveAttribute("href", after);
    await loads(2);

    // A fresh load renders the old reference too.
    await page.reload();
    await expect(embedded).toHaveAttribute("src", after);
    await loads(2);
  });

  test("paste-to-attach attaches the clipboard image", async ({ page }) => {
    await page.goto(r(`${p.base}/AST/t/AST-0001`));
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
    await expect(page.locator('[data-testid="asset-grid"]')).toContainText(/pasted/, { timeout: 5000 });
    await expect(page.getByTestId(`asset-${await assetId("pasted.png")}`)).toContainText(/pasted/);
  });

  test("removal is a two-step confirm and the asset disappears", async ({ page }) => {
    await page.goto(r(`${p.base}/AST/t/AST-0001`));
    const aid = await assetId("probe.png");
    await expect(page.getByTestId(`asset-${aid}`)).toBeVisible();
    await page.getByTestId(`asset-remove-${aid}`).click();
    await page.getByTestId(`asset-remove-confirm-${aid}`).click();
    await expect(page.getByTestId(`asset-${aid}`)).toBeHidden();
    // The mirror file is really gone (the CLI's truth is the file system).
    const assets = await (await fetch(r(`${p.base}/api/projects/AST/tasks/AST-0001/assets`))).json();
    expect(assets.data.assets).toHaveLength(1); // the pasted one remains
  });

  test("an HTML asset copies link syntax, not image syntax (TCK-4wqq)", async ({ browser }) => {
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto(r(`${p.base}/AST/t/AST-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: p.base });

    await page.setInputFiles('[data-testid="asset-add-input"]', join(p.dir, "mock.html"));
    await expect(page.locator('[data-testid="asset-grid"]')).toContainText("mock.html");
    const aid = await assetId("mock.html");
    await expect(page.getByTestId(`asset-${aid}`)).toBeVisible();
    // Not a raster image: no thumbnail, a kind-tile row.
    await expect(page.getByTestId(`asset-${aid}`).locator("img")).toHaveCount(0);
    await page.getByTestId(`asset-copy-${aid}`).click();
    const clipboard = await page.evaluate(() => navigator.clipboard.readText());
    expect(clipboard).toBe("[mock.html](assets/mock.html)");

    const assets = await (await fetch(r(`${p.base}/api/projects/AST/tasks/AST-0001/assets`))).json();
    const row = assets.data.assets.find((asset: { filename: string }) => asset.filename === "mock.html");
    expect(row.kind).toBe("html");
    expect(row.mime).toBe("text/html");
    await context.close();
  });
});
