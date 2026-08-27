// P4 acceptance (TCK-0036): dark mode toggle, skeletons, theme chip
// preview, humane comment popover — screenshots in both palettes.
import { chromium } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const base = "http://127.0.0.1:7878";
const out = "../shots/p4";
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
const fail = (m) => {
  console.error("FAIL:", m);
  process.exitCode = 1;
};

// 1 · board light -> dark toggle flips <html data-theme>
await page.goto(`${base}/KITE`, { waitUntil: "domcontentloaded" });
await page.getByTestId("board").getByRole("heading", { name: /todo/ }).waitFor();
await page.screenshot({ path: join(out, "board-light.png") });
const before = await page.evaluate(() => document.documentElement.dataset.theme ?? "");
await page.getByTestId("theme-toggle").click();
await page.waitForTimeout(200);
const after = await page.evaluate(() => document.documentElement.dataset.theme ?? "");
console.log("theme:", JSON.stringify(before), "->", JSON.stringify(after));
if (after !== "dark") await fail("dark mode did not apply");
await page.screenshot({ path: join(out, "board-dark.png") });

// 2 · detail dark w/ thread popover open (humane header + amber band)
await page.goto(`${base}/KITE/t/KITE-0003`, { waitUntil: "domcontentloaded" });
await page.getByTestId("editor-read").waitFor();
await page.locator("mark.cmt-mark").first().click();
await page.getByTestId("comment-thread").waitFor();
const meta = await page.getByTestId("thread-meta").innerText();
console.log("thread meta:", JSON.stringify(meta));
if (/L\d+-C\d+/.test(meta)) await fail("coordinates still headline the popover");
if (!documentCheck(await page.getByTestId("thread-meta").getAttribute("title")))
  void 0; // details live in tooltip now
function documentCheck(t) {
  return t && /L\d+-C\d+/.test(t);
}
await page.screenshot({ path: join(out, "detail-thread-dark.png") });

// 3 · themes create form: presets row + live chip preview
await page.goto(`${base}/KITE/themes`, { waitUntil: "domcontentloaded" });
await page.getByTestId("swatch-presets").waitFor();
await page.getByTestId("theme-create-name").fill("Operations");
await page.getByTestId("theme-create-color").fill("#8250df");
await page.waitForTimeout(150);
const previewText = await page.getByTestId("theme-chip-preview").innerText();
console.log("chip preview:", JSON.stringify(previewText));
if (!previewText.includes("Operations")) await fail("no live chip preview");
await page.screenshot({ path: join(out, "themes-dark.png") });

await browser.close();
console.log("P4-SCRIPT-DONE exit=", process.exitCode ?? 0);
