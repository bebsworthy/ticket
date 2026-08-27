// Isolated undo repro (TCK-0034): j → 6 → Undo with full console/pageerror
// tracing and per-column id dumps.
import { chromium } from "@playwright/test";

const base = "http://127.0.0.1:7878";
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
page.on("pageerror", (e) => console.error("PAGEERROR:", e.message));
page.on("console", (m) => {
  if (m.type() === "error") console.log("CONSOLE-ERR:", m.text());
});
page.on("requestfailed", (r) => console.log("REQFAIL:", r.url(), r.failure()?.errorText));

async function columns() {
  return page.evaluate(() =>
    [...document.querySelectorAll("[data-testid='board-column']")].map((col) => ({
      s: col.getAttribute("data-status"),
      ids: [...col.querySelectorAll("[data-testid='ticket-card']")].map((c) => c.getAttribute("data-id")),
    })),
  );
}

await page.goto(`${base}/KITE`, { waitUntil: "domcontentloaded" });
await page.getByTestId("board").getByRole("heading", { name: /todo/ }).waitFor();
await page.keyboard.press("j");
const id = await page.locator('[data-testid="ticket-card"].selected').getAttribute("data-id");
console.log("selected", id);
console.log("before:", JSON.stringify(await columns()));

await page.keyboard.press("6");
await page.getByTestId("board-toast").waitFor();
console.log("moved-to-canceled:", JSON.stringify(await columns()));

await page.getByRole("button", { name: "Undo" }).click();
await page.waitForTimeout(1200);
console.log("after-undo:", JSON.stringify(await columns()));
await browser.close();
