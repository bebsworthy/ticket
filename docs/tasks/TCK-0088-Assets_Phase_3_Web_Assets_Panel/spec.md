# Assets phase 3 — web assets panel

Design of record: TCK-0085; blocked by TCK-0087 (byte route + SSE kind).

## Steps

1. **API client** — `spa/src/api/assets.ts` (list/upload bytes/delete/patch
   caption; upload = POST raw bytes with `?filename=`) + `Asset` in
   `types.ts`; query cache keys through `projectKey(code, path)`; SSE `asset`
   kind → task-query invalidation in `events/feed.svelte.ts`.
2. **AssetsPanel.svelte** — Detail-sidebar sibling of SimilarPanel/
   RelationsPanel: thumbnails for inline-allowed images (byte route), icon
   rows otherwise; name, size, sha8, caption; inline caption edit; delete
   with confirm, errors via the existing ConflictError/409 path.
3. **Upload paths** — `+` button (file input), drag-and-drop onto the panel,
   paste handler on the detail pane (`clipboardData.files`) — screenshots
   are the primary case; timestamp fallback name.
4. **Copy-markdown loop** — per-asset button writes
   `![caption](assets/<file>)` to the clipboard; the markdown renderer
   (`spa/src/lib/markdown/`) maps relative `assets/<name>` image srcs to
   `/api/tasks/<id>/assets/<aid>` using the task's asset list (filenames are
   unique per task via the `-2` suffix rule); scheme guard stays intact.
5. **Lightbox** — hand-rolled overlay (Esc / arrow keys / open-in-new-tab);
   NO new dependencies — `check:bundle` ≤ 300 KB gzip must hold.
6. **Tests** — vitest units (URL rewrite, display sanitization, icon map);
   `spa/e2e/assets.spec.ts` on the hermetic fixture server: upload via input
   + paste event → thumbnail → copy-markdown (grant clipboard permissions) →
   delete; mobile project passes.
7. **Build** — `just spa`, commit the byte-deterministic dist; SPEC/CHANGELOG
   same commit.

## Gates

`just check` (types, vitest, real build, budget), full Playwright suite,
`cargo test` untouched legs. Commit: `feat(TCK-0088): …`.
