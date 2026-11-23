## Design
One middleware around the whole router (`server/mod.rs` `router()`), so the API, the SSE feed and the static files share it. It runs before any handler, so a refused request opens no project and writes nothing.

1. **Host (every method).** Take the `Host` header, or the URI authority. Accept `127.0.0.1`, `localhost` and `[::1]`, with **any port** (an SSH forward or the Vite proxy changes the port), compared case-insensitively. Anything else, or none, is refused. Parse the authority properly: no prefix matching (`localhost.evil.example`, `127.0.0.1.evil.example`, `localhost@evil.example`). This closes rebinding.
2. **Origin (every method but GET, HEAD and OPTIONS).** When present it must equal `http://` + the request's `Host`. Absent is allowed: curl and scripts send none, and browsers always send it on these methods. `null` is refused (sandboxed documents, the asset viewer's `sandbox` CSP included). Comparing with `Host` also refuses another local app (`http://localhost:3000`), which `Sec-Fetch-Site` would call same-site.
3. **Refusal:** 403 in the house error envelope, naming the rejected header and the accepted forms. Pick the code with the SPEC §7 edit: there may be no fitting `ErrorKind` today.

Not chosen: requiring `Content-Type: application/json`. It leaves rebinding open and breaks scripts and the raw-bytes asset upload.

## Check
- `just dev`: Vite proxies `/api` to 127.0.0.1:7878 (`spa/vite.config.ts:33`). With the default `changeOrigin: false`, `Host` and `Origin` should both name the dev server and match; verify it in a browser.
- `TICKET_SERVE_SLOW_MS` and the e2e fixture already use `127.0.0.1:<port>`.
- **Behavior change:** a reverse proxy or tunnel that forwards its own hostname (Tailscale serve, caddy) now gets 403. TCK-vrm8 must bring the allowlist; say so in the CHANGELOG.

## Tests (`tests/server`)
- Foreign, missing and look-alike hosts: 403 on `/`, `/api/health`, a project GET, and the SSE feed.
- `127.0.0.1`, `localhost` and `[::1]`, with the real port and another: accepted.
- POST, PATCH, PUT and DELETE with a foreign `Origin`, `null`, and `http://localhost:<other port>`: 403, and database and mirror unchanged.
- The same writes with a matching `Origin`, and with none: accepted. Include a raw-bytes asset upload.

## Contract
SPEC §7 (new paragraph) with a version bump and a CHANGELOG line in the same commit. No CLI or golden change expected.

## Done
`just check`, `cargo test --features embeddings` and `just e2e` green.


## As built (2026-11-23)
- `server/guard.rs`, outermost layer. Code `forbidden` (HTTP-only). Repeated `Host` or `Origin`, and a request target naming another server, are refused.
- The Vite assumption above was wrong: the string shorthand implies `changeOrigin: true`, which made every dev-server write a 403. `spa/vite.config.ts` now sets it to false; checked in Chromium.
- Checked in real Chromium: cross-site POST and a rebinding page planted tickets on the old binary, none on the new one. Safari and Firefox not tried.
