---
id: TCK-0026
title: Anchored commenting UI
status: done
theme: web-ui
release: 3
created: 2026-08-24T18:00:00Z
modified: 2026-08-26T03:13:01Z
closed: 2026-08-26T03:13:01Z
status_changed: 2026-08-26T03:13:01Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-26T03:13:01Z
revision: c68196bcadbde678
blocks: []
related: [TCK-0013]
parent:
---

# Description

The human's comment surface (SPEC §7): select text on the **rendered** description
or spec → floating action → composer quoting the selection → comment stored with
its source anchor (TCK-0013 model). Existing comments render as highlights with
thread popovers; open/closed states; drifted comments show their notice;
close/reopen/edit/remove mirror the CLI's comment ops. Built on the TCK-0022 ADR
choice (including the block-level fallback if that's what the ADR decided).

## Scope

- Selection → anchor (`from/to/src_text`) via the ADR mechanism.
- Composer with quoted context; POST → highlight appears.
- Comment threads per document: anchored highlights, drifted notices,
  close/reopen, edit, remove (soft), `show removed` toggle.
- One `CommentableDoc` component serving the read view and the editor's preview
  pane (TCK-0025); applies to both Description and Spec.

## Acceptance

- A browser selection produces the same anchor the CLI computes for the same
  span (e2e cross-check against TCK-0013 extraction on the canonical doc).
- Highlights survive document edits via re-anchoring (edit spec in CLI →
  highlight moves; text deleted → drifted notice, never hidden).
- Lifecycle ops are SSE-live across tabs; comments still never appear in mirror
  files (parity suite stays green).
