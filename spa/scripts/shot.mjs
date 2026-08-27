// Visual review harness (TCK-0033..0036): capture honest pixels of the
// running app WITHOUT the in-app browser layer — plain Playwright
// chromium against `ticket serve`'s built dist.
//
//   node scripts/shot.mjs [port] outdir url1 url2 ...
//
// Defaults: port 7878, outdir ../shots, url = board of the served project.
import { chromium } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";

const argv = process.argv.slice(2);
const port = argv[0] && /^\d+$/.test(argv[0]) ? Number(argv[0]) : 7878;
const rest = /^\d+$/.test(argv[0] ?? "") ? argv.slice(1) : argv;
const outdir = resolve(rest.shift() ?? "../shots");
const targets =
  rest.length > 0
    ? rest
    : [`http://127.0.0.1:${port}/KITE`];

const sizes = [
  { name: "1440", width: 1440, height: 900 },
];

mkdirSync(outdir, { recursive: true });
const browser = await chromium.launch();
for (const target of targets) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await page.goto(target, { waitUntil: "domcontentloaded" });
  await page.waitForTimeout(600);
  const name =
    join(new URL(target).pathname, new URL(target).search)
      .replace(/[^a-zA-Z0-9]+/g, "-")
      .replace(/^-|-$/g, "") || "root";
  await page.screenshot({ path: join(outdir, `${sizes[0].name}-${name || "board"}.png`) });
  console.log(`shot ${target} -> ${outdir}/${sizes[0].name}-${name}.png`);
  await page.close();
}
await browser.close();
