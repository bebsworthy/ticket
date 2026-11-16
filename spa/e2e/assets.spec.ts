// Assets e2e (TCK-0088) — the assets panel against a SPAWNED hermetic
// server (the board.spec.ts fixture shape): upload through the file
// input, thumbnail rendering from the byte route, copy-markdown putting
// the canonical relative reference on the clipboard, the description
// renderer rewriting `assets/<name>` to the byte route, paste-to-attach,
// and the two-step removal. Playwright grants clipboard permissions for
// the copy assertion.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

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

  test("upload, thumbnail, copy-markdown, renderer rewrite, remove", async ({ browser }) => {
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto(r(`${p.base}/AST/t/AST-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: p.base });

    // Upload via the file input.
    await page.setInputFiles('[data-testid="asset-add-input"]', join(p.dir, "probe.png"));
    await expect(page.getByTestId("asset-a-000001")).toBeVisible();
    await expect(page.locator('[data-testid="asset-grid"] img')).toHaveAttribute(
      "src",
      new RegExp(`/api/projects/AST/tasks/${ids.id("AST-0001")}/assets/a-000001$`),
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

  test("a non-boot project's assets load by URL alone: thumbnail, new tab, embed, link (TCK-nmah)", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/ASB/t/ASB-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    const bytesPath = r(`/api/projects/ASB/tasks/ASB-0001/assets/a-000001`);

    // The thumbnail: an <img src> sends no custom header — the path names ASB.
    const thumb = page.locator('[data-testid="asset-grid"] img');
    await expect(thumb).toHaveAttribute("src", bytesPath);
    await thumb.scrollIntoViewIfNeeded();
    await expect
      .poll(() => thumb.evaluate((img) => (img as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);

    // The description's embedded `![…](assets/probe.png)` renders from ASB…
    const embedded = page.getByTestId("md-render").locator(`img[src="${bytesPath}"]`).first();
    await expect(embedded).toBeVisible();
    await expect
      .poll(() => embedded.evaluate((img) => (img as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);
    // …and the `[…](assets/probe.png)` link points at the same byte route.
    await expect(page.getByTestId("md-render").locator("a", { hasText: "the probe file" }).first()).toHaveAttribute(
      "href",
      bytesPath,
    );

    // TCK-97s7: the viewer's "Open in new tab": a plain navigation answers 200 PNG.
    await page.getByTestId("asset-a-000001").locator("button.thumb").click();
    const viewer = page.getByTestId("asset-viewer");
    await expect(viewer).toBeVisible();
    const [popup, response] = await Promise.all([
      page.waitForEvent("popup"),
      page
        .context()
        .waitForEvent(
          "response",
          (reply) => reply.url().endsWith(bytesPath) && reply.request().isNavigationRequest(),
        ),
      viewer.getByRole("link", { name: "Open in new tab" }).click(),
    ]);
    expect(response.status()).toBe(200);
    expect(response.headers()["content-type"]).toBe("image/png");
    await popup.close();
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
    await expect(page.getByTestId("asset-a-000002")).toBeVisible({ timeout: 5000 });
    await expect(page.getByTestId("asset-a-000002")).toContainText(/pasted/);
  });

  test("removal is a two-step confirm and the asset disappears", async ({ page }) => {
    await page.goto(r(`${p.base}/AST/t/AST-0001`));
    await expect(page.getByTestId("asset-a-000001")).toBeVisible();
    await page.getByTestId("asset-remove-a-000001").click();
    await page.getByTestId("asset-remove-confirm-a-000001").click();
    await expect(page.getByTestId("asset-a-000001")).toBeHidden();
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
    await expect(page.getByTestId("asset-a-000003")).toBeVisible();
    // Not a raster image: no thumbnail, a kind-tile row.
    await expect(page.getByTestId("asset-a-000003").locator("img")).toHaveCount(0);
    await page.getByTestId("asset-copy-a-000003").click();
    const clipboard = await page.evaluate(() => navigator.clipboard.readText());
    expect(clipboard).toBe("[mock.html](assets/mock.html)");

    const assets = await (await fetch(r(`${p.base}/api/projects/AST/tasks/AST-0001/assets`))).json();
    const row = assets.data.assets.find((asset: { filename: string }) => asset.filename === "mock.html");
    expect(row.kind).toBe("html");
    expect(row.mime).toBe("text/html");
    await context.close();
  });
});
