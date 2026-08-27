// P2 acceptance (TCK-0034): keyboard layer + palette + undo toast,
// screenshots against the live server.
import { chromium } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const base = "http://127.0.0.1:7878";
const out = "../shots/p2";
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
const fail = (msg) => {
  console.error("FAIL:", msg);
  process.exitCode = 1;
};

// 1 · j/k cursor
await page.goto(`${base}/KITE`, { waitUntil: "domcontentloaded" });
await page.getByTestId("board").getByRole("heading", { name: /todo/ }).waitFor();
await page.keyboard.press("j");
await page.keyboard.press("j");
await page.keyboard.press("j");
const selected = page.locator('[data-testid="ticket-card"].selected');
console.log("selected cards after 3x j:", await selected.count());
if ((await selected.count()) !== 1) await fail("selection cursor not unique");
const selectedId = await selected.getAttribute("data-id");
console.log("selected:", selectedId);
await page.screenshot({ path: join(out, "cursor.png") });

// 2 · digit move 6 => canceled, then Undo reverts
const before = await page
  .locator(`[data-testid="ticket-card"][data-id="${selectedId}"]`)
  .locator("xpath=ancestor::section[@data-testid='board-column']")
  .getAttribute("data-status");
await page.keyboard.press("6");
await page.getByTestId("board-toast").waitFor();
const toastText = await page.getByTestId("board-toast").innerText();
console.log("toast:", JSON.stringify(toastText), "| before-status:", before);
if (!toastText.includes("→ canceled")) await fail("no move toast");
await page.screenshot({ path: join(out, "undo-toast.png") });
await page.getByRole("button", { name: "Undo" }).click();
await page.waitForTimeout(600);
const after = await page
  .locator(`[data-testid="ticket-card"][data-id="${selectedId}"]`)
  .locator("xpath=ancestor::section[@data-testid='board-column']")
  .getAttribute("data-status");
console.log("after undo:", after);
if (after !== before) await fail(`undo ended in ${after}, expected ${before}`);

// 3 · '/' focuses find
await page.keyboard.press("/");
const focused = await page.evaluate(() => document.activeElement?.getAttribute("data-testid"));
console.log("'/' focus →", focused);
if (focused !== "filter-text") await fail("/ did not focus find");

// 4 · Escape clears selection
await page.keyboard.press("Escape");
if ((await page.locator('[data-testid="ticket-card"].selected').count()) !== 0)
  await fail("Escape did not clear selection");

// 5 · ⌘K palette + jump
await page.keyboard.press("Control+k");
await page.getByTestId("palette-input").waitFor();
await page.getByTestId("palette-input").fill("nightly search index");
await page.getByTestId("palette-result").first().waitFor({ timeout: 5000 });
await page.screenshot({ path: join(out, "palette.png") });
const target = await page.getByTestId("palette-result").first().getAttribute("data-id");
console.log("palette top hit:", target);
await page.keyboard.press("Enter");
await page.waitForURL("**/t/**");
console.log("landed:", page.url());
if (!page.url().endsWith(`/t/${target}`)) await fail(`palette jump landed wrong: ${page.url()}`);

// 6 · '?' help sheet
await page.goto(`${base}/KITE/themes`, { waitUntil: "domcontentloaded" });
await page.keyboard.press("Shift+Slash"); // '?'
await page.getByTestId("shortcut-help").waitFor();
await page.screenshot({ path: join(out, "help.png") });

await browser.close();
console.log("P2-SCRIPT-DONE exit=", process.exitCode ?? 0);
