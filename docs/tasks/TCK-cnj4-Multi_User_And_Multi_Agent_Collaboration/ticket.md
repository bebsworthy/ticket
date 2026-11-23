---
id: TCK-cnj4
was: TCK-0127

title: Multi-user and multi-agent collaboration

status: done
closed: 2026-11-23T09:01:27Z
status_changed: 2026-11-23T09:01:27Z

theme: mirror-sync

release:

created: 2026-11-13T07:27:43Z

blocks: []

related: [TCK-mawc]

parent:

rank:
---

# Description

Make ticket work when several people (separate clones) or several agents (git worktrees) share one repository. Today the design assumes one user: the per-checkout SQLite DB is authoritative and uncommitted, and the committed markdown mirror carries only part of the data in a merge-hostile format.

Review findings (2026-11-13), grouped:

- **Data that never travels between clones:** comments and questions are DB-only (`questions.md` is never imported); `blocks`/`related` are never imported or adopted; custom themes are DB-only, so adopting a themed ticket conflicts; `deleted:` is ignored, so tombstones resurrect on adoption.
- **Guaranteed git conflicts:** every write rewrites the adjacent `modified:`/`revision:` lines; both sides append to `history:`; the single shared `_board.md` conflicts on every drag; title renames `git mv` the directory (rename/modify, rename/rename).
- **IDs:** per-checkout counters collide across clones; TCK-m1gx only detects, and a manual renumber leaves dangling references.
- **Resolution and freshness:** only whole-file keep-file/keep-db; pulled tickets aren't adopted until `ticket sync`; the SSE watcher watches only the DB; a branch checkout auto-imports old state into the DB.
- **Worktrees (TCK-5j2x redirect):** every agent's mirror writes pile up uncommitted in the main checkout, never reach the agent's branch, and run concurrent `git mv` against main's index.
- **No coordination:** last-write-wins, no `expect_revision`, no claim or assignee, no actor; shortcodes must be unique in the registry.

Design principles (decided):

- **The committed files are the source of truth** for everything shared; the DB becomes a local cache and index. Assets already work this way.
- **Zero-config:** no behavior knobs in `config.toml`. The file layout must merge cleanly with plain git (no volatile lines; `merge=union` for append-only files, set in the committed `.gitattributes`).
- **The custom merge driver is an extra convenience**, installed by `ticket init`, never required.
- **Hash IDs via a one-shot migration**: every repo using ticket is on this machine. It goes first, so the layout work builds on it.

Comparable prior art: beads (steveyegge/beads) v0.20–0.50: JSONL, a merge driver, hash IDs, a stale-import guard, a sync branch, atomic claims.

Rollout (2026-11-13 review):

- TCK-f1th first (lock, no more `git mv`), then TCK-17w7 (the ID migration).
- Land TCK-1qtv, TCK-sdzx and TCK-an1q together and run one catch-up `ticket sync` per repo, so the format changes in one commit instead of three.
- Agent worktrees keep the TCK-5j2x redirect, so their mirror writes still land uncommitted in the main checkout (accepted for now). A per-worktree database is evaluated in TCK-23gt.

- TCK-23gt (ADR 0003, docs/adr/0003-per-worktree-database.md): per-worktree database evaluated — no-go; agent worktrees keep the TCK-5j2x redirect. Its follow-ups (TCK-j36d and the adoption/questions.md/empty-DB/init tickets) fix clone-merge defects found along the way.
