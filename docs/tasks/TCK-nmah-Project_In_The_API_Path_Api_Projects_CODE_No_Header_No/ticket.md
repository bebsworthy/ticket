---
id: TCK-nmah

title: 'Project in the API path — /api/projects/{CODE}/…, no header, no default-project fallback'

status: done
closed: 2026-11-15T00:02:29Z
status_changed: 2026-11-15T00:02:29Z

theme: web-ui

release:

created: 2026-11-14T19:06:35Z

blocks: []

related: [TCK-2fpe, TCK-ej25]

parent:

rank:
---

# Description

**Bug (2026-11-14).** On `/TCK/t/TCK-7v8m`, clicking an asset opens `/api/tasks/TCK-7v8m/assets/a-000002` in a new tab and answers `{"ok":false,"error":{"code":"not-found","message":"ticket TCK-7v8m not found in project BRL …"}}`.

**Root cause.** The API selects the project only from the `X-Ticket-Project` header (`crates/ticket/src/server/api.rs` `project_code`; the SPA injects it in `spa/src/api/envelope.ts`). A browser navigation — `<a href>` (AssetsPanel.svelte:183 "open", :275 lightbox "Open in new tab") or an `<img src>` — sends no custom header, so the server falls back to its **primary** project (the one `ticket serve` started in: BRL here). Every non-primary project's asset bytes URL is broken; inline images embedded in markdown are likely affected the same way.

**Fix direction.**
- `assetBytesUrl` carries the project in the URL (e.g. `?project=TCK`), and the server accepts it as a fallback for the header on the bytes route (header wins when both are present and must agree — or refuse a mismatch).
- Optionally: when no project is given, infer it from the ticket id's shortcode prefix before falling back to the primary (ids are project-prefixed).
- Audit every other URL the browser fetches without `request()` (asset images in MarkdownView, brief/copy links, downloads, SSE already handled?) for the same gap.

**Tests.** API test: two registered projects, primary ≠ the asset's project; GET bytes with `?project=` → 200, without → today's behavior or id inference. Playwright: open an asset from a non-primary project in a new tab.
