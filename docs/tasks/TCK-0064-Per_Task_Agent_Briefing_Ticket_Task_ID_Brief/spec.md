## Goal

One command, `ticket task <ID> brief`, that compiles a ticket's title/meta, description, spec, questions (open + answered), links, open comments, and a report-back footer into one paste-ready markdown prompt for any agent; one server route `GET /api/tasks/{id}/brief` reusing the same Rust renderer; one "copy briefing" button on the SPA detail page. ticket stays a tracker — no execution engine, no worktrees, no agent invocation. Draws only from fields that exist today; NO acceptance criteria (that is TCK-0065's field — the renderer must not reference it).

## Ground truth (verified)

- Per-ticket subcommands live in `TaskIdCommand` (crates/ticket/src/cli/mod.rs:460-517); two-stage parse means a new leaf auto-appears in `live_command_paths()` (cli/mod.rs:703-727). Dispatch match in `run_task` (main.rs:169-270); read-only precedent = `Links` → `cmd_links` (main.rs:193).
- Command-core pattern: `cmd_*` env wrapper + `*_with(resolved, …)` core; read-only commands run no import_pass, emit no events (show/links/question list are precedents).
- FROZEN CONTRACTS that must move in the same diff: the `Task` doc-comment command list (cli/mod.rs:105-113), the `TaskTarget` doc-comment list (cli/mod.rs:418-424), the SKILL.md fence (crates/ticket/src/skill/SKILL.md; test-enforced BOTH directions by tests/skill.rs:559-608), SPEC §6 tree line + CHANGELOG.
- Goldens: scripts/check-goldens.sh:41-56 — any diff touching tests/golden/ needs a changed line matching `^[+-].*MD_FMT_VERSION` in render/mod.rs. Additive-surface pattern (new goldens + new marker paragraph in the MD_FMT_VERSION doc comment, value stays `1`) satisfies it without a version bump (TCK-0013/0015/0016 precedent). Goldens bless via `BLESS=1 cargo test --test render_golden` from the deterministic fixture (tests/common/mod.rs:45-56; renders must be clock/env/absolute-path free — fixture rule common/mod.rs:3-10).
- Fixture TCK-0006 = full case (desc+spec, full relations, open q-000001/q-000002, answered q-000003, resolved q-000004, open c-000001, closed c-000002); TCK-0005 = minimal.
- Data seams: `resolved.store.get_ticket`, `ticket_link_entries` (task/mod.rs:937-939), `list_questions` + `QuestionFilter` (store/questions.rs:174-216), `ticket_comments_for_show`; renderers `render::question_block` (render/mod.rs:418-453) and `render::comment_block` (render/mod.rs:255-275) reused verbatim; `render::links_view` inline form (render/mod.rs:737-756); mirror dir name `<ID>-<slug>` logic lives in `crate::sync` — reuse, don't re-derive.
- Server: API-only GET precedent `/tasks/{id}/chain` → `task_chain` (server/api.rs:1363-1376), a 6-line `respond_with` over the CLI core; `json_payload` = the same bytes `--json` prints; house headers ride `json_response` (api.rs:203-213).
- SPA: Detail already caches show/desc/spec/questions (spa/src/routes/Detail.svelte:75-105); query cache invalidation prefix-matches scope-stripped keys, so a `/api/tasks/<id>/brief` key rides the existing `/api/tasks/<id>` prefix sweeps (Detail.svelte:240,451-453,601-604) with zero new wiring.

## Design

- D1 — CLI leaf `ticket task <ID> brief`, no flags, read-only (no import pass, no events), exit 0/1. `--json` carries `data = {id, revision, brief}` (brief = markdown string verbatim) — the `desc get` `{target,hash,content}` pattern.
- D2 — New module `crates/ticket/src/brief.rs`: `cmd_brief` + `brief_with(resolved, id)`; registered in lib.rs. (task/mod.rs is already 1361 lines; render module must not make store calls.)
- D3 — Renderer `render::task_brief(...)` — pure function over injected data (ticket, links, open/answered QuestionViews, resolved ids, open comments, mirror-relative dir). Deterministic: no clock, no env, no absolute paths.
- D4 — Markdown format is a NEW frozen surface; `MD_FMT_VERSION` stays `1` with a new marker paragraph in its doc comment ("TCK-0064's brief is a brand-new additive surface"). Same diff: goldens brief-full.md + brief-minimal.md, SPEC §6 line, CHANGELOG entry, the two help doc-comment lists, SKILL.md fence.
- D5 — Content policy. INCLUDED: id, title, status/theme/release/priority meta, created/modified dates, revision, relative mirror dir, full description (`(no description)` inline when empty), full spec, open questions (full, `question_block` verbatim), answered questions (full, with `> **Answer**` quote), resolved questions collapsed to an id line, links (inline form `kind: ID (Title…)`, titles truncated at INLINE_TITLE_WIDTH, empty kinds omitted), OPEN comments (`comment_block` verbatim), fixed 4-line report-back footer. EXCLUDED: acceptance criteria (TCK-0065), closed/removed comments, resolved question bodies, desc/spec hashes, absolute paths, a `generated:` wall-clock line (golden determinism), other tickets' content, similar/sync state. Section-omission rule: every optional `##` section is omitted entirely when empty (show/comments additive convention); DECIDED: open comments are included — unaddressed human feedback is context an agent needs (closed feedback excluded keeps the brief tight).
- D6 — Soft-deleted tickets refuse via `require_live` (task/mod.rs:1151): same NotFound envelope as `similar`; `task <ID>` show remains the tombstone reader.
- D7 — Server `GET /api/tasks/{id}/brief` mounted after the chain route: `respond_with(&state, &headers, move |resolved| brief::brief_with(resolved, &id))`. Route/CLI byte parity by construction. (Rejected: client-side composition — links arrive as id arrays without titles, format would drift from Rust.)
- D8 — SPA: `taskBrief(id)` in spa/src/api/tasks.ts + `TaskBriefData` in types.ts; `useQuery` keyed `projectKey(code, /api/tasks/<id>/brief)` in Detail.svelte; `Copy brief` button (`data-testid="copy-brief"`, disabled until loaded) in the read-view footer `.bar` next to Edit; `navigator.clipboard.writeText(brief)` + existing toast idiom (`briefing copied`).

## Output format (literal — goldens pin the full case from fixture TCK-0006)

First line `# Brief · <ID> — <title>` (deliberately distinct from show's `# <ID> · <title> [STATUS]`). Meta line mirrors show conventions (`· priority: <word>` only when set; absent theme/release render `-`), then created/modified/revision + `mirror: docs/tasks/<dir>/`. Sections: `## Description`, `## Spec`, `## Open questions`, `## Answered questions` (each question = `question_block` bytes verbatim; answered adds `> **Answer** (<date>): <text>`), resolved collapsed to one line, `## Links` (`blocks:`/`blocked-by:`/`related:` lines, empty kinds omitted), `## Open comments` (`comment_block` verbatim), fixed footer:

## Reporting back

- start: `ticket task <ID> move doing`
- ask: `ticket task <ID> question add` (JSONL on stdin); `question resolve <qid>` after acting on an answer
- record: `ticket task <ID> spec append` for plan notes
- finish: `ticket task <ID> move done`

DECIDED: footer wording as written — adjustable now, golden churn later, so veto before implement lands.

## Test plan

- render_golden.rs: `brief_full_is_pinned` (TCK-0006 → tests/golden/brief-full.md) + `brief_minimal_is_pinned` (TCK-0005 → brief-minimal.md); extend the two-connections byte-identical test with brief. BLESS once, commit goldens + MD_FMT_VERSION marker together.
- New tests/brief_commands.rs (in-process cores, task_commands.rs Sandbox pattern): empty desc → `(no description)`; empty spec → section absent; zero questions/links/comments → sections absent; answered question renders `> **Answer**`; deleted ticket → NotFound envelope; unknown id → NotFound; determinism (two runs byte-identical).
- tests/cli_tree.rs: `brief` parses, and `["TCK-0001","brief","--json"]` still parses.
- tests/skill.rs goes green only once SKILL.md fence gains the verb (existing coverage enforces it).
- tests/api.rs: `brief_route_returns_the_rendered_brief` — 200 with data.brief containing title/desc/question id; unknown id → 404 not-found envelope; `cache-control: no-store` present.
- SPA (cd spa && npm test): mock GET /api/tasks/<ID>/brief; button disabled until query lands; click copy-brief → clipboard receives exact brief string; toast shows `briefing copied`.

## Risks

- Help bytes + SKILL.md fence change — contract edits this ticket owns; skill sync test makes forgetting SKILL.md impossible.
- Golden determinism: no generated-timestamp/absolute-path temptations.
- Renderer scope creep: every section is contract forever — footer copy freezes at implement.
- SPA invalidation relies on the /api/tasks/<id> prefix sweep — true today, pinned by the detail test.
- Bundle budget: one API fn + one button — negligible vs 300 KB gate.

## Sizing

M. One commit per house rule; review order within the diff: (1) CLI+contract (cli/main/brief.rs/render/goldens/SKILL.md/SPEC), (2) server route + test, (3) SPA button + test.
