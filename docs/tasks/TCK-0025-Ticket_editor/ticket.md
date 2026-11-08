---
id: TCK-0025
title: Ticket editor
status: done
theme: web-ui
release: 3
created: 2026-08-24T18:00:00Z
modified: 2026-08-26T00:41:11Z
closed: 2026-08-26T00:41:11Z
status_changed: 2026-08-26T00:41:11Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-26T00:41:11Z
revision: e9eb4ee84bff533b
blocks: [TCK-0026]
related: []
parent:
---

# Description

The ticket detail/edit surface (SPEC §7): description & spec editing with live
preview, metadata sidebar (status/theme/release), relations panel, question
summary. Markdown editing in a plain source editor (the ADR editor from
TCK-0022 is for the **commenting** view, not necessarily the editing surface —
this ticket stays source-editor based unless the ADR explicitly recommends
otherwise).

## Scope

- Tabs: Description | Spec | Questions (TCK-0027) with dirty-state guards.
- Source textarea / CodeMirror-lite + live preview split; save = `PUT desc|spec`.
- Metadata sidebar: status select, theme select, release input, dates,
  revision/hash display.
- Relations panel (list + add/remove via picker — shared with TCK-0028).
- 409/`expect` handling: server rejects stale writes? — v1 is last-write-wins
  (SPEC §10); editor guards only within its own session (dirty check on
  route leave, warn on external-change SSE while dirty).

## Acceptance

- Edit + save round-trips byte-exact via API (canonicalization visible: CRLF
  normalized, trailing newline — preview shows post-canonical form).
- External change while editing (CLI write, SSE event): banner "ticket changed
  externally — your draft is untouched; reload to see" (never auto-merge).
- Dirty guard on tab/route switch; keyboard save (⌘S/Ctrl+S).
- Revision/hash display updates after save; spec save shows re-anchored/
  drifted comment counts (TCK-0014 report surfaced).
