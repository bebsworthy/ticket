// The raster icons, drawn from their SVG sources (TCK-r08t):
//   macos/Resources/AppIcon.svg -> AppIcon.icns (needs macOS's iconutil) and
//   spa/public/apple-touch-icon.png; AppIcon-small.svg is the .icns at 32
//   pixels and less, where the tilt and the shadows turn to mud
//   spa/public/favicon.svg      -> favicon.png (for browsers without SVG icons)
// The results are committed, so no build needs a browser. Run it after a
// change to a source: `just icons`.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const resources = join(repo, "macos", "Resources");
const pub = join(repo, "spa", "public");
const appIcon = readFileSync(join(resources, "AppIcon.svg"), "utf8");
const smallIcon = readFileSync(join(resources, "AppIcon-small.svg"), "utf8");
const favicon = readFileSync(join(pub, "favicon.svg"), "utf8");

const browser = await chromium.launch();

/** `svg` at `size` pixels; `crop` leaves out a margin, in viewBox units. */
async function png(svg, size, { crop = 0, background } = {}) {
  const page = await browser.newPage({ viewport: { width: size, height: size }, colorScheme: "light" });
  const full = /viewBox="0 0 (\d+) /.exec(svg)[1] * 1;
  const box = `${crop} ${crop} ${full - 2 * crop} ${full - 2 * crop}`;
  const sized = svg
    .replace(/(<svg[^>]*?) width="\d+" height="\d+"/, "$1")
    .replace(/viewBox="[^"]+"/, `viewBox="${box}" width="${size}" height="${size}"`);
  await page.setContent(`<body style="margin:0;background:${background ?? "transparent"}">
    <style>svg{display:block}</style>${sized}</body>`);
  const shot = await page.screenshot({ omitBackground: background === undefined });
  await page.close();
  return shot;
}

const work = mkdtempSync(join(tmpdir(), "ticket-icons-"));
try {
  const set = join(work, "AppIcon.iconset");
  mkdirSync(set);
  const icon = (pixels) => png(pixels <= 32 ? smallIcon : appIcon, pixels);
  for (const points of [16, 32, 128, 256, 512]) {
    writeFileSync(join(set, `icon_${points}x${points}.png`), await icon(points));
    writeFileSync(join(set, `icon_${points}x${points}@2x.png`), await icon(points * 2));
  }
  execFileSync("iconutil", ["-c", "icns", set, "-o", join(resources, "AppIcon.icns")]);
  // iOS cuts its own corners: the ticket alone, on the plate's blue.
  const ticketOnly = appIcon.replace(/<path d="[^"]+" fill="(url\(#a-(bg|gl)\)|none)"[^>]*\/>/g, "");
  writeFileSync(
    join(pub, "apple-touch-icon.png"),
    await png(ticketOnly, 180, { crop: 100, background: "linear-gradient(#3b9bff,#0550ae)" }),
  );
  writeFileSync(join(pub, "favicon.png"), await png(favicon, 32));
} finally {
  rmSync(work, { recursive: true, force: true });
  await browser.close();
}
