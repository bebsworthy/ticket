// Assets e2e (TCK-0088, TCK-sf0w) — the assets panel against a SPAWNED
// hermetic server (the board.spec.ts fixture shape): files added by the
// picker, a drop and a paste with their upload rows, the name clash,
// captions, renames, replaces and versions, removal with its undo window,
// the text editor, the keyboard; thumbnails and the description renderer
// loading `assets/<name>` from the byte route. Playwright grants clipboard
// permissions for the copy assertions. Phone layout: mobile.spec.ts.

import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page, type Route } from "@playwright/test";
import { gradientPng } from "./assetFiles.ts";
import { settle, trackWrites, useProject } from "./fixture.ts";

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

  test("pick, thumbnail, copy reference", async ({ browser }) => {
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto(r(`${p.base}/AST/t/AST-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: p.base });

    // Upload via the file input.
    await page.setInputFiles('[data-testid="asset-add-input"]', join(p.dir, "probe.png"));
    await expect(page.locator('[data-testid="asset-list"] img')).toBeVisible();
    const aid = await assetId("probe.png");
    expect(aid).toMatch(/^a-[0-9a-z]{7,}$/);
    await expect(page.getByTestId(`asset-${aid}`)).toBeVisible();
    await expect(page.locator('[data-testid="asset-list"] img')).toHaveAttribute(
      "src",
      new RegExp(`/api/projects/AST/tasks/${ids.id("AST-0001")}/assets/${aid}\\?v=${sha8(join(p.dir, "probe.png"))}$`),
    );

    // The thumbnail's bytes actually load (the route serves the image).
    const blob = await page.locator('[data-testid="asset-list"] img').evaluate(async (img) => {
      const response = await fetch((img as HTMLImageElement).src);
      return (await response.blob()).size;
    });
    expect(blob).toBeGreaterThan(0);

    // Copy reference: the clipboard gets the canonical relative reference.
    await page.getByTestId(`asset-${aid}`).hover();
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
    const thumb = page.locator('[data-testid="asset-list"] img');
    await expect(thumb).toHaveAttribute("src", versionedPath);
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
    await page.getByTestId(`asset-${r("a-000001")}`).click();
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
    await expect(page.locator('[data-testid="asset-list"]')).toContainText("renamed.png");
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
    await expect(page.locator('[data-testid="asset-list"]')).toContainText(/pasted/, { timeout: 5000 });
    await expect(page.getByTestId(`asset-${await assetId("pasted.png")}`)).toContainText(/pasted/);
  });

  test("an HTML asset copies link syntax, not image syntax (TCK-4wqq)", async ({ browser }) => {
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto(r(`${p.base}/AST/t/AST-0001`));
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();
    await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: p.base });

    await page.setInputFiles('[data-testid="asset-add-input"]', join(p.dir, "mock.html"));
    await expect(page.locator('[data-testid="asset-list"]')).toContainText("mock.html");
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

// TCK-sf0w: the panel's own behavior, one ticket per test.
test.describe("assets panel (spawned server, hermetic temp project)", () => {
  const p = useProject("APN", () => {
    for (let n = 1; n <= 12; n += 1) cli(["task", "new", `Panel ${n}`]);
    writeFileSync(join(p.dir, "shot.png"), gradientPng(320, 200));
    writeFileSync(join(p.dir, "notes.md"), "# Notes\n\nFirst draft.\n");
    writeFileSync(join(p.dir, "plan.json"), '{"plan":"team"}\n');
  });
  const { cli, r } = p;

  interface Row {
    id: string;
    filename: string;
    caption: string | null;
    version: number;
    sha256: string;
  }
  const api = (ticket: string): string => r(`${p.base}/api/projects/APN/tasks/${ticket}/assets`);
  const rows = async (ticket: string): Promise<Row[]> => (await (await fetch(api(ticket))).json()).data.assets;
  const named = async (ticket: string, filename: string): Promise<Row> => {
    const row = (await rows(ticket)).find((asset) => asset.filename === filename);
    if (!row) throw new Error(`no asset ${filename} on ${ticket}`);
    return row;
  };
  const bytes = async (ticket: string, row: Row): Promise<string> => (await fetch(`${api(ticket)}/${row.id}`)).text();
  const add = (ticket: string, ...names: string[]): void => {
    for (const name of names) cli(["task", r(ticket), "asset", "add", join(p.dir, name)]);
  };
  const go = async (page: Page, ticket: string): Promise<void> => {
    await page.goto(r(`${p.base}/APN/t/${ticket}`));
    await expect(page.getByTestId("assets-panel")).toBeVisible();
  };
  const rowOf = (page: Page, row: Row) => page.getByTestId(`asset-${row.id}`);
  const menu = async (page: Page, row: Row, action: string): Promise<void> => {
    await rowOf(page, row).hover();
    await page.getByTestId(`asset-more-${row.id}`).click();
    await page.getByTestId(`asset-menu-${action}`).click();
  };
  const pngFile = (name: string) => ({ name, mimeType: "image/png", buffer: gradientPng(16, 16) });
  /** Dispatch a paste of one image on the focused element (or the body). */
  const pasteImage = (page: Page, name = "image.png") =>
    page.evaluate((filename) => {
      const data = new DataTransfer();
      data.items.add(new File([new Uint8Array([137, 80, 78, 71])], filename, { type: "image/png" }));
      const target = document.activeElement ?? document.body;
      target.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    }, name);

  test("drop: the section announces it, then both files land", async ({ page }) => {
    await go(page, "APN-0001");
    await expect(page.getByTestId("asset-empty")).toBeVisible();
    const data = await page.evaluateHandle(() => {
      const transfer = new DataTransfer();
      transfer.items.add(new File(["# one\n"], "one.md", { type: "text/markdown" }));
      transfer.items.add(new File(["two\n"], "two.txt", { type: "text/plain" }));
      return transfer;
    });
    const panel = page.getByTestId("assets-panel");
    await panel.dispatchEvent("dragenter", { dataTransfer: data });
    await expect(page.getByTestId("asset-drop-label")).toHaveText(r("Drop 2 files to attach to APN-0001"));
    await panel.dispatchEvent("dragover", { dataTransfer: data });
    await panel.dispatchEvent("drop", { dataTransfer: data });
    await expect(page.getByTestId("asset-drop-label")).toHaveCount(0);
    await expect(page.getByTestId("asset-list").locator("li")).toHaveCount(2);
    await expect(page.getByTestId("asset-count")).toHaveText("2");
    expect((await rows("APN-0001")).map((row) => row.filename).sort()).toEqual(["one.md", "two.txt"]);
  });

  test("paste attaches with a made-up name; a paste into a text field does not", async ({ page }) => {
    await go(page, "APN-0002");
    const writes = trackWrites(page);
    // A markdown textarea takes its own files (asset-embeds.spec.ts).
    await page.getByTestId("meta-release").click();
    await expect(page.getByTestId("meta-release")).toBeFocused();
    await pasteImage(page);
    await settle(page);
    expect(writes().filter((write) => write.startsWith("POST"))).toEqual([]);

    await page.goto(r(`${p.base}/APN/t/APN-0002`));
    await expect(page.getByTestId("asset-empty")).toBeVisible();
    await pasteImage(page);
    await expect(page.getByTestId("asset-list")).toContainText(/pasted-\d{4}-\d\d-\d\d-\d\d-\d\d\.png/);
    await expect(page.getByTestId("editor-toast")).toContainText(/attached pasted-/);
  });

  test("an upload shows its progress, can be cancelled, and fails into a row with Retry", async ({ page }) => {
    await go(page, "APN-0003");
    const held: Route[] = []; // never answered: the upload stays in flight
    await page.route("**/assets?filename=*", (route) => void held.push(route));
    await page.getByTestId("asset-add-input").setInputFiles(pngFile("slow.png"));
    const row = page.getByTestId("asset-upload");
    await expect(row).toContainText("slow.png");
    await expect(row.getByRole("progressbar")).toBeVisible();
    await page.getByTestId("asset-upload-cancel").click();
    await expect(row).toHaveCount(0);
    expect(held).toHaveLength(1);
    await held[0]!.abort().catch(() => undefined); // gone with the cancel
    await page.unroute("**/assets?filename=*");
    expect(await rows("APN-0003")).toEqual([]);

    // Refused by the server: the row says why, and Retry sends it again.
    await page.route("**/assets?filename=*", (route) =>
      route.fulfill({
        status: 500,
        contentType: "application/json",
        body: JSON.stringify({ ok: false, error: { code: "internal", message: "the disk is full", details: null } }),
      }),
    );
    await page.getByTestId("asset-add-input").setInputFiles(pngFile("again.png"));
    const error = page.getByTestId("asset-upload-error");
    await expect(error).toContainText("the disk is full");
    await page.unroute("**/assets?filename=*");
    await error.getByTestId("asset-upload-retry").click();
    await expect(error).toHaveCount(0);
    await expect(page.getByTestId("asset-list")).toContainText("again.png");

    // Over the cap: nothing is sent.
    const writes = trackWrites(page);
    await page
      .getByTestId("asset-add-input")
      .setInputFiles({ name: "movie.mov", mimeType: "video/quicktime", buffer: Buffer.alloc(17 * 1024 * 1024) });
    await expect(error).toContainText("Too large: 17.0 MiB — the limit is 16 MiB per file. Nothing was uploaded.");
    await expect(error.getByTestId("asset-upload-retry")).toHaveCount(0);
    await error.getByTestId("asset-upload-dismiss").click();
    await expect(error).toHaveCount(0);
    await settle(page);
    expect(writes()).toEqual([]);
  });

  test("a taken name asks: Skip, Keep both, Replace", async ({ page }) => {
    add("APN-0004", "shot.png");
    await go(page, "APN-0004");
    const pick = () => page.getByTestId("asset-add-input").setInputFiles(pngFile("shot.png"));
    const clash = page.getByTestId("asset-clash");
    await pick();
    await expect(clash).toContainText("shot.png already exists here.");
    await clash.getByTestId("asset-clash-skip").click();
    await expect(clash).toHaveCount(0);
    expect(await rows("APN-0004")).toHaveLength(1);

    await pick();
    await clash.getByRole("button", { name: "Keep both (shot-2.png)" }).click();
    await expect(page.getByTestId("asset-list")).toContainText("shot-2.png");

    await pick();
    await clash.getByRole("button", { name: "Replace as v2" }).click();
    const shot = await named("APN-0004", "shot.png");
    await expect(page.getByTestId(`asset-version-${shot.id}`)).toHaveText("v2");
    expect((await rows("APN-0004")).map((row) => [row.filename, row.version])).toEqual([
      ["shot.png", 2],
      ["shot-2.png", 1],
    ]);
  });

  test("a caption is edited in place: Enter saves, Esc cancels, empty clears", async ({ page }) => {
    add("APN-0005", "shot.png");
    await go(page, "APN-0005");
    const shot = await named("APN-0005", "shot.png");
    const caption = page.getByTestId(`asset-caption-${shot.id}`);
    const input = page.getByTestId(`asset-caption-input-${shot.id}`);
    await expect(caption).toHaveText("No caption");
    await caption.click();
    await expect(input).toBeFocused();
    await input.fill("Step 2");
    await input.press("Enter");
    await expect(caption).toHaveText("Step 2");
    await expect(page.getByTestId(`asset-open-${shot.id}`)).toBeFocused();
    expect((await named("APN-0005", "shot.png")).caption).toBe("Step 2");
    await caption.click();
    await input.fill("never");
    await input.press("Escape");
    await expect(caption).toHaveText("Step 2");
    await caption.click();
    await input.fill("");
    await input.press("Enter");
    await expect(caption).toHaveText("No caption");
    expect((await named("APN-0005", "shot.png")).caption).toBeNull();
  });

  test("rename: a taken name shows inline; the new name shows and the old reference still renders", async ({ page }) => {
    add("APN-0006", "shot.png", "notes.md");
    cli(["task", r("APN-0006"), "desc", "set"], { input: "![shot](assets/shot.png)\n" });
    await go(page, "APN-0006");
    const shot = await named("APN-0006", "shot.png");
    writeFileSync(join(p.dir, "other.png"), gradientPng(8, 8));
    add("APN-0006", "other.png");
    await expect(page.getByTestId("asset-list").locator("li")).toHaveCount(3);

    await page.getByTestId(`asset-open-${shot.id}`).focus();
    await page.keyboard.press("F2");
    const input = page.getByTestId(`asset-rename-input-${shot.id}`);
    await expect(input).toHaveValue("shot");
    await input.fill("other");
    await input.press("Enter");
    await expect(page.getByTestId(`asset-rename-input-${shot.id}-error`)).toHaveText(
      "other.png is already taken by another asset",
    );
    await input.fill("wizard");
    await input.press("Enter");
    await expect(rowOf(page, shot)).toContainText("wizard.png");
    const embedded = page.getByTestId("md-render").locator("img.md-img").first();
    await expect.poll(() => embedded.evaluate((img) => (img as HTMLImageElement).naturalWidth)).toBe(320);
  });

  test("replace: the chip increments, the thumbnail reloads, Versions lists both", async ({ page }) => {
    add("APN-0007", "shot.png");
    await go(page, "APN-0007");
    const shot = await named("APN-0007", "shot.png");
    const thumb = rowOf(page, shot).locator("img");
    await expect.poll(() => thumb.evaluate((img) => (img as HTMLImageElement).naturalWidth)).toBe(320);
    await expect(page.getByTestId(`asset-version-${shot.id}`)).toHaveCount(0);

    const chooser = page.waitForEvent("filechooser");
    await menu(page, shot, "replace");
    await (await chooser).setFiles({ name: "retake.png", mimeType: "image/png", buffer: gradientPng(64, 64) });
    await expect(page.getByTestId(`asset-version-${shot.id}`)).toHaveText("v2");
    await expect.poll(() => thumb.evaluate((img) => (img as HTMLImageElement).naturalWidth)).toBe(64);
    await expect(page.getByTestId("editor-toast")).toContainText("replaced shot.png, now v2");

    await menu(page, shot, "versions");
    const list = page.getByTestId("asset-versions");
    await expect(list.getByTestId("asset-version-row-2")).toContainText("current");
    await expect(list.getByTestId("asset-version-row-1")).toContainText(shot.sha256.slice(0, 8));
    await page.keyboard.press("Escape");
    await expect(list).toHaveCount(0);
    await expect(page.getByTestId(`asset-open-${shot.id}`)).toBeFocused();
    await expect(page).toHaveURL(r(`${p.base}/APN/t/APN-0007`)); // Esc was the popover's
  });

  test("remove: Undo writes nothing; a live change inside the window does not bring the row back", async ({ page }) => {
    add("APN-0008", "shot.png", "notes.md");
    await page.clock.install();
    await go(page, "APN-0008");
    const shot = await named("APN-0008", "shot.png");
    const writes = trackWrites(page);
    await menu(page, shot, "remove");
    await expect(rowOf(page, shot)).toHaveAttribute("data-leaving", "");
    await expect(page.getByTestId("asset-count")).toHaveText("1");
    await expect(page.getByTestId("editor-toast")).toContainText("Removed shot.png");

    add("APN-0008", "plan.json");
    await expect(page.getByTestId("asset-list")).toContainText("plan.json", { timeout: 15_000 });
    await expect(rowOf(page, shot)).toHaveAttribute("data-leaving", "");

    await page.getByTestId("asset-undo").click();
    await expect(rowOf(page, shot)).not.toHaveAttribute("data-leaving", "");
    await expect(page.getByTestId("editor-toast")).toHaveCount(0);
    await page.clock.runFor(20_000);
    expect(writes()).toEqual([]);
    expect(await rows("APN-0008")).toHaveLength(3);
  });

  test("remove: at the end of the window one DELETE goes out", async ({ page }) => {
    add("APN-0009", "shot.png", "notes.md");
    await page.clock.install();
    await go(page, "APN-0009");
    const shot = await named("APN-0009", "shot.png");
    const notes = await named("APN-0009", "notes.md");
    const writes = trackWrites(page);
    await page.getByTestId(`asset-open-${shot.id}`).focus();
    await page.keyboard.press("Delete");
    await expect(page.getByTestId(`asset-open-${notes.id}`)).toBeFocused();
    await page.clock.runFor(7_000);
    expect(writes()).toEqual([]);
    await page.clock.runFor(1_500);
    await expect(rowOf(page, shot)).toHaveCount(0);
    await expect(page.getByTestId("editor-toast")).toHaveCount(0);
    expect(writes()).toEqual([r(`DELETE /api/projects/APN/tasks/APN-0009/assets/${shot.id}`)]);
    expect((await rows("APN-0009")).map((row) => row.filename)).toEqual(["notes.md"]);

    // Leaving the page sends a standing one right away.
    await page.getByTestId(`asset-open-${notes.id}`).focus();
    await page.keyboard.press("Delete");
    await page.goto(`${p.base}/APN`);
    await expect.poll(async () => (await rows("APN-0009")).length).toBe(0);
  });

  test("the keyboard: one tab stop, arrows, Enter and Esc through the viewer, the menu; no page shortcut fires", async ({
    page,
  }) => {
    add("APN-0010", "shot.png", "notes.md", "plan.json");
    await go(page, "APN-0010");
    const [first, second, third] = (await rows("APN-0010")) as [Row, Row, Row];
    const open = (row: Row) => page.getByTestId(`asset-open-${row.id}`);
    await page.getByTestId("asset-add").focus();
    await page.keyboard.press("Tab");
    await expect(open(first)).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(open(second)).toBeFocused();
    await page.keyboard.press("Tab"); // out of the list in one step
    await expect(page.getByTestId("asset-choose")).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await expect(open(second)).toBeFocused();

    // `e` edits the description anywhere else on the page.
    await page.keyboard.press("e");
    await expect(page.getByTestId("editor-source")).toHaveCount(0);

    await page.keyboard.press("Enter");
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", second.id);
    await page.keyboard.press("ArrowRight");
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", third.id);
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("asset-viewer")).toHaveCount(0);
    await expect(open(second)).toBeFocused();

    await page.keyboard.press(".");
    const list = page.getByRole("menu");
    await expect(list.getByRole("menuitem").first()).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(list.getByRole("menuitem", { name: "Copy reference" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(list).toHaveCount(0);
    await expect(open(second)).toBeFocused();
    await expect(page).toHaveURL(r(`${p.base}/APN/t/APN-0010`));
  });

  test("the text editor: preview, save as a new version, a stale save, unsaved changes", async ({ page }) => {
    add("APN-0011", "notes.md");
    await go(page, "APN-0011");
    const notes = await named("APN-0011", "notes.md");
    const version = page.getByTestId(`asset-version-${notes.id}`);
    const source = page.getByTestId("asset-editor-text");
    await menu(page, notes, "edit");
    await expect(source).toBeFocused();
    await expect(source).toHaveValue("# Notes\n\nFirst draft.\n");
    await source.fill("# Notes\n\nSecond draft.\n");
    await expect(page.getByTestId("asset-editor-preview")).toContainText("Second draft.");
    await page.keyboard.press("ControlOrMeta+s");
    await expect(version).toHaveText("v2");
    expect(await bytes("APN-0011", notes)).toBe("# Notes\n\nSecond draft.\n");
    await expect(page.getByTestId("asset-editor-meta")).toContainText("Editing v2");

    // Someone else replaces it under the open editor.
    await source.fill("# Notes\n\nMine.\n");
    writeFileSync(join(p.dir, "theirs.md"), "# Notes\n\nTheirs.\n");
    cli(["task", r("APN-0011"), "asset", "replace", notes.id, join(p.dir, "theirs.md")]);
    await page.getByTestId("asset-editor-save").click();
    const conflict = page.getByTestId("asset-editor-conflict");
    await expect(conflict).toContainText("notes.md is now v3");
    expect(await bytes("APN-0011", notes)).toContain("Theirs.");
    await conflict.getByTestId("asset-editor-overwrite").click();
    await expect(version).toHaveText("v4");
    expect(await bytes("APN-0011", notes)).toContain("Mine.");

    // Unsaved changes ask before they go: a reload, in-app navigation, Esc.
    await source.fill("gone");
    const asked: string[] = [];
    page.on("dialog", (dialog) => {
      asked.push(dialog.type() === "beforeunload" ? "beforeunload" : dialog.message());
      return dialog.dismiss();
    });
    await page.evaluate(() => location.reload()).catch(() => undefined); // refused: nothing loads
    await expect.poll(() => asked).toEqual(["beforeunload"]);
    await page.evaluate(() => document.querySelector<HTMLAnchorElement>('a[href$="/APN/themes"]')?.click());
    // Over the editor, and Esc is the question's alone.
    await expect(page.getByTestId("leave-question")).toHaveText("This asset has unsaved edits — leave and lose them?");
    await expect(page.getByTestId("leave-stay")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("leave-dialog")).toHaveCount(0);
    await expect(page.getByTestId("asset-editor-unsaved")).toHaveCount(0);
    await expect(source).toBeFocused();
    expect(asked).toEqual(["beforeunload"]);
    await expect(page).toHaveURL(r(`${p.base}/APN/t/APN-0011`));
    await expect(source).toHaveValue("gone");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("asset-editor-unsaved")).toBeVisible();
    await page.getByTestId("asset-editor-stay").click();
    await page.keyboard.press("Escape");
    await page.getByTestId("asset-editor-discard").click();
    await expect(page.getByTestId("asset-editor")).toHaveCount(0);
    await expect(page.getByTestId(`asset-open-${notes.id}`)).toBeFocused();
    expect((await named("APN-0011", "notes.md")).version).toBe(4);
  });

  test("the viewer's header replaces, lists versions, edits text and the caption", async ({ page }) => {
    add("APN-0012", "notes.md");
    await go(page, "APN-0012");
    const notes = await named("APN-0012", "notes.md");
    await rowOf(page, notes).click();
    const dialog = page.getByTestId("asset-viewer-dialog");
    await dialog.getByTestId("asset-viewer-edit-caption").click();
    const input = dialog.getByTestId(`asset-caption-input-${notes.id}`);
    await input.fill("The notes");
    await input.press("Enter");
    await expect(dialog).toContainText("The notes");
    await dialog.getByTestId("asset-viewer-edit-caption").click();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeVisible(); // Esc was the input's

    await dialog.getByTestId("asset-viewer-edit").click();
    await page.getByTestId("asset-editor-text").fill("# Edited from the viewer\n");
    await page.getByTestId("asset-editor-save").click();
    await expect(page.getByTestId("asset-editor-meta")).toContainText("Editing v2");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("asset-editor")).toHaveCount(0);
    await expect(dialog.getByTestId("asset-viewer-version")).toHaveText("v2");
    await expect(dialog.locator("h1")).toHaveText("Edited from the viewer");
    await dialog.getByTestId("asset-viewer-versions").click();
    await expect(page.getByTestId("asset-version-row-1")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("asset-versions")).toHaveCount(0);
    await expect(dialog).toBeVisible();
  });
});
