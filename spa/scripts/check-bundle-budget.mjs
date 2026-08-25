// Bundle budget gate (spec "Acceptance plumbing"): initial JS <= 300 KB
// gzip over the BUILT output in ../crates/ticket/spa/dist — protects the
// "local tool feels instant" requirement. The SPA has no dynamic imports
// (verified: a single entry chunk), so `assets/*.js` IS the initial JS;
// if code-splitting ever lands, account for entry + eager chunks here.
//
// Run AFTER `npm run build` (`npm run check:bundle`); wired into the
// justfile SPA gate and CI. Exit 1 with the numbers when over budget.

import { gzipSync } from "node:zlib";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";

const BUDGET_BYTES = 300 * 1024;
const dist = resolve(process.cwd(), "..", "crates", "ticket", "spa", "dist");

const assetsDir = join(dist, "assets");
let jsFiles;
try {
  jsFiles = readdirSync(assetsDir).filter((name) => name.endsWith(".js"));
} catch {
  console.error(`bundle-budget: no ${assetsDir} — run \`npm run build\` first`);
  process.exit(1);
}
if (jsFiles.length === 0) {
  console.error(`bundle-budget: no JS chunks in ${assetsDir}`);
  process.exit(1);
}

let totalRaw = 0;
let totalGzip = 0;
const rows = [];
for (const name of jsFiles) {
  const raw = readFileSync(join(assetsDir, name));
  const gzip = gzipSync(raw, { level: 9 }).length;
  totalRaw += raw.length;
  totalGzip += gzip;
  rows.push({ name, raw: raw.length, gzip });
}

for (const row of rows) {
  console.log(
    `  ${row.name}  ${row.raw.toLocaleString()} B raw / ${(row.gzip / 1024).toFixed(1)} KB gzip`,
  );
}
console.log(
  `initial JS: ${totalRaw.toLocaleString()} B raw / ${(totalGzip / 1024).toFixed(1)} KB gzip ` +
    `(budget ${(BUDGET_BYTES / 1024).toFixed(0)} KB gzip)`,
);

// Sanity: the dist must be a REAL build (an index.html referencing the
// hashed entry), not the TCK-0019 placeholder this ticket replaced.
const index = readFileSync(join(dist, "index.html"), "utf8");
if (index.includes("SPA lands in TCK-0023")) {
  console.error("bundle-budget: index.html is still the TCK-0019 placeholder");
  process.exit(1);
}
if (!/assets\/index-[^"']+\.(js|css)/.test(index)) {
  console.error("bundle-budget: index.html does not reference hashed assets");
  process.exit(1);
}

if (totalGzip > BUDGET_BYTES) {
  console.error(
    `bundle-budget: OVER by ${((totalGzip - BUDGET_BYTES) / 1024).toFixed(1)} KB gzip — trim before landing`,
  );
  process.exit(1);
}
console.log("bundle-budget: OK");
