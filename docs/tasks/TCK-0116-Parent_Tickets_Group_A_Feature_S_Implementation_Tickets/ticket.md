---
id: TCK-0116
title: 'Parent tickets: group a feature''s implementation tickets under it'
status: done
theme: core
release:
created: 2026-11-03T07:36:15Z
modified: 2026-11-03T10:44:49Z
closed: 2026-11-03T10:44:49Z
status_changed: 2026-11-03T10:44:49Z
revision: 4daab564731e15c0
blocks: []
related: [TCK-0056, TCK-0062]
parent:
---

# Description

A feature is filed as one ticket, then split into several implementation tickets during review. Nothing records that grouping today. In the AF project (owner's observation, 3 Nov 2026):

- Slices point back to the feature only through `related` and title wording. AF-0478 "Streaming slice 2…5c" and AF-0103 "MCP gateway 1…7" are examples.
- Some splits carry no link at all. AF-0549's review produced AF-0550…AF-0562, and only one title mentions it.
- `related` is overloaded: "part of this feature" and "see also" look the same. AF-0478 and AF-0502 each have 10+ related tickets.
- Parent status says nothing about the feature. AF-0478 is done (research finished) while its slices continued, and AF-0103 is still backlog with all seven slices done.

**Decision (owner):** a feature is a parent **ticket**, not a separate epic object. The parent already holds the research, spec and questions.

**Model**
- New link kind `parent`, stored once on the child (`parent: <ID>` frontmatter); `children` is derived on read, like `blocks` / `blocked_by`.
- At most one parent per ticket. Setting a new one replaces the old and says so. Cycles are refused (reuse the `reaches` walk). Nesting is allowed; the UI shows direct children only.
- `ticket task new --parent <ID> <title>` and `ticket task <ID> link add|remove parent <OTHER>`.

**Parent status stays manual: warn, never block, never automate (owner).**
- Closing a parent with open children prints a warning (CLI stderr; `data.warnings` in `--json`; exit 0, since 2 stays reserved for drift/sync). It suggests copy-pasteable fixes:
  ```
  warning: AF-0123 closed with 2 open children: AF-0456, AF-0657.
    Reopen it if the feature is incomplete: ticket task AF-0123 move doing
    Or make a child a plain relation:       ticket task AF-0456 link remove parent AF-0123
                                            ticket task AF-0456 link add related AF-0123
  ```
- Closing the last open child prints a note:
  ```
  note: AF-0456 closed — AF-0123 has no open children left (5/5 closed). Close it if the feature is complete: ticket task AF-0123 move done
  ```
- Reopening a child under a closed parent also warns.
- **Open statuses follow the most advanced open child (owner, 3 Nov 2026).** Take the parent's open children; the most advanced status among them (idea < backlog < todo < doing — the board's lane order) is the suggested parent status. When it differs from the parent's open status, a note suggests the move — in either direction:
  ```
  note: AF-0456 moved to doing — its parent AF-0123 is in backlog. Move it to match: ticket task AF-0123 move doing
  ```
  Worked example, parent in backlog:
  - child 1 moved to doing → suggest doing for the parent;
  - child 1 done, child 2 still backlog → suggest backlog (the parent goes back down);
  - child 2 moved to idea → suggest idea;
  - child 3 created as doing (`task new --parent`) → suggest doing.
  
  No open children left → the "close it if complete" note above (suggest `done`, or `canceled` when every child was canceled). A closed parent with an open child is the warning above, not this note.
- **What fires:** every child-side change that moves the suggestion — a status move, a create with `--parent`, a `parent` link added or removed, a child deleted or restored. Moving the parent itself prints nothing; the board badge shows the mismatch instead. A child in an unknown status doesn't count.
- "Closed" means done or canceled. Tombstoned children don't count (same rule as TCK-0093 blockers).
- Bulk moves print one message per parent. If the parent and all its children close in one batch, nothing is printed.
- UI: the same text as a toast after the move, with action buttons ("Reopen AF-0123" / "Close AF-0123" / "Move AF-0123 to doing"). A lasting mismatch badge (parent status ≠ suggested status) on the parent card covers CLI changes and hand edits to the markdown, which never show a toast.

**Surfaces**
- Detail page: a children list with status dots and an n/m done count; a parent chip in the sidebar.
- Board: a parent chip on child cards, a progress line on parent cards, and a `parent=` filter. Grouping by parent as a lens: later.
- Brief: a child's brief gains a `## Parent` section (title, description, spec — size-capped) plus its sibling children with status.
- Ties to the ready queue (TCK-0056 / TCK-0062): "next task in feature X" is the queue scoped to X's children.

**UI breakdown (SPA)**
- **Wire first:** `GET /api/tasks` rows (and `ticket list --json`, one core) gain `parent`, `children_open` / `children_total` and `suggested_status`, following the TCK-0097 badge-field approach, so a board load stays two fetches. Move and create responses carry the parent suggestion in `data.warnings`; the SPA renders that text, so CLI and UI share one server core.
- **TicketCard / list rows (TCK-0112):** a parent chip on children (id, with the parent's title in a tooltip); a progress line on parents (`3/7` + thin bar); a mismatch badge while the parent's status ≠ `suggested_status`. The footer is already crowded (theme, questions, blocked, age), so it needs a design pass.
- **Toasts (`Board.svelte`, `Detail.svelte`):** today a toast holds one action (Undo). A child move needs Undo plus "Move AF-0123 to doing" / "Close AF-0123" / "Reopen AF-0123", so toasts must allow two actions. Bulk moves append one suggestion per parent to the existing summary toast.
- **RelationsPanel (detail page + peek):** a single Parent row (set / change / remove through `relationsPicker`); a Children group with status dots, an `n/m done` heading, the existing fold after five items, and `+ New child`; a one-line mismatch banner on the parent with a one-click fix.
- **NewTicketComposer:** a parent field; `+ New child` opens it with the parent filled in.
- **CardMenu + command palette:** Set parent…, New child, Open parent.
- **Filter:** `parent=<ID>`, kept in the URL. The toolbar row is full, so this may be better as a "show children" link on the parent than another dropdown. Grouping the board by parent: later.
- **Unchanged:** questions page, themes, assets, SSE (link and task events already refetch the lists), bundle budget (no new dependency).
- **Playwright:** chip and progress line, both toast actions, Parent/Children panel, creating a child.

**Contract cost:** schema migration (`STORAGE_SCHEMA_VERSION` bump), CLI tree addition (goldens + `MD_FMT_VERSION`), frontmatter field, SPEC §4/§5.2/§6/§7 and CHANGELOG.

**Later / out of scope:** a one-time pass that suggests parents from existing `related` links plus shared title prefixes, confirmed per ticket. `ticket sync` reporting standing mismatches.
