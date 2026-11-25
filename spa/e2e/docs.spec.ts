// The project's documents in the web UI (TCK-k59a) over real files: what the
// tree lists, where each kind of link leads, scrolling, Back, reload, an edit
// on disk. The phone layout is docs.mobile.spec.ts's; the pages over jsdom are
// tests/projectDocs.test.ts's.

import { rmSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { settle, useProject } from "./fixture.ts";
import { seedDocs, write } from "./docsFiles.ts";

test.describe.configure({ mode: "serial" });

test.describe("project documents", () => {
  const p = useProject("DOC", seedDocs);

  let errors: string[] = [];
  test.beforeEach(({ page }) => {
    errors = [];
    page.on("pageerror", (error) => errors.push(String(error)));
  });
  test.afterEach(() => expect(errors).toEqual([]));

  test.use({ viewport: { width: 1280, height: 800 } });

  const tree = (page: Page) => page.getByTestId("docs-tree");
  const row = (page: Page, path: string) => tree(page).locator(`[data-path="${path}"]`);
  const doc = (page: Page) => page.getByTestId("docs-document");
  const link = (page: Page, name: string) => doc(page).getByRole("link", { name, exact: true });
  const guide = async (page: Page): Promise<void> => {
    await page.goto(`${p.base}/DOC/docs/docs/guide.md`);
    await expect(doc(page).locator("h1")).toHaveText("The guide");
  };
  const scrollY = (page: Page) => page.evaluate(() => Math.round(window.scrollY));
  /** An element's distance from the top of the window. */
  const top = async (page: Page, selector: string): Promise<number> =>
    Math.round((await doc(page).locator(selector).first().boundingBox())!.y);

  test("the sidebar entry, the root page and the tree", async ({ page }) => {
    await page.goto(`${p.base}/DOC/board`);
    await page.getByTestId("nav-docs").click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs`);
    await expect(page.getByTestId("nav-docs")).toHaveAttribute("aria-current", "page");
    await expect(page.getByTestId("sidebar").getByRole("group", { name: "Project" })).toBeVisible();
    await expect(doc(page).locator("h1")).toHaveText("The project");
    // Neither the ignored file, the excluded folder nor the tickets.
    await expect(tree(page).locator("[data-path]")).toHaveText(["docs", "README.md"]);
    await row(page, "docs").click();
    await expect(tree(page).locator("[data-path]")).toHaveText(["docs", "adr", "guide.md", "spec one.md", "README.md"]);
    await row(page, "docs/spec one.md").click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs/docs/spec%20one.md`);
    await expect(row(page, "docs/spec one.md")).toHaveAttribute("aria-current", "page");
    // Folded, its icon stays.
    await page.keyboard.press("[");
    await expect(page.getByTestId("nav-docs")).toHaveAttribute("title", "Docs");
    await expect(page.getByTestId("nav-docs")).toBeVisible();
    await page.keyboard.press("[");
  });

  test("relative links, Back and Forward keep the place", async ({ page }) => {
    await guide(page);
    await link(page, "home").click();
    await expect(doc(page).locator("h1")).toHaveText("The project");
    await page.goBack();
    await expect(doc(page).locator("h1")).toHaveText("The guide");
    await page.evaluate(() => window.scrollTo(0, 900));
    await settle(page);
    await row(page, "docs/spec one.md").click();
    await expect(doc(page).locator("h1")).toHaveText("Spec one");
    await expect.poll(() => scrollY(page)).toBe(0);
    await page.goBack();
    await expect(doc(page).locator("h1")).toHaveText("The guide");
    await expect.poll(() => scrollY(page)).toBe(900);
    await page.goForward();
    await expect(doc(page).locator("h1")).toHaveText("Spec one");
    await expect.poll(() => scrollY(page)).toBe(0);
  });

  test("a fragment, an HTML anchor, and a fragment of another document", async ({ page }) => {
    await guide(page);
    await link(page, "goals").click();
    await expect(page).toHaveURL(/guide\.md#goals$/);
    await expect.poll(() => top(page, "#doc-goals")).toBeLessThan(40);
    await page.goBack();
    await expect.poll(() => scrollY(page)).toBe(0);
    await link(page, "old").click();
    await expect(page).toHaveURL(/#old-place$/);
    await expect(doc(page).getByText("The old place.")).toBeInViewport();
    await page.goBack();
    await link(page, "spec goals").click();
    await expect(doc(page).locator("h1")).toHaveText("Spec one");
    await expect.poll(() => top(page, "#doc-goals")).toBeLessThan(40);
    // A URL with a fragment opens there.
    await page.reload();
    await expect.poll(() => top(page, "#doc-goals")).toBeLessThan(40);
  });

  test("a reload on a .md URL, and one with a space", async ({ page }) => {
    await guide(page);
    await page.reload();
    await expect(doc(page).locator("h1")).toHaveText("The guide");
    await expect(doc(page).locator(".md-front-matter")).toHaveText("name: guide");
    await expect(doc(page)).not.toContainText("---");
    await expect(doc(page).getByText("not shown")).toBeHidden();
    const response = await page.goto(`${p.base}/DOC/docs/docs/spec%20one.md`);
    expect(response?.status()).toBe(200);
    await expect(doc(page).locator("h1")).toHaveText("Spec one");
  });

  test("the tickets' folder and a ticket id open the ticket, which goes back here", async ({ page }) => {
    const id = p.r("DOC-0001");
    await guide(page);
    await link(page, "ticket file").click();
    await expect(page).toHaveURL(`${p.base}/DOC/t/${id}`);
    await expect(page.getByTestId("nav-docs")).toHaveAttribute("aria-current", "page");
    await page.goBack();
    await expect(doc(page).locator("h1")).toHaveText("The guide");
    const chip = doc(page).locator(".tref a.tid");
    await expect(chip).toHaveText(id);
    await chip.click();
    await expect(page).toHaveURL(`${p.base}/DOC/t/${id}`);
    await expect(page.getByText("The linked ticket").first()).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page).toHaveURL(`${p.base}/DOC/docs/docs/guide.md`);
  });

  test("a folder, a file, an excluded document; the path above each", async ({ page }) => {
    await guide(page);
    await link(page, "decisions").click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs/docs/adr`);
    await expect(page.getByTestId("docs-count")).toHaveText("1 document");
    await page.getByTestId("docs-folder").getByRole("link").click();
    await expect(doc(page).locator("h1")).toHaveText("ADR 1: The first");
    await page.getByTestId("docs-crumbs").getByRole("link", { name: "docs", exact: true }).click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs/docs`);
    await guide(page);
    await link(page, "source").click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs/src/main.rs`);
    await expect(page.getByTestId("av-code")).toHaveText("fn main() {}");
    const download = page.waitForEvent("download");
    await page.getByTestId("docs-download").click();
    expect((await download).suggestedFilename()).toBe("main.rs");
    await page.goBack();
    await link(page, "seed").click();
    await expect(doc(page).locator("h1")).toHaveText("A seed");
    await expect(row(page, "seeds")).toHaveCount(0);
  });

  test("broken links show before a click, and an external one says so", async ({ page }) => {
    await guide(page);
    const broken = doc(page).locator("a.md-broken");
    await expect(broken).toHaveText("gone");
    await expect(broken).toHaveAttribute("title", "docs/gone.md: not found");
    expect(await broken.evaluate((el) => getComputedStyle(el, "::after").content)).toContain("⚠");
    await broken.click({ force: true }); // aria-disabled
    await expect(page).toHaveURL(`${p.base}/DOC/docs/docs/guide.md`);
    const site = doc(page).locator("a.md-ext");
    await expect(site).toHaveAttribute("target", "_blank");
    expect(await site.evaluate((el) => getComputedStyle(el, "::after").content)).toContain("↗");
    // Not asked for from the document that links to it, the server says the
    // same of an ignored file and a missing one.
    const bodies = [];
    for (const path of ["secret.md", "gone.md", ".ticket/config.toml", ".git/config"]) {
      const response = await page.request.get(`${p.base}/api/projects/DOC/docs/file?path=${path}`);
      expect(response.status(), path).toBe(404);
      bodies.push(await response.text());
    }
    expect(new Set(bodies).size).toBe(1);
  });

  test("ignored files a document links to: the image shows, the files open, and only from it", async ({ page }) => {
    await guide(page);
    const image = doc(page).getByRole("img", { name: "shot" });
    await image.scrollIntoViewIfNeeded();
    await expect.poll(() => image.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBe(40);

    await link(page, "log").click();
    const log = `${p.base}/DOC/docs/shots/run.log?from=docs%2Fguide.md`;
    const note = page.getByTestId("docs-ignored-note");
    await expect(page).toHaveURL(log);
    await expect(note).toHaveText("Git ignores this file; docs/guide.md links to it");
    await expect(page.getByTestId("asset-viewer-body")).toContainText("ran");
    await page.reload();
    await expect(page.getByTestId("asset-viewer-body")).toContainText("ran");
    const download = page.waitForEvent("download");
    await page.getByTestId("docs-download").click();
    expect((await download).suggestedFilename()).toBe("run.log");
    expect(await (await download).failure()).toBeNull();
    // Its own address opens nothing, and Back is the file again.
    await page.evaluate(() => history.pushState(null, "", location.pathname));
    await page.reload();
    await expect(page.getByTestId("docs-missing")).toBeVisible();
    await page.goBack();
    await expect(page).toHaveURL(log);
    await expect(note).toBeVisible();
    await note.getByRole("link").click();
    await expect(doc(page).locator("h1")).toHaveText("The guide");
    await page.goBack();
    await expect(note).toBeVisible();
    await page.goBack();
    await expect(doc(page).locator("h1")).toHaveText("The guide");

    // Markdown is a file like the others: nothing to edit or to comment on.
    await link(page, "secret").click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs/secret.md?from=docs%2Fguide.md`);
    await expect(note).toBeVisible();
    await expect(page.getByTestId("asset-viewer-body")).toContainText("# Secret");
    await expect(page.getByTestId("editor-edit")).toHaveCount(0);
    await expect(row(page, "secret.md")).toHaveCount(0);
  });

  test("the filter and the palette", async ({ page }) => {
    await page.goto(`${p.base}/DOC/docs`);
    await page.getByTestId("docs-filter").fill("first");
    await expect(page.getByTestId("docs-matches").locator("a")).toHaveText(["ADR 1: The first docs/adr/0001.md"]);
    await page.getByTestId("docs-filter").fill("kubernetes");
    await expect(page.getByTestId("docs-no-match")).toHaveText("No document matches.");
    await page.getByTestId("docs-filter").press("Escape");
    await expect(row(page, "README.md")).toBeVisible();
    await page.goto(`${p.base}/DOC/board`);
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByTestId("palette-input").fill("spec one");
    await page.getByTestId("palette-doc").click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs/docs/spec%20one.md`);
    await expect(doc(page).locator("h1")).toHaveText("Spec one");
  });

  test("an edit on disk appears, with the scroll kept; a deleted document is not found", async ({ page }) => {
    write(p, "live.md", `# Before\n\n${"text\n\n".repeat(200)}`);
    await page.goto(`${p.base}/DOC/docs/live.md`);
    await expect(doc(page).locator("h1")).toHaveText("Before");
    await page.evaluate(() => window.scrollTo(0, 700));
    await settle(page);
    write(p, "live.md", `# After\n\n${"more text\n\n".repeat(200)}`);
    await expect(doc(page).locator("h1")).toHaveText("After", { timeout: 12_000 });
    expect(await scrollY(page)).toBe(700);
    rmSync(join(p.dir, "live.md"));
    await expect(page.getByTestId("docs-missing")).toContainText("live.md is not a file git sees in this project.", {
      timeout: 12_000,
    });
    await expect(row(page, "README.md")).toBeVisible();
    await page.getByRole("link", { name: "All documents" }).click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs`);
  });

  test("under 960px the tree is a page of its own", async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 800 });
    await page.goto(`${p.base}/DOC/docs`);
    await expect(tree(page)).toBeVisible();
    await expect(doc(page)).toHaveCount(0);
    await row(page, "README.md").click();
    await expect(doc(page).locator("h1")).toHaveText("The project");
    await expect(tree(page)).toHaveCount(0);
    await page.getByTestId("docs-back").click();
    await expect(page).toHaveURL(`${p.base}/DOC/docs`);
    await page.setViewportSize({ width: 960, height: 800 });
    await expect(doc(page).locator("h1")).toHaveText("The project");
  });
});

test.describe("a project without git", () => {
  const p = useProject("NGT", () => undefined);

  test("says why there is nothing to list", async ({ page }) => {
    await page.goto(`${p.base}/NGT/docs`);
    await expect(page.getByTestId("docs-unavailable")).toContainText(
      "Documents are listed from git, and this project is not in a git repository.",
    );
  });
});
