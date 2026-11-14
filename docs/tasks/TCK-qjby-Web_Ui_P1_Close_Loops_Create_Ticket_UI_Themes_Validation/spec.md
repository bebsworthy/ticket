Implements docs/ux-review-web-ui.md §7 phase 1 (TCK-02ew).
- G1: global create affordance -> inline composer (title/theme/status), uses existing taskCreate()
- T1: Themes new-theme form validates client-side on submit; slug preview; no idle CLI error (--slug leak)
- D1: single colored status control on Detail header; remove sidebar duplicate
Acceptance: create/move/edit/answer flows all completable from web alone; screenshots verified; e2e green.
