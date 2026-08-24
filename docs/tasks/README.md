# Ticket — Implementation Backlog

This directory is Ticket's own plan, hand-authored in the **mirror format defined by
[SPEC.md](../SPEC.md) §5.2** (dogfooding). Once M1 ships, run `ticket init TCK` here and
migrate these files into the database via the auto-import path (TCK-0017).

Conventions:

- **Shortcode:** `TCK` · IDs zero-padded to 4 · `release N` = milestone N
  (M1→release 1 … M4→release 4).
- **Status:** M1 tickets are `todo` (ready to start); M2–M4 are `backlog`.
- **Dependencies:** encoded as `blocks:` in frontmatter (the blocking ticket carries
  the edge; `blocked-by` is derived — SPEC §4.4).
- `revision` is omitted from frontmatter: it is DB-computed and these files predate
  the database.
- `questions.md` files are absent: no open questions (design fully ratified in
  SPEC v0.3). They appear once the generator (TCK-0010) or questions (TCK-0015) run.

## M1 — Core (release 1): CLI, storage, one-way mirror

| ID | Title | Status | Blocked by |
|---|---|---|---|
| TCK-0001 | Rust workspace and CLI scaffold | todo | — |
| TCK-0002 | SQLite storage layer and schema v1 | todo | 0001 |
| TCK-0003 | Init, project registry and resolution | todo | 0002 |
| TCK-0004 | Ticket CRUD, IDs and lifecycle | todo | 0002, 0003 |
| TCK-0005 | Document hashes and revisions | todo | 0004 |
| TCK-0006 | Description and spec commands | todo | 0004 |
| TCK-0007 | Links between tickets | todo | 0004 |
| TCK-0008 | Theme registry | todo | 0003 |
| TCK-0009 | Markdown output contract and list | todo | 0004 |
| TCK-0010 | Mirror generation (one-way) | todo | 0005 |
| TCK-0011 | Drift detection and sync audit (warn-only) | todo | 0010 |
| TCK-0012 | Skill install (local) | todo | 0003 |

## M2 — Dialogue & sync (release 2)

| ID | Title | Status | Blocked by |
|---|---|---|---|
| TCK-0013 | Comments: model and CLI | backlog | 0005 |
| TCK-0014 | Anchor re-anchoring engine | backlog | 0013 |
| TCK-0015 | Questions: full lifecycle | backlog | 0004 |
| TCK-0016 | Full-text search (FTS5) | backlog | 0004 |
| TCK-0017 | Mirror auto-import | backlog | 0010 |
| TCK-0018 | Conflict resolution and full `ticket sync` | backlog | 0017 |

## M3 — Web UI (release 3)

| ID | Title | Status | Blocked by |
|---|---|---|---|
| TCK-0019 | `serve` command and embedded assets | backlog | 0009 |
| TCK-0020 | JSON API | backlog | 0019 |
| TCK-0021 | SSE change feed | backlog | 0020 |
| TCK-0022 | ADR: anchored-comment editor spike | backlog | 0020 |
| TCK-0023 | SPA foundation | backlog | 0020 |
| TCK-0024 | Kanban board | backlog | 0023 |
| TCK-0025 | Ticket editor | backlog | 0023 |
| TCK-0026 | Anchored commenting UI | backlog | 0022, 0025 |
| TCK-0027 | Q&A panel | backlog | 0015, 0023 |
| TCK-0028 | Themes and links UI | backlog | 0023 |

## M4 — Smarts (release 4)

| ID | Title | Status | Blocked by |
|---|---|---|---|
| TCK-0029 | Embedding runner (optional feature) | backlog | 0004 |
| TCK-0030 | `ticket similar` | backlog | 0029 |
| TCK-0031 | v1 hardening | backlog | 0018, 0030 |

## Themes in use

`core` · `storage` · `cli` · `mirror-sync` · `comments-questions` · `search` ·
`web-ui` · `agent-integration` · `quality`
