// Asset fixtures for the viewer specs (TCK-97s7): one small, valid file
// per kind — a real PNG and PDF the browser can render, a diagram, a
// markdown page — written into a directory for `ticket asset add`.

import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { deflateSync } from "node:zlib";

const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc(bytes: Buffer): number {
  let c = 0xffffffff;
  for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type: string, data: Buffer): Buffer {
  const head = Buffer.alloc(4);
  head.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const tail = Buffer.alloc(4);
  tail.writeUInt32BE(crc(body));
  return Buffer.concat([head, body, tail]);
}

/** An RGB gradient PNG, `width` × `height`. */
export function gradientPng(width: number, height: number): Buffer {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // truecolor
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y += 1) {
    const row = y * (width * 3 + 1);
    raw[row] = 0; // filter: none
    for (let x = 0; x < width; x += 1) {
      raw[row + 1 + x * 3] = Math.round((x / width) * 200) + 40;
      raw[row + 2 + x * 3] = Math.round((y / height) * 120) + 90;
      raw[row + 3 + x * 3] = 220;
    }
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** A one-page PDF with a line of text (xref offsets computed). */
export function onePagePdf(text: string): Buffer {
  const stream = `BT /F1 24 Tf 72 720 Td (${text.replace(/[()\\]/g, "\\$&")}) Tj ET`;
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
  ];
  let out = "%PDF-1.4\n";
  const offsets: number[] = [];
  objects.forEach((body, index) => {
    offsets.push(out.length);
    out += `${index + 1} 0 obj\n${body}\nendobj\n`;
  });
  const xref = out.length;
  out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
  for (const offset of offsets) out += `${String(offset).padStart(10, "0")} 00000 n \n`;
  out += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(out, "latin1");
}

export const SAMPLE_SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120" viewBox="0 0 240 120">
  <rect x="10" y="10" width="220" height="100" rx="14" fill="#2563eb"/>
  <circle cx="60" cy="60" r="28" fill="#fbbf24"/>
  <text x="150" y="68" font-family="sans-serif" font-size="22" fill="#fff" text-anchor="middle">logo</text>
</svg>
`;

export const SAMPLE_HTML = `<!doctype html>
<html><head><style>
body{font:15px/1.5 -apple-system,Segoe UI,Helvetica,Arial,sans-serif;margin:0;color:#1f2328;background:#fff}
header{display:flex;gap:8px;padding:14px 20px;border-bottom:1px solid #e5e7eb}
header span{flex:1;height:6px;border-radius:3px;background:#e5e7eb} header span.on{background:#2563eb}
main{padding:22px 28px} h1{font-size:22px;margin:0 0 4px} p{color:#6b7280;margin:0 0 18px}
.plans{display:grid;grid-template-columns:repeat(auto-fit,minmax(140px,1fr));gap:12px}
.plan{border:1px solid #e5e7eb;border-radius:10px;padding:14px} .plan.sel{border:2px solid #2563eb;background:#eff6ff}
</style></head><body>
<header><span class="on"></span><span class="on"></span><span></span></header>
<main><h1>Choose a plan</h1><p>Step 2 of 3 — a mockup asset.</p>
<div class="plans"><div class="plan"><b>Starter</b><br>$0</div><div class="plan sel"><b>Team</b><br>$12</div><div class="plan"><b>Business</b><br>$29</div></div>
<p><a href="https://example.com/">an outbound link</a></p></main>
</body></html>
`;

export const SAMPLE_MD = `# Release notes

A **markdown** asset, rendered by the tracked renderer.

- one
- two \`code\`

| a | b |
|---|---|
| 1 | 2 |

\`\`\`mermaid
graph LR
  Notes-->Diagram
\`\`\`

![the gradient](assets/gradient.png)
`;

export const SAMPLE_MMD = `graph TD
  Upload[Upload] --> Detect{Detect kind}
  Detect -->|image| Thumb[Thumbnail]
  Detect -->|html| Sandbox[Sandboxed iframe]
  Detect -->|text| Code[Code view]
`;

export const SAMPLE_JSON = `{"name":"ticket","kinds":["image","svg","html","markdown","mermaid","json","pdf","text","other"],"nested":{"ok":true,"n":9}}\n`;

export const SAMPLE_TXT = `ticket serve · KITE · http://127.0.0.1:7878
GET /api/projects/KITE/tasks 200 3ms
GET /api/projects/KITE/tasks/KITE-0001/assets/a-7k2m9xq 200 1ms
`;

/** Write one file per kind into `dir`; returns the filenames in order. */
export function writeKindFiles(dir: string): string[] {
  const files: Array<[string, string | Buffer]> = [
    ["gradient.png", gradientPng(480, 300)],
    ["logo.svg", SAMPLE_SVG],
    ["mockup.html", SAMPLE_HTML],
    ["notes.md", SAMPLE_MD],
    ["flow.mmd", SAMPLE_MMD],
    ["data.json", SAMPLE_JSON],
    ["spec.pdf", onePagePdf("A one-page PDF asset")],
    ["server.log.txt", SAMPLE_TXT],
    ["blob.bin", Buffer.from([0x00, 0x01, 0x02, 0xff, 0xfe, 0x00, 0x10, 0x20])],
  ];
  for (const [name, body] of files) writeFileSync(join(dir, name), body);
  return files.map(([name]) => name);
}
