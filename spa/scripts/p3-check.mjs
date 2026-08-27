// P3 acceptance (TCK-0035): board dots + height, empty states, detail
// read-default + sync disclosure, inbox inline actions — screenshots.
import { chromium } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const base = "http://127.0.0.1:7878";
const out = "../shots/p3";
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
const fail = (m) => {
  console.error("FAIL:", m);
  process.exitCode = 1;
};

// 1 · board: dots present on card + header; workspace fills viewport
await page.goto(`${base}/KITE`, { waitUntil: "domcontentloaded" });
await page.getByTestId("board").getByRole("heading", { name: /todo/ }).waitFor();
console.log(
  "header dots:",
  await page.locator('[data-testid="board-column"] h2 .hdot').count(),
  "| card dots:",
  await page.locator('[data-testid="ticket-card"] .head .dot').count(),
);
if ((await page.locator('[data-testid="ticket-card"] .head .dot').count()) < 10)
  await fail("card dots missing");
await page.screenshot({ path: join(out, "board.png") });

// 2 · filtered empty state names the filter and offers clear
await page.getByTestId("filter-text").fill("zzzz");
await page.getByTestId("board-empty").waitFor();
const text = (await page.getByTestId("board-empty-text").innerText()).replace(/\s+/g, " ");
console.log("empty text:", JSON.stringify(text));
if (!text.includes("zzzz")) await fail("filtered-empty does not name the query");
await page.screenshot({ path: join(out, "empty-filtered.png") });
await page.getByRole("button", { name: "clear filters" }).click();

// 3 · detail read-default + disclosure; edit mode one click away
await page.goto(`${base}/KITE/t/KITE-0003`, { waitUntil: "domcontentloaded" });
await page.getByTestId("editor-read").waitFor();
if ((await page.locator('[data-testid="editor-source"]').count()) !== 0)
  await fail("source textarea visible in read mode");
await page.getByTestId("open-questions-count").click();
if ((await page.getByTestId("questions-tab").count()) !== 1) await fail("fact button did not jump to Questions tab");
await page.screenshot({ path: join(out, "detail-questions.png") });
await page.getByTestId("tab-desc").click();
const summary = page.getByTestId("sync-summary");
await summary.click();
if ((await page.getByTestId("sync-probe").isVisible()) === false) await fail("sync probe not revealed");
await page.screenshot({ path: join(out, "detail-sync-open.png") });

// edit round-trip
await page.getByTestId("editor-edit").click();
await page.getByTestId("editor-source").waitFor();
await page.getByTestId("editor-done").click();
await page.getByTestId("editor-read").waitFor();
console.log("edit round-trip ok");

// 4 · inbox: views segmented, inline expand + approve visible for open row w/ suggestions (q-000002 open has none → use KITE-0005's q-000003? it has no suggestions either; answer inline instead)
await page.goto(`${base}/KITE/q`, { waitUntil: "domcontentloaded" });
await page.getByTestId("inbox-view-open").waitFor();
console.log("open rows:", await page.locator('[data-testid="inbox-row"]').count());
const anyRow = page.locator('[data-testid="inbox-row"]').first();
await anyRow.getByRole("button").first().click(); // the ▸ expander
await page.waitForTimeout(200);
await page.screenshot({ path: join(out, "inbox-expanded.png") });
// answered view reachable
await page.getByTestId("inbox-view-answered").click();
await page.waitForTimeout(300);
console.log("answered rows:", await page.locator('[data-testid="inbox-row"]').count());

// 5 · themes used-first grouping
await page.goto(`${base}/KITE/themes`, { waitUntil: "domcontentloaded" });
await page.getByTestId("themes-unused-toggle").waitFor();
console.log("unused toggle:", await page.getByTestId("themes-unused-toggle").innerText());
await page.screenshot({ path: join(out, "themes.png") });

await browser.close();
console.log("P3-SCRIPT-DONE exit=", process.exitCode ?? 0);
