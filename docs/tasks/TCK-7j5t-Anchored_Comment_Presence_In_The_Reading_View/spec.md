## Goal

Make anchored comments PRESENT in the reading view: today they render as a faint inline highlight plus a ~10px superscript bubble and appear in no list surface (audit F8) — threads are effectively undiscoverable at body sizes.

## Fix

- **Gutter band** — every block hosting an anchored comment's span gets a soft persistent `cmt-band` (inset 3px box-shadow in the new `--tk-comment` token — zero layout shift). One band per block even under overlapping comments; **drifted rows never band** (ADR 0001 §4: notice/marker only); removed rows never band (struck); suspended while the pane is `locked`.
- **Token** — `--tk-comment` alias of `--tk-status-doing` in both theme blocks (a future retheme is one line); `mark.cmt-mark` switches to it; closed (14% muted) and removed (danger) variants keep their existing tokens.
- **Bubble hit area** — the 0.72em `sup.cmt-marker` keeps its visual size but gains an `::after { inset: -8px }` hit area (≥24px target, no line-box shift; `user-select: none` preserved).
- **Per-pane chip + jump** — the READ view's footer bar gains a `threads-count` chipbtn ("2 threads") when the active pane has open threads: counts follow the existing `visibleComments` + `openCommentCount` rules scoped to the pane's target (drifted open rows count; removed excluded; respects the show-removed toggle), ordered by `threadOrder`/`firstThread` (anchor line, then char). Click calls the CommentableDoc handle's new exported `openThreadFor(id)`: scrolls the matching `[data-comment-id]` into view (center) and opens that thread's popover with the open-thread emphasis (`cmt-band-active` on the band block, `cmt-active` on the thread's own marks).

## Scope note

v1 is the READ view only. The edit-session `.bar` is excluded: its preview is `locked` while the pane is dirty (overlays suspended), so a jump target there would be dead whenever it matters most. Edit-session chip is a follow-up.

## Acceptance criteria

- [ ] Two comments on one paragraph → exactly one `cmt-band` block; drifted-only host → no band; locked pane → no band; removed (struck) → no band.
- [ ] Chip hidden at 0 open threads (not-rendered rule), reads "1 thread"/"N threads" otherwise, counts only the active pane's open rows.
- [ ] Chip click scrolls to and opens the FIRST thread in document order; the band lifts to `cmt-band-active` while its popover is open.
- [ ] Closing every open thread removes the chip; the band persists (dimmed marks only).
- [ ] Drifted open rows count in the chip without producing a band.
