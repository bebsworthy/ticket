---
id: TCK-5gvt
was: TCK-0125

title: 'Gate the SPA on svelte-check; clear its 82 errors'

status: done
closed: 2026-11-12T21:28:11Z
status_changed: 2026-11-12T21:28:11Z

theme:

release:

created: 2026-11-12T21:28:05Z

blocks: []

related: []

parent:

rank:
---

# Description

svelte-check never ran in any gate (npm run check was tsc only, which can't read .svelte files), so 82 errors accumulated: 72 from the loosely typed mountInto test helper, the rest in Board/Detail/CommentableDoc (one real: the composer's catch path crashed when the composer was closed mid-request). Fix them, make mountInto generic over the component's props/exports, and run svelte-check --fail-on-warnings as part of npm run check (so just check-spa and CI).
