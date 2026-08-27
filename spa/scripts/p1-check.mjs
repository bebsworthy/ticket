// P1 acceptance run (TCK-0033): create-from-web end to end, detail pill,
// themes idle-state — screenshots + assertions against the live server.
import { chromium } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const base = "http://127.0.0.1:7878";
const out = "../shots/p1";
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
const fail = (msg) => {
  console.error("FAIL:", msg);
  process.exitCode = 1;
};

// 1 · board -> open composer
await page.goto(`${base}/KITE`, { waitUntil: "domcontentloaded" });
await page.getByTestId("nav-new-ticket").click();
await page.getByTestId("composer-title").waitFor();
await page.screenshot({ path: join(out, "composer-open.png") });

// 2 · create
await page.getByTestId("composer-title").fill("UX P1 smoke — created from the web");
await page.getByTestId("composer-theme").selectOption("ux");
await page.getByTestId("composer-submit").click();
try {
  await page.getByText("created KITE-0015").waitFor({ timeout: 5000 });
} catch {
  await fail("no created-toast for KITE-0015");
}
try {
  const card = page.locator('[data-testid="board-column"][data-status="todo"]', {
    hasText: "KITE-0015",
  });
  if ((await card.count()) === 0) await fail("KITE-0015 not on todo column");
} catch (e) {
  await fail(String(e));
}
await page.screenshot({ path: join(out, "created.png") });

// 3 · detail: colored status pill present; sidebar dupe gone
await page.goto(`${base}/KITE/t/KITE-0003`, { waitUntil: "domcontentloaded" });
await page.getByTestId("header-status").waitFor();
if ((await page.getByTestId("meta-status").count()) !== 0) await fail("sidebar meta-status still rendered");
const style = await page.locator(".status-pill").getAttribute("style");
console.log("pill style:", style);
await page.screenshot({ path: join(out, "detail-pill.png") });

// 4 · themes: at-rest form shows neutral hint, never a red CLI error
await page.goto(`${base}/KITE/themes`, { waitUntil: "domcontentloaded" });
await page.getByTestId("theme-create-name").waitFor();
const preview = await page.getByTestId("theme-slug-preview").innerText();
console.log("idle preview:", JSON.stringify(preview));
if (/--slug|cannot derive/.test(preview)) await fail("CLI error leaks at rest");
await page.screenshot({ path: join(out, "themes-idle.png") });

await browser.close();
console.log("P1-SCRIPT-DONE exit=", process.exitCode ?? 0);
