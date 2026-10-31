---
id: TCK-0115
title: Inbox focus hands over to the next row after approving a mid-list question
status: done
theme:
release:
created: 2026-10-31T06:15:36Z
modified: 2026-10-31T06:18:28Z
closed: 2026-10-31T06:18:28Z
status_changed: 2026-10-31T06:18:28Z
revision: d0b37d16785c6b94
blocks: []
related: []
---

# Description

In the questions inbox, approving a question that is not the first row moved the keyboard focus to the top row instead of the row after it. The e2e test `TCK-0100: inbox keyboard` (`e2e/questions.spec.ts`) failed every run because of this.

Cause: `focusIndex` (where the focus sat, used to hand it over when the focused row leaves the view) was only written by the effect that watches the visible list. That effect reads `focusId` untracked, so moving focus with `j`/`k` or a click never updated `focusIndex`; the handover used a stale position (usually 0).

Fix: `focusRow` records the row's index whenever it moves focus. Component test added for a three-row inbox (approve the middle row → focus lands on the third).
