
## As built (2026-11-24)

- SPEC 0.9.46; no CLI, route, schema or `MD_FMT_VERSION` change. Components in `spa/src/components/assets/`, the queue in `spa/src/lib/assetUpload.svelte.ts`, remove-with-undo in `assetRemoval.svelte.ts`.
- Differences from the mockup: the versions list shows the actor, not "via web/CLI" (not recorded); its git hint is `git log -- '*/<ID>-*/assets/<file>'`; the sandbox note drops "Use Open in new tab to download"; the undo toast is the app's own, bottom right; the viewer's tools wrap on a phone.
- The text editor stays open after Save, keeps a BOM and CRLF, and locks a file that is not UTF-8. Its HTML preview is a sandboxed `srcdoc`.
- A name clash is checked against the rows on screen; one the page has not seen yet gets the server's `-2`.
- Not covered: the browser's Back button discards unsaved text edits without asking (the router cannot cancel a popstate; SPEC §7 says so). e2e ran on Chromium only.
- Also fixed: a peek closed and reopened before its step back landed lost the second open; a tap on a phone's row menu could hit a sheet item; viewer targets under 40 px on a phone.
- For TCK-xfx1: `uploadQueue(code, ticket).add(file, {name?, live?, replaces?})` returns an item whose `result` resolves to the asset row (with `reference`) and rejects on a cancel, a dismiss or the first failure; `clipboardName(file)`; the panel's window paste skips editable targets and `defaultPrevented` events.
