Implements docs/ux-review-web-ui.md §7 phase 3 (TCK-02ew).
- B1: status dot on cards/column headers (existing --tk-status-*)
- B2: columns fill viewport height; closed-group rows reuse card width
- B3: distinct empty states (new project vs filtered-empty w/ clear action); hide zero closed sub-columns
- D2: hashes/sync folded into quiet disclosure; relative times; linked rows gain status dots
- D3: header question/comment counts become clickable badges
- D4: read-by-default doc view; explicit edit mode (split editor retained while editing); h2 demotion
- Q1: Questions inbox expandable rows w/ approve/answer/resolve inline; Open vs Answered views
- T2: themes used-first grouping, drop empty description column, name·slug cell, count links to board filter
Acceptance: density up, duplication down (dup map cleaned); walkthrough screenshots verified; e2e green.
