## Today
- `server/api.rs`: `ASSET_CSP_DOCUMENT` (`default-src 'none'`, inline styles, `data:` images and fonts) is chosen per kind in `asset_response_headers`. Its comment says byte-exact: the tests assert it.
- `AssetViewer.svelte`: HTML is an `<iframe sandbox="">` on the byte route. SVG is an `<img>`, which never loads external resources whatever the policy. `previewDocument` repeats the CSP for the unsaved text in the editor.

## Server
- `?remote=1` on the byte route (`{aid}` and by-name) serves a second policy for **HTML and SVG only**: the same, plus `https:` in `style-src`, `font-src` and `img-src`. Not `http:`. No scripts; `sandbox` and `frame-ancestors 'self'` stay. Other kinds ignore the flag, and the default stays byte-identical.
- `no-referrer` and `no-store` stay.

## Viewer
- A "Load remote content" button beside the sandbox note, for HTML and SVG assets. It reloads the preview from `?remote=1`; an SVG moves from `<img>` to the same sandboxed iframe.
- Remembered per asset **and content** (sha), in memory only, as `loadedRemote` in `lib/markdown/render.ts` does: a replaced asset asks again, and so does a reload.
- Show the button only when the text may reference something remote; if telling is unreliable, always show it.
- Out of scope: the editor's preview of unsaved text stays strict, so typing never triggers a request. Embeds and cards in markdown are unchanged.

## Tests and done when
- Rust: both policies byte-exact, per kind, with and without the flag; by-name and id routes agree.
- Playwright: no request leaves before the click; styles load after it; a script in the HTML never runs, remote or inline; a replaced asset asks again; SVG.
- SPEC §7 (Assets, Asset viewer) with a version bump, CHANGELOG. `just check`, `just e2e` and `just e2e-release` green.
- Resolve q-9tnevh7 and q-xe88nre.
