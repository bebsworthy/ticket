// Markdown media e2e (TCK-hg07) against a spawned hermetic server: real
// mermaid diagrams (lazy chunk, loaded only when a page has a fence),
// the error path, dark re-theming, a comment anchored inside a fence,
// asset images in a comment and a question (detail + inbox), the remote
// click-to-load policy (no request, then no Referer) and the lightbox.

import { createHash } from "node:crypto";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

const PNG_1X1 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

// TCK-33rh: a rendered reference carries the bytes' short sha256.
const PNG_SHA8 = createHash("sha256").update(Buffer.from(PNG_1X1, "base64")).digest("hex").slice(0, 8);
const PNG_URL = `/api/projects/MDR/tasks/MDR-0001/assets/a-000001?v=${PNG_SHA8}`;

// Line numbers matter: the seeded comment anchors L5 "Alpha".
const DIAGRAM_DOC = [
  "# Diagram host",
  "",
  "```mermaid",
  "graph TD",
  "  Alpha-->Beta",
  "```",
  "",
  "Image: ![probe](assets/probe.png)",
  "",
  "Remote: ![far](https://remote.example/far.png)",
  "",
].join("\n");

/** Resolves when every diagram <img> on the page has decoded. */
async function diagramLoaded(page: Page): Promise<void> {
  const img = page.locator('[data-testid="md-diagram"] img').first();
  await expect(img).toBeVisible();
  await expect
    .poll(() => img.evaluate((el) => (el as HTMLImageElement).complete && (el as HTMLImageElement).naturalWidth))
    .toBeGreaterThan(0);
}

test.describe("markdown media (spawned server, hermetic temp project)", () => {
  const p = useProject("MDR", () => {
    writeFileSync(join(p.dir, "probe.png"), Buffer.from(PNG_1X1, "base64"));
    cli(["task", "new", "Diagram host"]); // MDR-0001
    cli(["task", "new", "Plain host"]); // MDR-0002
    cli(["task", "new", "Broken diagram"]); // MDR-0003
    cli(["task", r("MDR-0001"), "asset", "add", join(p.dir, "probe.png")]);
    cli(["task", r("MDR-0001"), "desc", "set"], { input: DIAGRAM_DOC });
    cli(["task", r("MDR-0001"), "comment", "add", "--target", "desc", "--from", "L5-C3", "--to", "L5-C8"], {
      input: "inside the fence, with ![probe](assets/probe.png)",
    });
    cli(["task", r("MDR-0001"), "question", "add"], {
      input: JSON.stringify({
        question: "Which layout? ![probe](assets/probe.png)\n\n```mermaid\ngraph LR\n  Ask-->Decide\n```",
        suggestions: [{ text: "this one" }, { text: "the other" }],
      }),
    });
    cli(["task", r("MDR-0002"), "desc", "set"], { input: "# Plain\n\nNo diagrams here.\n\n```js\nlet x = 1;\n```\n" });
    cli(["task", r("MDR-0003"), "desc", "set"], { input: "# Broken\n\n```mermaid\nthis is not a diagram\n```\n" });
  });
  const { cli, r } = p;

  test("a page without a fence requests no mermaid chunk; a page with one does", async ({ page }) => {
    const mermaidRequests: string[] = [];
    page.on("request", (request) => {
      if (/mermaid/i.test(request.url())) mermaidRequests.push(request.url());
    });
    await page.goto(r(`${p.base}/MDR/t/MDR-0002`));
    await expect(page.getByTestId("md-render").first()).toContainText("No diagrams here.");
    // The SSE feed keeps the network busy (no "networkidle"): give a
    // would-be lazy import ample time to fire.
    await page.waitForTimeout(750);
    expect(mermaidRequests).toEqual([]);

    await page.goto(r(`${p.base}/MDR/t/MDR-0001`));
    await diagramLoaded(page);
    expect(mermaidRequests.some((url) => /mermaid\.core-[0-9a-f]{12}\.js$/.test(url))).toBe(true);
  });

  test("the diagram renders; the source sits behind the toggle; the comment inside it still opens", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/MDR/t/MDR-0001`));
    await diagramLoaded(page);
    // The fence carries a comment, so its source starts open (a thread
    // never hides behind the collapse) and the highlight is clickable.
    const mark = page.locator('pre.md-diagram-source [data-testid="comment-mark"]');
    await expect(mark).toBeVisible();
    await expect(mark).toContainText("Alpha");
    await mark.click();
    await expect(page.getByTestId("thread-text")).toContainText("inside the fence");
    // The thread body resolves its asset image too.
    await expect(page.locator('[data-testid="thread-text"] img.md-img')).toHaveAttribute(
      "src",
      r(PNG_URL),
    );
    await page.keyboard.press("Escape");
    const toggle = page.getByTestId("md-diagram-toggle");
    await expect(toggle).toHaveAttribute("aria-expanded", "true");
    await toggle.click();
    await expect(page.locator("pre.md-diagram-source")).toBeHidden();
    // Image alt texts are not warnings (TCK-d8az); no diagram warning either.
    await expect(page.getByTestId("md-warnings")).toHaveCount(0);
  });

  test("dark mode re-themes the diagram without a reload", async ({ page }) => {
    await page.goto(r(`${p.base}/MDR/t/MDR-0001`));
    await page.getByTestId("theme-mode-light").click();
    await diagramLoaded(page);
    const img = page.locator('[data-testid="md-diagram"] img').first();
    const light = await img.getAttribute("src");
    await page.getByTestId("theme-mode-dark").click();
    await expect.poll(() => img.getAttribute("src")).not.toBe(light);
    await diagramLoaded(page);
    await page.getByTestId("theme-mode-system").click();
  });

  test("invalid mermaid shows its source plus a warning, never a blank", async ({ page }) => {
    await page.goto(r(`${p.base}/MDR/t/MDR-0003`));
    await expect(page.getByTestId("md-warnings")).toContainText("mermaid:");
    await expect(page.locator("pre code.language-mermaid")).toBeVisible();
    await expect(page.getByTestId("md-diagram")).toHaveCount(0);
  });

  test("a remote image makes no request until clicked, then loads with no Referer", async ({ page }) => {
    const remote: Array<{ url: string; referer: string | undefined }> = [];
    await page.route("https://remote.example/**", async (route) => {
      remote.push({ url: route.request().url(), referer: await route.request().headerValue("referer") ?? undefined });
      await route.fulfill({ status: 200, contentType: "image/png", body: Buffer.from(PNG_1X1, "base64") });
    });
    await page.goto(r(`${p.base}/MDR/t/MDR-0001`));
    const placeholder = page.getByTestId("md-remote-img");
    await expect(placeholder).toBeVisible();
    await expect(placeholder).toHaveAttribute("data-host", "remote.example");
    await page.waitForTimeout(750);
    expect(remote).toEqual([]);
    await placeholder.click();
    await expect(page.locator('img.md-img[src="https://remote.example/far.png"]')).toBeVisible();
    await expect.poll(() => remote.length).toBe(1);
    expect(remote[0]?.referer).toBeUndefined();
    await page.locator('img.md-img[src="https://remote.example/far.png"]').click();
    await expect(page.getByTestId("md-lightbox")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("md-lightbox")).toHaveCount(0);
  });

  test("images fit the column; an asset opens the viewer, a diagram or remote image the lightbox", async ({ page }) => {
    await page.goto(r(`${p.base}/MDR/t/MDR-0001`));
    const image = page.locator('.cdoc-host img.md-img[alt="probe"]');
    await expect(image).toHaveAttribute("src", r(PNG_URL));
    expect(await image.evaluate((el) => getComputedStyle(el).maxWidth)).toBe("100%");
    // An asset's image is the asset (TCK-xfx1).
    await image.click();
    await expect(page.getByTestId("asset-viewer")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("asset-viewer")).toHaveCount(0);
    await expect(page.getByTestId("md-lightbox")).toHaveCount(0);
    await diagramLoaded(page);
    await page.locator('[data-testid="md-diagram"] img').first().click();
    await expect(page.locator('[data-testid="md-lightbox"] img')).toHaveAttribute("src", /^data:image\/svg\+xml/);
    await page.keyboard.press("Escape");
  });

  test("asset images and diagrams in a comment and a question: detail tabs and the inbox", async ({ page }) => {
    await page.goto(r(`${p.base}/MDR/t/MDR-0001?tab=comments`));
    await expect(page.locator('[data-testid="comment-row-text"] img.md-img')).toHaveAttribute(
      "src",
      r(PNG_URL),
    );

    await page.goto(r(`${p.base}/MDR/t/MDR-0001?tab=questions`));
    // TCK-paa6: a context-less question splits after its first sentence,
    // so the image and the diagram render in the panel's context block.
    const text = page.getByTestId("q-context").first();
    await expect(text.locator("img.md-img")).toHaveAttribute("src", r(PNG_URL));
    await expect(text.getByTestId("md-diagram")).toBeVisible();

    // TCK-t8a2: the inbox's panel shows the same split context.
    await page.goto(`${p.base}/MDR/q`);
    const inbox = page.getByTestId("inbox-panel").getByTestId("q-context");
    await expect(inbox.locator("img.md-img")).toHaveAttribute("src", r(PNG_URL));
    await expect
      .poll(() => inbox.locator("img.md-img").evaluate((el) => (el as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);
    await expect(inbox.getByTestId("md-diagram")).toBeVisible();
  });
});
