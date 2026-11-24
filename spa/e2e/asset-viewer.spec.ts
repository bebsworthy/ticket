// Asset viewer e2e (TCK-97s7) against a SPAWNED hermetic server: one
// asset of every kind (assetFiles.ts) opened from the assets panel, the
// hostile HTML/SVG cases (nothing written, no top navigation — in the
// viewer and opened in a new tab), the 1 MiB truncation of a 5 MiB text,
// live dark re-theming, Rendered / Source, ←/→ with `?asset=` following,
// the deep link, Download's `download=1`, no Referer on any viewer
// request, and no horizontal scroll at phone width.

import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page, type Request } from "@playwright/test";
import { settle, trackWrites, useProject } from "./fixture.ts";
import { writeKindFiles } from "./assetFiles.ts";

test.describe.configure({ mode: "serial" });

interface Row {
  id: string;
  filename: string;
  kind: string;
}

test.describe("asset viewer (spawned server, hermetic temp project)", () => {
  const p = useProject("AVW", () => {
    cli(["task", "new", "Every kind"]); // AVW-0001
    cli(["task", "new", "Hostile assets"]); // AVW-0002
    cli(["task", "new", "Big text"]); // AVW-0003
    for (const name of writeKindFiles(p.dir)) cli(["task", r("AVW-0001"), "asset", "add", join(p.dir, name)]);

    // A script that would write a comment and navigate the top window.
    const attack = (tag: string) =>
      `fetch("/api/projects/AVW/tasks/${r("AVW-0002")}/comments",{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({body:"${tag}"})});` +
      `try{top.location="/AVW?pwned=${tag}"}catch(e){};location.href="/AVW?pwned=${tag}-self";`;
    writeFileSync(
      join(p.dir, "hostile.html"),
      `<!doctype html><html><body><h1>hostile</h1><script>${attack("html")}</script>` +
        `<img src="x" onerror='${attack("html-onerror")}'></body></html>\n`,
    );
    writeFileSync(
      join(p.dir, "hostile.svg"),
      `<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" onload='${attack("svg-onload")}'>` +
        `<script>${attack("svg-script")}</script><rect width="100" height="100" fill="red"/></svg>\n`,
    );
    cli(["task", r("AVW-0002"), "asset", "add", join(p.dir, "hostile.html")]);
    cli(["task", r("AVW-0002"), "asset", "add", join(p.dir, "hostile.svg")]);

    // 5 MiB of text lines.
    const line = "0123456789 the quick brown fox jumps over the lazy dog 0123456789\n";
    writeFileSync(join(p.dir, "big.log"), line.repeat(Math.ceil((5 * 1024 * 1024) / line.length)));
    cli(["task", r("AVW-0003"), "asset", "add", join(p.dir, "big.log")]);
  });
  const { cli, r } = p;

  async function rows(ticket: string): Promise<Row[]> {
    const body = await (await fetch(`${p.base}/api/projects/AVW/tasks/${r(ticket)}/assets`)).json();
    return body.data.assets as Row[];
  }
  async function idOf(ticket: string, filename: string): Promise<string> {
    const found = (await rows(ticket)).find((row) => row.filename === filename);
    if (!found) throw new Error(`no asset ${filename} on ${ticket}`);
    return found.id;
  }

  const viewer = (page: Page) => page.getByTestId("asset-viewer");
  const body = (page: Page) => viewer(page).getByTestId("asset-viewer-body");

  async function openRow(page: Page, id: string): Promise<void> {
    const rest = page.getByTestId("asset-show-all"); // the list collapses past eight
    await expect(page.getByTestId("asset-list")).toBeVisible();
    if ((await rest.count()) > 0 && (await rest.getAttribute("aria-expanded")) === "false") await rest.click();
    await page.getByTestId(`asset-open-${id}`).click();
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", id);
  }

  test("every kind previews from its panel row; Esc closes and refocuses the row", async ({ page }) => {
    const referers: string[] = [];
    page.on("request", async (request: Request) => {
      if (!/\/assets\/a-/.test(request.url())) return;
      const referer = (await request.allHeaders())["referer"];
      if (referer !== undefined) referers.push(`${request.url()} ← ${referer}`);
    });
    await page.goto(r(`${p.base}/AVW/t/AVW-0001`));
    await expect(page.getByTestId("asset-list")).toBeVisible();
    const all = await rows("AVW-0001");
    expect(all.map((row) => row.kind).sort()).toEqual(
      ["html", "image", "json", "markdown", "mermaid", "other", "pdf", "svg", "text"],
    );
    const by = (kind: string) => all.find((row) => row.kind === kind)!;

    // image
    await openRow(page, by("image").id);
    const img = body(page).locator("img.av-img");
    await expect.poll(() => img.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(480);
    await expect(img).toHaveAttribute("referrerpolicy", "no-referrer");
    await page.keyboard.press("Escape");
    await expect(viewer(page)).toHaveCount(0);
    await expect(page.getByTestId(`asset-open-${by("image").id}`)).toBeFocused();
    await expect(page).toHaveURL(r(`${p.base}/AVW/t/AVW-0001`));

    // svg — an <img>, rendered
    await openRow(page, by("svg").id);
    const svg = body(page).locator("img.av-svg");
    await expect.poll(() => svg.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(240);
    await page.keyboard.press("Escape");

    // html — sandboxed frame showing the page
    await openRow(page, by("html").id);
    const frame = body(page).locator("iframe");
    await expect(frame).toHaveAttribute("sandbox", "");
    await expect(page.frameLocator('[data-testid="asset-viewer-body"] iframe').locator("h1")).toHaveText("Choose a plan");
    await page.keyboard.press("Escape");

    // markdown — rendered, with its embedded diagram and asset image
    await openRow(page, by("markdown").id);
    await expect(body(page).locator('[data-testid="av-markdown"] h1')).toHaveText("Release notes");
    await expect(body(page).locator('[data-testid="md-diagram"] img')).toBeVisible();
    await expect.poll(() => body(page).locator("img.md-img").evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(480);
    await page.keyboard.press("Escape");

    // mermaid
    await openRow(page, by("mermaid").id);
    const diagram = body(page).locator('[data-testid="av-diagram"] img');
    await expect(diagram).toHaveAttribute("src", /^data:image\/svg\+xml/);
    await expect.poll(() => diagram.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
    await page.keyboard.press("Escape");

    // json — pretty-printed
    await openRow(page, by("json").id);
    await expect(body(page).locator("pre code")).toContainText('"nested": {\n    "ok": true');
    await page.keyboard.press("Escape");

    // pdf — the browser's viewer in an unsandboxed frame
    await openRow(page, by("pdf").id);
    const pdf = body(page).locator("iframe.av-pdf");
    await expect(pdf).toBeVisible();
    expect(await pdf.getAttribute("sandbox")).toBeNull();
    await page.keyboard.press("Escape");

    // text
    await openRow(page, by("text").id);
    await expect(body(page).locator("pre code")).toContainText("GET /api/projects/KITE/tasks 200");
    await page.keyboard.press("Escape");

    // other — the file card with Download
    await openRow(page, by("other").id);
    await expect(body(page).getByTestId("av-card")).toContainText("blob.bin");
    await expect(body(page).getByTestId("av-card-download")).toBeVisible();
    await page.keyboard.press("Escape");

    await settle(page);
    expect(referers).toEqual([]);
  });

  test("a viewer closed as it opened does not close the next one", async ({ page }) => {
    const [first, second] = await rows("AVW-0001");
    await page.goto(r(`${p.base}/AVW/t/AVW-0001`));
    await openRow(page, first!.id); // the lazy chunk is loaded
    await settle(page);
    await page.keyboard.press("Escape");
    await expect(viewer(page)).toHaveCount(0);
    // Esc from the dialog's own focus: no frame in between.
    await page.evaluate(() => {
      const close = (event: FocusEvent): void => {
        const dialog = event.target as HTMLElement;
        if (dialog.dataset.testid !== "asset-viewer-dialog") return;
        document.removeEventListener("focusin", close);
        queueMicrotask(() => {
          dialog.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
        });
      };
      document.addEventListener("focusin", close);
    });
    await page.getByTestId(`asset-open-${first!.id}`).click();
    await settle(page);
    await expect(viewer(page)).toHaveCount(0);
    await openRow(page, second!.id);
    // Set after the press and longer than Bits' 10 ms, so it runs after it.
    await page.evaluate(() => new Promise((done) => setTimeout(done, 20)));
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", second!.id);
  });

  test("←/→ step with the query following; Rendered / Source; deep link; unknown id ignored", async ({ page }) => {
    const all = await rows("AVW-0001");
    await page.goto(r(`${p.base}/AVW/t/AVW-0001`));
    await openRow(page, all[0]!.id);
    await expect(page).toHaveURL(new RegExp(`\\?asset=${all[0]!.id}$`));
    await expect(viewer(page).getByTestId("asset-viewer-pos")).toHaveText(`1 of ${all.length}`);
    await page.keyboard.press("ArrowLeft"); // no wrapping
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", all[0]!.id);
    await page.keyboard.press("ArrowRight");
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", all[1]!.id);
    await expect(page).toHaveURL(new RegExp(`\\?asset=${all[1]!.id}$`));
    await viewer(page).getByTestId("asset-viewer-next").click();
    await expect(page).toHaveURL(new RegExp(`\\?asset=${all[2]!.id}$`));

    // Rendered / Source on the html asset.
    const html = all.find((row) => row.kind === "html")!;
    while ((await page.getByTestId("asset-viewer-dialog").getAttribute("data-asset")) !== html.id) {
      await page.keyboard.press("ArrowRight");
    }
    await viewer(page).getByTestId("asset-viewer-source").click();
    await expect(body(page).locator("pre code")).toContainText("<!doctype html>");
    await expect(body(page).locator("iframe")).toHaveCount(0);
    await viewer(page).getByTestId("asset-viewer-rendered").click();
    await expect(body(page).locator("iframe")).toHaveCount(1);

    // Back closes (the open pushed one entry); the URL loses ?asset=.
    await page.goBack();
    await expect(viewer(page)).toHaveCount(0);
    await expect(page).toHaveURL(r(`${p.base}/AVW/t/AVW-0001`));

    // Deep link.
    const mmd = all.find((row) => row.kind === "mermaid")!;
    await page.goto(r(`${p.base}/AVW/t/AVW-0001?asset=${mmd.id}`));
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", mmd.id);
    await viewer(page).getByTestId("asset-viewer-close").click();
    await expect(viewer(page)).toHaveCount(0);
    await expect(page).toHaveURL(r(`${p.base}/AVW/t/AVW-0001`));

    // An unknown (or legacy-shaped) id is ignored.
    await page.goto(r(`${p.base}/AVW/t/AVW-0001?asset=a-nosuch1`));
    await expect(page.getByTestId("asset-list")).toBeVisible();
    await settle(page);
    await expect(viewer(page)).toHaveCount(0);
  });

  test("Download sends download=1 and saves the file", async ({ page }) => {
    const id = await idOf("AVW-0001", "notes.md");
    await page.goto(r(`${p.base}/AVW/t/AVW-0001?asset=${id}`));
    await expect(viewer(page)).toBeVisible();
    const [download] = await Promise.all([
      page.waitForEvent("download"),
      viewer(page).getByTestId("asset-viewer-download").click(),
    ]);
    expect(download.url()).toMatch(new RegExp(`/assets/${id}\\?v=[0-9a-f]{8}&download=1$`));
    expect(download.suggestedFilename()).toBe("notes.md");
  });

  test("hostile HTML and SVG run nothing — in the viewer and in a new tab", async ({ page }) => {
    const context = page.context();
    const writes: string[] = [];
    const navigations: string[] = [];
    context.on("request", (request) => {
      const url = new URL(request.url());
      if (url.searchParams.has("pwned")) navigations.push(url.href);
      if (url.pathname.startsWith("/api/") && request.method() !== "GET" && request.method() !== "HEAD") {
        writes.push(`${request.method()} ${url.pathname}`);
      }
    });
    const pageWrites = trackWrites(page);
    const htmlId = await idOf("AVW-0002", "hostile.html");
    const svgId = await idOf("AVW-0002", "hostile.svg");
    const detail = r(`${p.base}/AVW/t/AVW-0002`);

    await page.goto(detail);
    await openRow(page, htmlId);
    await expect(page.frameLocator('[data-testid="asset-viewer-body"] iframe').locator("h1")).toHaveText("hostile");
    await settle(page);
    await page.keyboard.press("ArrowRight");
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", svgId);
    const svg = body(page).locator("img.av-svg");
    await expect.poll(() => svg.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(100);
    await settle(page);
    await expect(page).toHaveURL(new RegExp(`/AVW/t/${r("AVW-0002")}\\?asset=${svgId}$`));

    // Opened top-level: the server's CSP sandbox keeps scripts off.
    for (const id of [htmlId, svgId]) {
      await page.keyboard.press(id === htmlId ? "ArrowLeft" : "ArrowRight");
      await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", id);
      const [popup] = await Promise.all([context.waitForEvent("page"), viewer(page).getByTestId("asset-viewer-open").click()]);
      await popup.waitForLoadState("load");
      await settle(page);
      expect(new URL(popup.url()).pathname).toBe(r(`/api/projects/AVW/tasks/AVW-0002/assets/${id}`));
      await popup.close();
    }

    expect(writes).toEqual([]);
    expect(pageWrites()).toEqual([]);
    expect(navigations).toEqual([]);
    const comments = await (await fetch(r(`${p.base}/api/projects/AVW/tasks/AVW-0002/comments`))).json();
    expect(JSON.stringify(comments.data)).not.toMatch(/html|svg/);
  });

  test("a 5 MiB text transfers about 1 MiB and shows the truncation notice", async ({ page }) => {
    const id = await idOf("AVW-0003", "big.log");
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Network.enable");
    const target = new Set<string>();
    // Two counts: what the page got, and what left the network. The second
    // runs late (a chunk's bytes come with a later event), so the stream's
    // cancel leaves its last chunks out for good; a page that is behind
    // makes it the larger one.
    let received = 0;
    let wire = 0;
    let cut: boolean | null = null;
    cdp.on("Network.requestWillBeSent", (event) => {
      if (new URL(event.request.url).pathname.endsWith(`/assets/${id}`)) target.add(event.requestId);
    });
    cdp.on("Network.dataReceived", (event) => {
      if (!target.has(event.requestId)) return;
      received += event.dataLength;
      wire += event.encodedDataLength;
    });
    cdp.on("Network.loadingFinished", (event) => {
      if (target.has(event.requestId)) cut = false;
    });
    cdp.on("Network.loadingFailed", (event) => {
      if (target.has(event.requestId)) cut = event.canceled === true;
    });
    await page.goto(r(`${p.base}/AVW/t/AVW-0003`));
    await expect(page.getByTestId("asset-list")).toBeVisible();
    // Loopback can send megabytes ahead of a loaded page. At this rate what
    // arrives before the cut does not depend on the machine.
    const rate = 2 * 1024 * 1024;
    await cdp.send("Network.emulateNetworkConditions", {
      offline: false,
      latency: 0,
      downloadThroughput: rate,
      uploadThroughput: rate,
    });
    await openRow(page, id);
    await expect(body(page).getByTestId("av-notice")).toHaveText("Showing the first 1 MiB — download for the rest");
    const shown = await body(page).locator("pre code").evaluate((el) => el.textContent?.length ?? 0);
    expect(shown).toBe(1024 * 1024);
    await expect.poll(() => cut).toBe(true); // the transfer's end: nothing is counted after it
    test.info().annotations.push({ type: "bytes received", description: `${received} (${wire} on the wire)` });
    expect(received).toBeGreaterThanOrEqual(1024 * 1024);
    expect(Math.max(received, wire)).toBeLessThan(3 * 1024 * 1024);
    // Still responsive: the dialog answers keys right away.
    await page.keyboard.press("Escape");
    await expect(viewer(page)).toHaveCount(0);
  });

  test("mermaid and markdown previews follow the light/dark switch live", async ({ page }) => {
    await page.emulateMedia({ colorScheme: "light" });
    const all = await rows("AVW-0001");
    const mmd = all.find((row) => row.kind === "mermaid")!;
    const md = all.find((row) => row.kind === "markdown")!;
    await page.goto(r(`${p.base}/AVW/t/AVW-0001?asset=${mmd.id}`));
    const diagram = body(page).locator('[data-testid="av-diagram"] img');
    await expect(diagram).toHaveAttribute("src", /^data:/);
    const light = await diagram.getAttribute("src");
    await page.emulateMedia({ colorScheme: "dark" });
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await expect.poll(() => diagram.getAttribute("src")).not.toBe(light);

    await page.keyboard.press("ArrowLeft"); // the markdown asset precedes the diagram
    await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", md.id);
    const fence = body(page).locator('[data-testid="md-diagram"] img');
    await expect(fence).toHaveAttribute("src", /^data:/);
    const dark = await fence.getAttribute("src");
    await page.emulateMedia({ colorScheme: "light" });
    await expect.poll(() => fence.getAttribute("src")).not.toBe(dark);
  });

  test("phone width: the viewer is full-screen with no horizontal scroll", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const all = await rows("AVW-0001");
    for (const kind of ["html", "text", "image", "json"]) {
      const row = all.find((entry) => entry.kind === kind)!;
      await page.goto(r(`${p.base}/AVW/t/AVW-0001?asset=${row.id}`));
      await expect(page.getByTestId("asset-viewer-dialog")).toHaveAttribute("data-asset", row.id);
      await settle(page);
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
      expect(overflow, kind).toBeLessThanOrEqual(0);
      const box = await page.getByTestId("asset-viewer-dialog").boundingBox();
      expect(box?.width, kind).toBeLessThanOrEqual(390);
    }
  });
});
