---
id: TCK-rcvp

title: Questions asked by an agent are recorded as asked by the human

status: done
closed: 2026-11-23T18:46:40Z
status_changed: 2026-11-23T18:46:40Z

theme: agent-integration

release:

created: 2026-11-16T20:06:49Z

blocks: [TCK-5yyv]

related: [TCK-3q0b]

parent:

rank:

assignee: claude-orchestrator
---

# Description

## From the report
Seen 2026-11-16: every BRL question shows "asked by Boyd". Agents asked all of them, and the API returns `asked_by: "Boyd"` for each. The UI cannot tell an agent's question from the human's, and the decision-queue mockup (TCK-3q0b) needs that distinction. The direction was an actor with a kind (`human:<name>` / `agent:<name>`), kept as plain text in the event, and the same for answers and resolutions. This is a human decision area, so a question comes before implementation.

## Decided: q-p5xwwzh, option 1 (approved by Boyd, 2026-11-23)
Auto-detect the agent and keep `by` plain text. Not chosen: convention only, and a structured `agent` key in events.

## Investigation (verified 2026-11-16)
- **Resolution** (`crates/ticket/src/actor.rs:3-8, 86-97`): `TICKET_ACTOR` (trimmed, validated by `validate` `:53-84`: one line, no control characters, ≤100 chars), else `git config --get user.name` run in the project root, suffixed `Name (worktree-dir)` inside a linked worktree (`:151-174`), else none.
  - It is cached per root for the process (`:125-149`).
  - `ActorSource::{Process, Fixed}` (`:42-48`). The CLI uses `Process` (`project/resolution.rs:224`), and so does the server (`server/mod.rs:221`, "served writes take the process's actor, like the CLI").
- **Where it lands:**
  - `ResolvedProject::stamp_actor` (`project/resolution.rs:106-112`) is called by every mutation core before it writes.
  - The value goes to the discussion event's `by` key (`discussion.rs:64-73`, a plain `Option<String>`; the key order is `v, eid, at, n, op, id, by`, and `by` is in the eid preimage), to status-history entries, and to `assignee` on `claim` (`actor::require` `:100-110`).
  - The fold copies `by` into `asked_by`/`answered_by`/`resolved_by`/`revised_by`/`edited_by` and `clarify.by` (`discussion.rs:1140-1270`). Those are cached as question columns and emitted in JSON only when known (`questions/mod.rs:1306-1316`).
- **Agents today:**
  - The skill says "set `TICKET_ACTOR` to a name of your own … when several agents share one checkout or git identity" (`src/skill/SKILL.md:155-158`) and "give each implementer its own `TICKET_ACTOR`" (`:349-350`).
  - The managed AGENTS.md/CLAUDE.md block (`project/managed_block.rs`) does not mention it.
  - So an agent records the human's git name. Each agent Bash call is a fresh shell, so an `export` does not persist.
- **The available signal:** Claude Code exports `CLAUDECODE=1` and `CLAUDE_CODE_ENTRYPOINT` into every shell it spawns (observed in this session).
- **Hermeticity:**
  - Rust test children start from `env_clear()` (`tests/common/world.rs:106-137`), so they are safe.
  - Playwright's `hermeticEnv` drops only `TICKET_*` and keeps the rest of the runner's env (`spa/e2e/fixture.ts:40-55`). A run under Claude Code would therefore see `CLAUDECODE=1`.
  - `scripts/e2e-loop.sh` and the dev world (`just dev`) likewise inherit it.
- **Log rules:** `discussion.jsonl` lines are never rewritten, and their `v` is in the eid preimage (`discussion.rs:23-28`, AGENTS.md). Existing "Boyd" lines stay "Boyd"; only new writes change.

## Problem
An agent's ask, answer, resolve, claim and status move are recorded under the human's name. The question UI (TCK-3q0b) cannot show "agent · claude, on behalf of Boyd", and the history cannot say who decided.

## Scope
**In:**
- agent detection in `actor.rs`;
- the `agent:<name> for <principal>` text form;
- `TICKET_AGENT`;
- the server exclusion;
- hermetic env updates;
- the skill and managed-block lines;
- the SPA actor parser and its display on the question surfaces (asked, answered, clarify, edited and resolved lines);
- SPEC §4.1, §4.3, §7 and §9 text.

**Out:**
- rewriting old lines or backfilling attribution (impossible by the log rules);
- a structured event key (option 3);
- per-human identity in the browser (the SPA still writes as the server's actor).

## Design (option 1)
**The text form** (`by`, `assignee`, status history: one grammar):
- `agent:<agent>` when the principal is unknown;
- `agent:<agent> for <principal>` when the git name is known.
- `<agent>` is `[a-z0-9][a-z0-9._-]{0,31}`. `<principal>` is the existing git-derived actor, including its worktree suffix (`agent:claude for Ada (wt-auth)`).
- Anything else is a human name, as today.
- `validate` (`actor.rs:53`) applies to the whole string and its 100-char cap. If the composed form exceeds the cap, the principal is dropped (`agent:claude`), mirroring the worktree-suffix fallback (`:168-173`).

**Resolution order** (`actor::resolve`, `ActorSource::Process`):
1. `TICKET_ACTOR` set: use it verbatim (an `agent:` prefix there is honored as an agent; no composition).
2. Else the agent: `TICKET_AGENT` set and non-empty gives that name (validated against `<agent>`). `TICKET_AGENT` set to empty disables detection. Unset means detect, starting with `CLAUDECODE=1` as `claude`.
   - Add only detectors verified against the harness's documented env, each with a comment naming the source.
   - The list lives in one `const AGENT_MARKERS: &[(&str /*env*/, &str /*value or "*"*/, &str /*agent*/)]`.
3. The principal is `git_actor` (unchanged).
4. The result: an agent and a principal give `agent:<a> for <p>`; an agent alone gives `agent:<a>`; no agent gives the principal (today's behavior).
- It is cached with the git half per root. Detection reads the env once per process.

**The server never detects:**
- New `ActorSource::Server`, set at `server/mod.rs:221`. It resolves `TICKET_ACTOR` and git like `Process` but skips steps 2 and 4: an SPA click is the human.
- If the server's `TICKET_ACTOR` starts with `agent:`, `serve` prints one stderr `warning: TICKET_ACTOR names an agent; web UI writes will be recorded as it` and honors it (explicit beats implicit).

**Hermetic worlds:**
- `spa/e2e/fixture.ts hermeticEnv` sets `TICKET_AGENT=""` after dropping `TICKET_*`.
- `scripts/e2e-loop.sh` and `justfile` `dev`/`dev-env` export `TICKET_AGENT=` likewise.
- `tests/common/world.rs` already clears the env. Add one test with `.env("CLAUDECODE","1")` asserting the composed actor, and one with `TICKET_AGENT=""` asserting the plain name.

**Docs for agents:**
- **Several agents use `TICKET_AGENT`, not `TICKET_ACTOR`** (plan review, 2026-11-23). Today the skill says `TICKET_ACTOR="agent-auth"` for several agents in one checkout, and "give each implementer its own `TICKET_ACTOR`" for streams. `TICKET_ACTOR` is used verbatim, so those agents would still read as humans. `TICKET_AGENT=auth` gives `agent:auth for Ada`: an agent, distinct per implementer, with the human kept.
  - `src/skill/SKILL.md`, rule 1: "Your identity is the detected agent plus your human's git name (`agent:claude for Ada`). Set `TICKET_AGENT=<name>` to a name of your own when several agents share one checkout, or when you are not detected. `TICKET_ACTOR` overrides everything and is used verbatim."
  - `src/skill/SKILL.md`, streams, step 4: "Give each implementer its own `TICKET_AGENT`".
- The managed block (`project/managed_block.rs`) gains one sentence. Its text is pinned: update the expected block in its tests and the installed copies through `ticket init`'s idempotent rewrite, per SPEC §8.

**The SPA:**
- `spa/src/lib/actor.ts` `parseActor(s?: string): { kind: "agent" | "human" | "unknown"; name: string; principal: string | null }`, pure.
- `components/ActorLabel.svelte` renders `agent · claude, on behalf of Boyd`, `agent · claude`, or the plain name.
- It is used wherever an actor is printed: `DecisionPanel.svelte` (asked, answered, clarify), `QuestionOutcome.svelte` (answered by), `QuestionPage.svelte` (edited by), the inbox rows on `/:code/q` and `/q`, the Detail question cards, and comment authors where shown (TCK-0137).
- The panel shows `asked_by` raw today (`DecisionPanel.svelte`): swap it for `ActorLabel`. The macOS app shows no actor, so it does not change.

## Contract impact
- SPEC §4.1 *Actor*: the resolution order with agent detection, `TICKET_AGENT`, the `agent:<a> for <p>` form, and the server exclusion.
- SPEC §4.3 *Actors*: the same strings in `asked_by` and the rest. No new JSON field.
- SPEC §7: the questions surfaces render agent actors as "agent · <a>, on behalf of <p>".
- SPEC §9: the skill and block lines.
- Bump the SPEC version to the next free patch and add a CHANGELOG line, including an upgrade note: "new writes by Claude Code are recorded as `agent:claude for <you>`; set `TICKET_AGENT=` to opt out".
- **No** `LOG_VERSION`, storage schema, `MD_FMT_VERSION` or golden change. `by` stays a string, and goldens use fixed actors.
- The CLI help for `claim`, `next --claim` and `plan claim` (`cli/mod.rs:184,600,678`) says "TICKET_ACTOR, else git config user.name". It stays as written: still true for the principal, and it keeps the help goldens frozen. If review wants it reworded, that diff must move `help-tree.txt` and `MD_FMT_VERSION` together (`scripts/check-goldens.sh`).

## Acceptance criteria
1. With `CLAUDECODE=1` and git `user.name=Ada`, and no `TICKET_ACTOR`: `question add` records `by: "agent:claude for Ada"`, `asked_by` matches, and the markdown block reads ` · by agent:claude for Ada`.
2. `TICKET_ACTOR=x` wins unchanged. `TICKET_AGENT=codex` gives `agent:codex for Ada`. `TICKET_AGENT=` (empty) gives `Ada`.
3. `ticket serve` started with `CLAUDECODE=1` records SPA writes as `Ada`.
4. In a linked worktree: `agent:claude for Ada (wt-auth)`. An over-long composition falls back to `agent:claude`.
5. Existing log lines and eids are byte-identical after the upgrade, and older binaries read new lines without conflict (no new key).
6. The SPA shows "agent · claude, on behalf of Ada" for such questions, and plain names otherwise.
7. Hermetic suites produce identical output whether or not they run under Claude Code.
8. Two implementers following the skill (`TICKET_AGENT=auth`, `TICKET_AGENT=ui`) claim, ask and answer as two different agents, and the SPA shows both as agents.

## Test plan
- **Rust:**
  - `actor.rs` unit tests for the grammar, composition and cap fallback.
  - `tests/cli/…` actor module: the env matrix above via `world.rs` `.env()`.
  - `tests/server`: a served write with `CLAUDECODE=1` in the server env records the git name.
  - The managed-block test updated.
  - `tests/contract` goldens untouched (fixed actors). `help-tree.txt` moves only if the help changes.
- **vitest:** `tests/actor.test.ts` (`parseActor`: agent with and without a principal, a worktree principal, a human, undefined) and an `ActorLabel` render.
- **Playwright:** `hermeticEnv` sets `TICKET_AGENT=""`. One `questions.spec.ts` case seeds a question with `env: { TICKET_AGENT: "claude", TICKET_ACTOR: "" }` (the CLI option `env`, `fixture.ts:65-66`) and asserts the label.
- `scripts/e2e-loop.sh` green (it exercises the actor across clones).

## Gates
- `just check` (goldens included).
- `cargo test --features embeddings`.
- `just e2e`.
- `scripts/e2e-loop.sh target/debug/ticket <tmp>`.
- One commit `feat(TCK-rcvp): record agent actors as agent:<name> for <human>`, with SPEC and CHANGELOG.

## Risks
- **A visible change for agent-made claims:** `assignee` becomes `agent:claude for Ada`, and `ticket next --claim` holders read that way. That is accurate, but plan or claim comparisons between a human and their agent now differ (they were equal as "Ada"). Call it out in the CHANGELOG.
- **Detector drift:** harnesses rename env vars. One table, documented sources, and `TICKET_AGENT` as the escape hatch.
- **A false positive:** a human typing in a terminal launched from inside Claude Code is recorded as the agent. That is acceptable, and `TICKET_AGENT=` opts out.

> File and line references date from 2026-11-16 unless they say otherwise; find the symbol, not the line.
