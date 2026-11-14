# Spec — Skill install (local)

Reference: SPEC §8 (install semantics), §9 (skill content), Q-023 (TTY gating),
Q-029 (no marketplace in v1).

## Targets

| Agent | Skill dir | Instruction file |
|---|---|---|
| zcode | `~/.agents/skills/ticket/SKILL.md` | `AGENTS.md` (project root) |
| claude | `<project>/.claude/skills/ticket/SKILL.md` | `CLAUDE.md` (project root) |
| cursor | `<project>/.cursor/skills/ticket/SKILL.md` | `AGENTS.md` |

Path table lives in one module; **verify against current agent conventions at
implementation time** (these move) — the table is config-shaped precisely so it's
cheap to fix. `all` = every row. Existing files never replaced; only the delimited
block is managed.

## Instruction block

```markdown
<!-- ticket:skill:begin (v1) -->
## Ticket — task tracker

This project uses `ticket` (CLI). Track work there, not in chat:
`ticket task <ID>` to read · `ticket task new <title>` to create ·
`ticket task <ID> update` (stdin JSON) to change · ask humans via
`ticket task <ID> question add` (JSONL stdin). Markdown by default, `--json` if
you must parse. Full help: `ticket --help` and every subcommand.
<!-- ticket:skill:end -->
```

Replace-by-delimiters: on install, if begin/end markers exist → replace inner
content + bump version marker; else append at EOF (preceded by blank line).
Removal (`skill uninstall` — small extra, same machinery) strips the block.

## SKILL.md content outline

1. What Ticket is, 3 lines (SPEC §1).
2. Command tree (verbatim §6 — sync test vs clap help output).
3. Output contract: markdown shapes for show/list; envelope for `--json`;
   exit-code table (0/1/2 semantics — SPEC §8, TCK-px0y).
4. Workflow etiquette: create → analyze → `question add` (batch JSONL) → **do not
   poll**; on "answered": `question list --status answered` → act →
   `question resolve`. Spec updates via `spec set`, never edit mirror files.
5. Mirror rule for humans: files are readable, CLI is the write path (M1); M2
   sync semantics.

## Flags & prompting

TTY: prompt per missing decision (agent? instructions?) with defaults; `--yes`
accepts all defaults. Non-TTY: no prompts ever; omitted flags → defaults
(`--agent` from detection heuristics: existing `.claude/` → claude, `.cursor/` →
cursor, else zcode) and a printed summary of choices. Exit 2 hint: `init` and any
command can check `skill installed?` cheaply (instruction block present) and append
`hint: agent skill not installed — run \`ticket skill install\`` to stderr.

## Tests

- Double-install idempotency (byte-compare instruction file).
- Manual edits around the block preserved; block replaced on version bump.
- Non-TTY default selection per heuristic table; `--json` install report.
- Sync test: SKILL.md command list ⊆ `ticket --help` output.
