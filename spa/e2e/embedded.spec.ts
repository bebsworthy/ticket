// The SHIPPED asset path (TCK-dfx0): a `--release` binary serving the
// rust-embed copy of the SPA — no `TICKET_SPA_DIR` (e2e/fixture.ts drops
// it when `TICKET_E2E_EMBEDDED=1`). Skipped on the normal debug leg, whose
// server reads the dist from disk. In CI (`spa-release` job) the dist has
// been moved away before the run, so a disk read cannot mask a broken
// embed: the absence is asserted first. Locally (`just e2e-release`) the
// freshly built dist stays in place and only the HTTP assertions run. The
// index must be the real build, never the compiled-in placeholder page a
// binary built without the SPA serves (TCK-n1kg).

import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { REPO_ROOT, SPA_DIR, useProject } from "./fixture.ts";

const DIST = join(REPO_ROOT, "crates", "ticket", "spa", "dist");

test.describe("embedded SPA (release binary, no TICKET_SPA_DIR)", () => {
  test.skip(process.env.TICKET_E2E_EMBEDDED !== "1", "release-embed leg only (TICKET_E2E_EMBEDDED=1)");

  test("the server cannot be reading the dist from disk", () => {
    expect(SPA_DIR, "the fixture must not hand the server a TICKET_SPA_DIR").toBeNull();
    test.skip(!process.env.CI, "the dist is only moved away in CI");
    expect(existsSync(DIST), `${DIST} must be absent for this leg`).toBe(false);
  });

  test("index, deep-link fallback and the hashed bundle come from the embed", async ({ request }) => {
    const root = await request.get("/");
    expect(root.status()).toBe(200);
    expect(root.headers()["content-type"]).toBe("text/html");
    expect(root.headers()["cache-control"]).toBe("public, max-age=300");
    const html = await root.text();
    expect(html).toContain('id="app"');
    expect(html).not.toContain('name="ticket-spa" content="placeholder"');

    const deep = await request.get("/KITE/themes");
    expect(deep.status()).toBe(200);
    expect(deep.headers()["cache-control"]).toBe("no-cache");
    expect(await deep.text()).toBe(html);

    const entry = /src="\/(assets\/[^"]+\.js)"/.exec(html)?.[1];
    expect(entry, `no hashed entry script in the embedded index:\n${html}`).toBeTruthy();
    const js = await request.get(`/${entry}`);
    expect(js.status(), entry).toBe(200);
    expect(js.headers()["content-type"]).toBe("text/javascript");
    expect(js.headers()["cache-control"]).toBe("public, max-age=31536000, immutable");
    expect((await js.body()).length).toBeGreaterThan(50_000);

    const css = /href="\/(assets\/[^"]+\.css)"/.exec(html)?.[1];
    expect(css, "no hashed stylesheet in the embedded index").toBeTruthy();
    const style = await request.get(`/${css}`);
    expect(style.status(), css).toBe(200);
    expect(style.headers()["content-type"]).toBe("text/css");

    const icon = await request.get("/favicon.svg");
    expect(icon.status()).toBe(200);
    expect(icon.headers()["content-type"]).toBe("image/svg+xml");
  });
});

// TCK-hg07: the mermaid renderer is a LAZY chunk graph — its dynamic
// imports must resolve against the embed too (hex names fixed at
// generation, every chunk served immutable).
test.describe("embedded SPA: lazy mermaid chunks", () => {
  test.skip(process.env.TICKET_E2E_EMBEDDED !== "1", "release-embed leg only (TICKET_E2E_EMBEDDED=1)");
  const p = useProject("EMD", () => {
    cli(["task", "new", "Embedded diagram"]); // EMD-0001
    cli(["task", r("EMD-0001"), "desc", "set"], { input: "# Diagram\n\n```mermaid\ngraph TD\n  Embed-->Lazy\n```\n" });
  });
  const { cli, r } = p;

  test("a diagram renders from lazily imported, immutable-cached chunks", async ({ page }) => {
    const chunks: Array<{ url: string; status: number; cache: string | undefined }> = [];
    page.on("response", (response) => {
      if (/\/assets\/.*\.js$/.test(response.url())) {
        chunks.push({ url: response.url(), status: response.status(), cache: response.headers()["cache-control"] });
      }
    });
    await page.goto(r(`${p.base}/EMD/t/EMD-0001`));
    const img = page.locator('[data-testid="md-diagram"] img');
    await expect(img).toBeVisible();
    await expect.poll(() => img.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
    await expect(page.getByTestId("md-warnings")).toHaveCount(0);
    expect(chunks.some((chunk) => /mermaid\.core-[0-9a-f]{12}\.js$/.test(chunk.url))).toBe(true);
    for (const chunk of chunks) {
      expect(chunk.status, chunk.url).toBe(200);
      expect(chunk.cache, chunk.url).toBe("public, max-age=31536000, immutable");
    }
  });
});

// TCK-97s7: the asset viewer dialog is a lazy chunk too — opening it must
// fetch that chunk from the embed.
test.describe("embedded SPA: the lazy asset viewer chunk", () => {
  test.skip(process.env.TICKET_E2E_EMBEDDED !== "1", "release-embed leg only (TICKET_E2E_EMBEDDED=1)");
  const p = useProject("EMV", () => {
    cli(["task", "new", "Embedded viewer"]); // EMV-0001
    writeFileSync(join(p.dir, "note.md"), "# Lazy viewer\n\nFrom the embed.\n");
    cli(["task", r("EMV-0001"), "asset", "add", join(p.dir, "note.md")]);
  });
  const { cli, r } = p;

  test("opening an asset loads the viewer chunk, immutable-cached", async ({ page }) => {
    const chunks: Array<{ url: string; status: number; cache: string | undefined }> = [];
    page.on("response", (response) => {
      if (/\/assets\/.*\.js$/.test(response.url())) {
        chunks.push({ url: response.url(), status: response.status(), cache: response.headers()["cache-control"] });
      }
    });
    await page.goto(r(`${p.base}/EMV/t/EMV-0001`));
    await expect(page.getByTestId("asset-grid")).toBeVisible();
    expect(chunks.some((chunk) => /AssetViewerDialog-[0-9a-f]{12}\.js$/.test(chunk.url))).toBe(false);
    await page.locator('[data-testid^="asset-open-"]').first().click();
    await expect(page.getByTestId("asset-viewer").locator("h1")).toHaveText("Lazy viewer");
    const lazy = chunks.find((chunk) => /AssetViewerDialog-[0-9a-f]{12}\.js$/.test(chunk.url));
    expect(lazy, chunks.map((chunk) => chunk.url).join("\n")).toBeTruthy();
    expect(lazy!.status).toBe(200);
    expect(lazy!.cache).toBe("public, max-age=31536000, immutable");
  });
});
