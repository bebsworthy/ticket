// Bundle budget gate (spec "Acceptance plumbing"; TCK-hg07 rewrite):
// INITIAL JS <= 300 KB gzip over the BUILT output in
// ../crates/ticket/spa/dist — protects the "local tool feels instant"
// requirement.
//
// "Initial" = the module entry `index.html` names plus every chunk it
// STATICALLY imports, followed transitively (what the browser must fetch
// before the app runs). Lazy chunks (`import("./x.js")` — mermaid and its
// diagram modules) are reported separately and never count toward the
// budget, but:
//   - a `mermaid` chunk in the initial set fails the gate (the renderer
//     must stay a lazy chunk), and
//   - total JS (initial + lazy) has a 2 MB gzip ceiling that catches
//     accidental growth.
//
// Run AFTER `npm run build` (`npm run check:bundle`); wired into the
// justfile SPA gate and CI. Exit 1 with the numbers when over budget.

import { gzipSync } from "node:zlib";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, posix, resolve } from "node:path";

const BUDGET_BYTES = 300 * 1024;
const TOTAL_CEILING_BYTES = 2 * 1024 * 1024;
const dist = resolve(process.cwd(), "..", "crates", "ticket", "spa", "dist");
const assetsDir = join(dist, "assets");

const fail = (message) => {
  console.error(`bundle-budget: ${message}`);
  process.exit(1);
};

let jsFiles;
try {
  jsFiles = readdirSync(assetsDir).filter((name) => name.endsWith(".js"));
} catch {
  fail(`no ${assetsDir} — run \`npm run build\` first`);
}
if (jsFiles.length === 0) fail(`no JS chunks in ${assetsDir}`);

// Sanity: the dist must be a REAL build (an index.html referencing the
// hashed entry), not a placeholder.
const index = readFileSync(join(dist, "index.html"), "utf8");
if (index.includes('name="ticket-spa" content="placeholder"')) fail("index.html is the placeholder page");
const entries = [...index.matchAll(/<script\b[^>]*\btype="module"[^>]*\bsrc="\/?(assets\/[^"]+\.js)"/g)].map(
  (match) => match[1],
);
if (entries.length === 0) fail("index.html names no module entry under assets/");

/**
 * The relative specifiers a chunk imports STATICALLY: `import … from "x"`,
 * bare `import "x"` and `export … from "x"`. A dynamic `import("x")`
 * never matches (the specifier must follow `import`/`from` directly, not
 * a parenthesis).
 */
function staticImports(source) {
  const found = new Set();
  const patterns = [
    /(?:^|[;\n}\s])import\s*(?:[\w$*{},\s]+?\s*from\s*)?["'](\.{1,2}\/[^"']+)["']/g,
    /(?:^|[;\n}\s])export\s*(?:\*(?:\s*as\s*[\w$]+)?|\{[^}]*\})\s*from\s*["'](\.{1,2}\/[^"']+)["']/g,
  ];
  for (const pattern of patterns) {
    for (const match of source.matchAll(pattern)) found.add(match[1]);
  }
  return found;
}

const initial = new Set();
const queue = [...entries];
while (queue.length > 0) {
  const rel = queue.shift();
  if (initial.has(rel)) continue;
  const full = join(dist, rel);
  if (!existsSync(full)) fail(`${rel} is imported but missing from dist`);
  initial.add(rel);
  for (const spec of staticImports(readFileSync(full, "utf8"))) {
    queue.push(posix.normalize(posix.join(posix.dirname(rel), spec)));
  }
}

const sizeOf = (name) => {
  const raw = readFileSync(join(assetsDir, name));
  return { name, raw: raw.length, gzip: gzipSync(raw, { level: 9 }).length };
};
const rows = jsFiles.map(sizeOf);
const initialRows = rows.filter((row) => initial.has(`assets/${row.name}`));
const lazyRows = rows.filter((row) => !initial.has(`assets/${row.name}`));
const sum = (list, field) => list.reduce((total, row) => total + row[field], 0);
const kb = (bytes) => `${(bytes / 1024).toFixed(1)} KB`;

console.log("initial chunks (entry + static imports):");
for (const row of initialRows) {
  console.log(`  ${row.name}  ${row.raw.toLocaleString()} B raw / ${kb(row.gzip)} gzip`);
}
const initialGzip = sum(initialRows, "gzip");
console.log(
  `initial JS: ${sum(initialRows, "raw").toLocaleString()} B raw / ${kb(initialGzip)} gzip ` +
    `(budget ${kb(BUDGET_BYTES)} gzip)`,
);
const lazyGzip = sum(lazyRows, "gzip");
console.log(
  `lazy JS: ${lazyRows.length} chunks, ${sum(lazyRows, "raw").toLocaleString()} B raw / ${kb(lazyGzip)} gzip` +
    (lazyRows.length > 0
      ? ` (largest: ${[...lazyRows]
          .sort((a, b) => b.gzip - a.gzip)
          .slice(0, 3)
          .map((row) => `${row.name} ${kb(row.gzip)}`)
          .join(", ")})`
      : ""),
);
const totalGzip = initialGzip + lazyGzip;
console.log(`total JS: ${kb(totalGzip)} gzip (ceiling ${kb(TOTAL_CEILING_BYTES)} gzip)`);

const eagerMermaid = initialRows.filter((row) => /mermaid/i.test(row.name));
if (eagerMermaid.length > 0) {
  fail(`mermaid must stay lazy — initial chunk(s): ${eagerMermaid.map((row) => row.name).join(", ")}`);
}
if (initialGzip > BUDGET_BYTES) {
  fail(`initial JS OVER by ${kb(initialGzip - BUDGET_BYTES)} gzip — trim before landing`);
}
if (totalGzip > TOTAL_CEILING_BYTES) {
  fail(`total JS OVER the ceiling by ${kb(totalGzip - TOTAL_CEILING_BYTES)} gzip — accidental growth?`);
}
console.log("bundle-budget: OK");
