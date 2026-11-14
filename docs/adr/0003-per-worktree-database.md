# ADR 0003: Per-worktree database for agent worktrees

- **Status:** proposed. **Decision: no-go.** The TCK-0104 redirect (option
  A) stays the default; `TICKET_WORKTREE=local` (option C) stays the
  documented opt-out, unchanged.
- **Date:** 2026-11-14 (experiments run on `main` @ `d4615ff`, debug and
  release builds of that tree)
- **Ticket:** TCK-0139 (parent TCK-0127; follows the TCK-0136 analysis,
  options A/B/C). No product-code or behavior change. SPEC unchanged.

## 1. Context

Under the TCK-0104 redirect, a linked git worktree resolves to the main
checkout's project. Agents share one database. Their mirror writes land
uncommitted in the human's working tree and never ride the agent's branch.
TCK-0136 kept A and asked for a re-evaluation of C once the
merge-friendly layout had landed. C means a per-worktree database, the
committed files as the source of truth, and ticket changes merged back
with the code.

The preconditions have landed: hash ids (TCK-0128), volatile lines
removed (0129), the union-merged `history.log` (0130), `discussion.jsonl`
(0131), links, themes, tombstones and `_purged.log` (0132), `rank:`
(0133), the HEAD guard (0134), the merge driver (0135), the mirror lock
(0136), actor and claims (0137), and the DB-only work plan (0138).
`TICKET_WORKTREE=local` already gives C's mechanics. This ADR therefore
tests the real binary in that mode rather than a mock-up.

The ticket spec poses five questions (§3.1–§3.5). The brief adds
claims/plan, serve/SSE, embeddings, the registry, disk and startup cost,
and the rollout (§3.6–§3.9).

## 2. Decision

**No-go on making the per-worktree database the default.** The layout
work holds up: merges are clean, adoption is automatic, and the HEAD
guard classifies the merge correctly. The blocker is what C takes away,
and it is exactly what the last two tickets built:

1. **Claims stop being atomic across worktrees.** Two worktrees claiming
   one ticket both exit 0. The collision shows up only when the second
   branch merges, as a git conflict on `assignee:`, after the duplicate
   work is done (§3.2). The TCK-0138 plan does not exist in a worktree
   database at all: `plan claim` and `next --stream` exit 1 (`no stream
   "s1" in the plan`). The plan was built for parallel implementers in
   worktrees, so C would remove it from the only place it is used.
2. **The human loses live visibility.** Under A the human's board, the
   Questions inbox and SSE show every agent's moves, comments and
   questions as they happen. Under C they appear at merge, or when the
   human runs a second server or CLI inside each worktree (§3.1, §3.7).
3. **Bootstrap is neither cheap nor safe yet.** A fresh worktree database
   is empty. Its first `ticket sync` adopts the whole task directory, and
   adoption is quadratic: 0.3 s at 140 tickets, 2.8 s at 1,000, 95 s at
   10,000. Worse, a mutation run before that sync succeeds and silently
   hides every unadopted ticket from that database, with no warning
   after the first command (§3.5).

The cost of A that motivated this ticket is uncommitted ticket churn in
the human's tree. It is real but cheap to live with. It is already
serialized (TCK-0136 lock, no `git mv`) and is what the per-ticket commit
convention commits. C trades it for three regressions, two of which
would need a cross-database "coordination store" (a hybrid). That
reintroduces most of A's coupling at a higher implementation cost (§5).

What this evaluation does keep: the experiments found four
merge-correctness defects that hurt **separate clones** today, which is
TCK-0127's other half. They are worth fixing whatever happens to C (§6).
With those fixed and a hybrid coordination store built, C can be
re-evaluated (§5 lists the triggers and a sketch).

## 3. Answers

### 3.1 Agent↔human question loop (spec Q1)

**Dogfood history (read-only copy of the live `.ticket/ticket.db`, schema
11):** 31 questions in 13 batches across 140 tickets. Every batch whose
date the status history covers (6 of 13) was asked while the ticket was
in `backlog` or `todo`. The orchestrator asks at spec time, in the main
checkout. **No batch was asked while a ticket was `doing`.** The other 7
batches predate status history (legacy backfill). Recorded answer
latency: 0, 7, 8, 10, 58 and 152 min (median ≈ 9 min).

The loop that matters here, planning questions, runs in the main checkout
and would be unaffected by C. A mid-task question under C waits for the
merge, or for the human to go to it. Running `cd <worktree>;
TICKET_WORKTREE=local ticket task <ID> question answer …` (or `ticket
serve --port 0` there) writes the agent's own database and
`discussion.jsonl`. It is serialized with the agent by that worktree's
mirror lock, so no new mechanism is needed. **No "push questions now"
path is needed for the observed workflow.** If C is ever revisited, the
cheap path is a main-checkout read of the worktrees' open questions (a
`git worktree list` walk plus a read-only open of each `ticket.db`),
never a cross-database write.

### 3.2 Claims and the plan (spec Q2)

Measured (`e1`, §7.1):

| Step | Option A (redirect) | Option C (`local`) |
|---|---|---|
| Agent in `wt-a` claims KITE-x0dp, then human in main claims it | second claim exit 1 (`already claimed`) — TCK-0137 guarded UPDATE | **both exit 0** (`assignee: Human (wt-a)` on the branch, `assignee: Human` in main) |
| Detection | immediate | at `git merge agent-a`: `ticket merge-file: …ticket.md: conflict in assignee`, merge exit 1. Without the driver, the same line conflicts in plain git |
| After resolving (keep the agent's) | n/a | `history.log` union holds both `doing@…@Human` and `doing@…@Human%20(wt-a)`. Import collapses the repeat, so the second claimer's entry is dropped on regeneration |
| `plan set` in main, then `plan claim s1` in the worktree | `claimed by agent-a`; a second actor gets exit 1 | `error: no stream "s1" in the plan` (exit 1). `ticket plan` shows `no streams` |
| `next --stream s1 --claim` | the current ticket | exit 1, same error |

Quantified: under A the race window is one SQLite statement. Under C it
is the whole branch lifetime. For N agents claiming one ticket, all N
win, and N−1 duplicate implementations are found one merge at a time.
Merge-time detection is reliable (always a conflict, with or without the
driver) but comes too late to coordinate anything.

Options:

- **(a) Accept merge-time detection.** Rejected: it is detection, not
  coordination, and it leaves the plan unusable.
- **(b) Hybrid: claims and the plan in the main checkout's database.**
  Plan tables are DB-only, so `plan_*` reads and writes could open the
  main checkout's `ticket.db` (found the way the redirect finds it).
  But a plan's state is computed from ticket statuses (`plan_view`), and
  under C the statuses live in N databases. Main sees a stream's current
  ticket as `todo` until its branch merges, so `next --stream` would hand
  the same ticket out again. A ticket claim is the `assignee` field,
  which is mirrored. Writing it in main dirties the human's tree (A's
  cost again). If main is dirty in the files the merge touches, git then
  refuses the merge outright (git's standard `Your local changes …
  would be overwritten`; not exercised here). A real hybrid needs a
  separate, unmirrored lease table in main's database, and plan views
  that union that lease table with merged state. That is a new coordination subsystem, not a default flip.

### 3.3 Merge-back cost (spec Q3)

Two agents in two worktrees, each on one ticket. Each runs `sync`
(bootstrap), `claim`, `desc set`, `spec set`, `comment add`, `question
add`, `question answer`, creates a follow-up ticket, then `move done`
and commits. The human works on main in parallel. Both branches then
merge into main (`q3.sh`, §7.2):

| Scenario | Driver on | Driver off |
|---|---|---|
| Disjoint (human edits *other* tickets and reorders `todo`) | 0 conflicted files | 0 conflicted files |
| Contended (human also sets `release` on agent A's ticket, asks a question on it, and reorders `todo` so B's ticket is placed) | **1**: `questions.md` of A's ticket | **2**: `questions.md` of A's ticket, plus B's `ticket.md` (a hunk mixing `rank:` and `assignee:`, which `resolve_rank_markers` only settles when every hunk is `rank:`) |

After the merges (conflicted `questions.md` resolved with `git checkout
--ours`, since it is a regenerated view), the main checkout's next
mutation exits **0**. It adopts the 2 branch-only tickets and imports 6
files (status, history, assignee, desc, spec, discussion). **`ticket sync`
exits 0** (`conflicts: 0 · missing: 0 · extra: 0`). The human's `release`
and question survive next to the agent's status, assignee and answered
question. With the driver off, the aborted contended merge leaves B's
work unmerged until a human resolves the hunk.

Two defects surfaced (§6): `questions.md` conflicts whenever both sides
add discussion events to one ticket, even with the driver. And an
imported close re-stamps `closed:` with the importer's clock (e.g.
`closed: 2026-11-14T05:39:52Z` → `05:39:51Z`), so every merged-back
closed ticket leaves a one-line diff in main.

### 3.4 Branch-only tickets (spec Q4)

`q4.sh` (§7.3). The agent creates N tickets on its branch, then merges
into main. Main's next mutation:

| N new on branch | Main's next mutation | Then `ticket sync` |
|---|---|---|
| 5 (+1 drift) | exit 0, 38 ms, 5 `adopted:` notes | exit 0, clean |
| 24 (+1 drift = 25) | exit 0, 75 ms, 24 adopted | exit 0, clean |
| 30 (+2 drift) | **exit 2**: `git HEAD moved … (advance: …; 2 files changed, 0 regressed, 30 new directories) — auto-import is paused` | exit 0, imports deliberately, `auto-import resumes` |

The HEAD guard classifies the merge as `advance` every time. Typical
merges (fewer than 25 tickets touched) adopt with no pause. Past 25 the
pause is the TCK-0134 design working as intended. On the 10k fixture, a
merge carrying 3 claims and 3 new tickets cost main's first mutation
440 ms (check pass over about 40k `mirror_state` rows), then 68 ms.

**Reverse direction (main moves while the agent works):** `git merge
main` in the worktree is an `advance` for the worktree's database. The
agent's next mutation exits 0, imports the human's move
(`status, history, rank changed`) and adopts the human's new ticket. A
finished `git rebase main` behaves the same (exit 0, `release` imported).
A mutation on a detached HEAD (`git switch --detach main`) is a `switch`
with drift: exit 2, paused. Switching back lifts it (exit 0). So an
agent must not run ticket mutations mid-rebase, which follows from
TCK-0134's design.

### 3.5 Disk and startup (spec Q5)

Release binary, generated fixture (current layout, all six statuses,
desc and spec; the 10k one also has 100 `discussion.jsonl` logs), `git
worktree add`, then `TICKET_WORKTREE=local`:

| Tickets | First-sync adoption (fresh worktree DB) | DB size |
|---|---|---|
| 140 | 301 ms | 824 KB |
| 1,000 | 2,767 ms | 4.9 MB |
| 10,000 | **95.1 s** (214 MB RSS) | 40 MB |

For comparison, the clean `sync` on 10k takes 2.12 s (perf budget 2 s);
the main checkout's own first adopt-all of the same 10k took 131.5 s;
`git worktree add` takes 2.1 s.

**Adoption is quadratic.** A `sample` of the 10k run puts 100% of samples
in `sync::adopt_new_dirs` → `mirror::import::adopt_dir` →
`regenerate_ticket_forced`. Two per-ticket full scans dominate:
`mirror::scan_owned_dirs` (a `read_dir` of the whole task directory per
adopted ticket, 37% of samples) and `Store::mirror_states_with_prefix`
(`WHERE substr(path, 1, length(?1)) = ?1`, which cannot use the primary
key, so it scans the full table per call, 26%). Every mutation's
regeneration pays the same two scans once. That is harmless at 140
tickets and noticeable at 10k.

**First-command behavior on an empty worktree DB:** `list` exits 0 in
41 ms with `warning: 10000 ticket directories in docs/tasks are not in the
database — run ticket sync` (TCK-0102). **`task new` also succeeds**
(55 ms, same warning). It allocates a 4-character id (`PRF-7b52`), because
the suffix length follows the *local* row count (the others carry 6). From
then on the database is non-empty, the TCK-0102 warning stops, and the
TCK-0134 pre-flight records "first sight" without adopting. **A second
mutation exits 0 with no warning, and `list` shows 2 tickets out of
10,002.** An agent that skips the bootstrap `sync` works against a
silently truncated backlog: `next --claim` picks only from its own
tickets.

### 3.6 Registry

A worktree project is never registered: shortcodes are globally unique
and bound to the main checkout. Under `local`, `--project KITE` and
`TICKET_PROJECT=KITE` resolve through the registry to the **main
checkout** and bypass the worktree database (verified). An agent harness
that exports `TICKET_PROJECT` silently gets A. `project show --json` in a
local worktree reports the worktree's `path` with the main entry's `name`
and `registered_at`. That is cosmetic, but misleading.

### 3.7 Serve / SSE

`ticket serve` resolves its primary project from the CWD. Started in a
local worktree, it serves that worktree's database as `/KITE`. The main
checkout's server also serves `/KITE`, from main's database. Both ran
side by side on two ports (verified). C therefore means one server per
worktree if the human wants to watch agents, each on its own port, with
the same shortcode in every tab. There is no cross-worktree view, and
SSE events never cross databases. Under A one server shows everything.

### 3.8 Embeddings

The model cache is machine-wide (`~/.cache/ticket/models`, ADR 0002), so a
worktree never re-downloads. The vector index lives in the database
(`embeddings`, `embeddings_state`), so every new worktree starts without
one. `similar` falls back to FTS ranking until `index build` re-embeds
the backlog: about 1.3 ms per text (ADR 0002 measurement), so roughly
13 s plus chunk overhead at 10k. This was derived, not run here; the
feature build was not exercised.

### 3.9 Migration and rollout (had it been go)

- **Default flip** would invert `WorktreeMode` (`local` default,
  `TICKET_WORKTREE=redirect` opt-out). That is a SPEC §5.3 contract
  change, and the redirect expectations in `tests/worktree.rs`,
  `tests/worktree_cli.rs` and `mirror_lock.rs` (h) would invert.
- **The dogfood project is not ready:** the live `.ticket/ticket.db` is at
  schema 11 and the task files are still in the legacy layout (`history:`
  and `revision:` in the frontmatter, no `history.log`/`discussion.jsonl`,
  `TCK-NNNN` ids). `migrate ids` plus the catch-up sync (TCK-0127 rollout)
  must run first in any case.
- **`ticket init` does not ignore the database.** A fresh `init` leaves
  `?? .ticket/` in `git status`, and this repo relies on a hand-written
  `/.ticket/*.db*` rule. Under C every agent's `git add -A` would commit
  a binary `ticket.db` on its branch. That would need a managed
  `.ticket/.gitignore` before any flip.
- **SKILL.md** would need a "first command in a worktree is `ticket sync`"
  rule, plus the `TICKET_PROJECT` caveat. Its current worktree paragraph
  (A) stays correct under this decision.

## 4. A vs C, summary

| | A (redirect, default) | C (`local`) |
|---|---|---|
| Data-loss risk | Low. Agents' ticket writes sit uncommitted in main's tree until the human commits them (a `git stash`/`reset --hard` in main reverts the files, which the DB still holds) | `git worktree remove --force` or an abandoned branch discards the worktree's tickets, questions and claims. Observed: a double-claim history entry collapsed on import, and `closed:` rewritten on import |
| Conflicts per merge | none (branches carry no ticket files) | disjoint 0/0. Contended **1 with the driver** (`questions.md`), **2 without** |
| Question loop | instant (one DB, SSE) | at merge, or the human `cd`s into the worktree. Dogfood: planning questions only, asked in main |
| Claim safety | atomic (one winner) | none across worktrees. All claimers exit 0, detected at the second merge. Plan streams unavailable (exit 1) |
| Startup | none | adopt-all per worktree: 0.3 s at 140, 95 s at 10k. Silent truncation if skipped |
| Disk | one DB | one DB per worktree (40 MB at 10k) |
| Human's tree | ticket churn uncommitted (serialized, no index writes since TCK-0136) | clean until merge, then the next mutation regenerates a few lines (the `closed:` defect, imported histories) |
| Implementation cost to make it the default | none | bootstrap (auto-adopt plus the quadratic fix), `questions.md` merge rule, managed ignore, a coordination store for claims and plan, multi-worktree serve, docs and tests. Large |

## 5. Re-evaluation triggers and the switch, if ever

Revisit when **any** of these holds:

- agents run where they cannot share the main checkout's database (other
  machines, containers, cloud sandboxes). Then each worktree is a clone
  whatever we decide, and C's costs must be paid anyway;
- the §6 follow-ups have landed and a coordination store exists (below).

Sketch of the switch (not scheduled; the spec would go in that ticket):

1. **Bootstrap:** in a linked worktree with an empty database, the first
   command of any kind runs the adoption as a deliberate sync under the
   mirror lock, with a progress note, instead of the TCK-0102 warning.
   Mutations on an empty database refuse (exit 1) until it has run.
   Adoption made linear first (§6, F1) with a 10k budget of ≤ 10 s.
   Seeding by copying main's database (`VACUUM INTO`) was considered and
   rejected: main's uncommitted generations are newer than the
   worktree's checked-out files, which R1 classifies as regressed.
2. **Coordination store:** `plan_*` plus a new unmirrored `claims(ticket,
   actor, worktree, at)` lease table live in the main checkout's database
   (opened read-write from a worktree only for those tables). `claim`
   takes the lease (guarded insert) and then sets `assignee` locally.
   `plan_view` treats a leased ticket as active and a merged `done` as
   done.
3. **Default flip:** `WorktreeMode` default `Local`; `TICKET_WORKTREE=redirect`
   restores A; no config knob (TCK-0127 zero-config). SPEC §5.3 and
   §4.7 (the plan's "shared through the redirect" sentence), the
   `worktree.rs`/`worktree_cli.rs` matrix inverted, SKILL.md worktree paragraph,
   CHANGELOG. The dogfood repo migrates first (§3.9).
4. **Visibility:** `ticket serve` in the main checkout lists linked
   worktrees with their open questions and claims (read-only opens), so
   the human keeps one window.

## 6. Findings that stand regardless (recommended follow-ups)

These affect separate clones today (TCK-0127), independent of C:

- **F1. Adoption is quadratic in the task-dir size.** Use a range
  predicate on the primary key in `mirror_states_with_prefix` (`path >= ?1
  AND path < ?1 || char(0x10FFFF)`), and list the task dir once per sync
  pass instead of once per ticket in `scan_owned_dirs`. 10k adopt-all
  takes 95–131 s today. Every mutation also pays both scans once.
- **F2. An imported close re-stamps `closed:`.** `store/tickets.rs`
  sets `closed_at = modified_at` (the importer's clock) on any status
  change, while `status_changed` already takes the file's stamp. A pulled
  `done` should carry the file's `closed:`. Today every merged-back or
  pulled close leaves a one-line diff and two clones disagree on the line.
- **F3. `questions.md` conflicts in git.** It is a generated, never-imported
  view, but it is committed. Both sides adding discussion events to one
  ticket conflict, even with the driver. Give it a managed attribute that
  keeps ours (the next regeneration rewrites it from the union-merged
  `discussion.jsonl`), or stop committing it.
- **F4. A mutation on an empty database hides the backlog.** In any
  fresh clone or local worktree, `task new` before `ticket sync` leaves a
  one-ticket database. From then on there is neither adoption nor the
  TCK-0102 warning (§3.5). Either refuse mutations on an empty database
  over a populated task dir, or keep warning while unadopted directories
  remain.
- **F5. `ticket init` should manage the DB ignore rule** (`.ticket/.gitignore`
  with `*.db*` and the lock file). Today a fresh `init` leaves `?? .ticket/`.
- Minor: the second claimer's `history.log` entry collapses on import (a
  same-status repeat), and `project show` in a local worktree mixes the
  main entry's `name`/`registered_at` into the worktree's `path`.

## 7. Evidence

Hermetic world for every run (CWD in the scratch dir; never the repo):

```sh
S=<scratch>/0139
export HOME=$S/home TICKET_REGISTRY=$S/registry TICKET_EMBED_MODELS_DIR=$S/models
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
unset TICKET_ACTOR TICKET_PROJECT TICKET_WORKTREE
T=target/debug/ticket  TR=target/release/ticket   # absolute paths in the scripts
```

### 7.1 `e1`: one agent, claim collision, merge back

```sh
git init -b main main && cd main && git config user.name Human
$T init KITE; printf '/.ticket/*.db*\n' > .gitignore
$T task new "Alpha feature"   # + Beta, Gamma
$T sync; git add -A; git commit -m seed
git worktree add -b agent-a ../wt-a; cd ../wt-a; export TICKET_WORKTREE=local
$T list          # warning: 3 ticket directories … not in the database; empty table
$T sync          # adopted 3, clean 3, exit 0, git status clean
$T task KITE-x0dp claim; … move doing; … desc set; … comment add; … question add
$T task new "Delta from agent A"
(cd ../main; TICKET_WORKTREE= $T task KITE-x0dp claim)   # exit 0: assignee Human
# main: move KITE-b0da done, commit; wt-a: commit; sleep 3
git merge agent-a   # ticket merge-file: …: conflict in assignee — exit 1
# resolve (keep theirs), commit; main's next mutation:
#   note: imported … ticket.md · assignee changed · desc 0→2 lines
#   note: imported … discussion.jsonl · discussion (+2 events) changed
#   note: adopted … KITE-kpjc
$T sync          # conflicts 0, exit 0
```

Plan: `plan set` in main (`## s1 / - KITE-kpjc`). In `wt-a` with `local`:
`plan` shows `no streams`, and `plan claim s1` / `next --stream s1 --claim`
exit 1. Without `local` (redirect): claimed by `agent-a`, and a second
actor exits 1. Serve: `serve --port 0 --no-open` in `wt-a` (local) and in
main both report `ticket serve · KITE`, on two ports.

### 7.2 `q3.sh <dir> <driver 1|0> <code>`: two agents (spec Q3)

Runs: `q3drv`/`q3nodrv` (disjoint, 0/0 conflicts), `q3c1` (`CONTEND=1`,
driver, 1 conflict: `questions.md`), `q3c0` (`CONTEND=1`, `git config
--remove-section merge.ticket`, 2 conflicts: `questions.md` + a
`rank:`/`assignee:` hunk). Each run printed `main next mutation exit 0`,
`main sync exit 0`, `conflicts: 0`. In the driver runs, `closed:` lines
re-stamped on import (F2).

### 7.3 `q4.sh <dir> <code> <N>`: branch-only tickets and the reverse direction

N = 5 / 24 / 30 → main's next mutation exit 0 / 0 / 2 (`advance … 30 new
directories — auto-import is paused`), then `sync` exit 0. The agent's
`git merge main` imported the human's move and adopted the human's ticket
(exit 0). `git rebase main` gave the same. `git switch --detach main`
followed by a mutation exits 2 (`switch`); switching back gives exit 0.

### 7.4 Scale (`gen.py` + release binary)

`python3 gen.py docs/tasks PRF 10000; $TR sync` (main, 131.5 s), commit,
plus 100 `question add`. Then `git worktree add -b agent ../wt` (2.1 s)
and, in the worktree with `local`: `list` 41 ms (warning), `task new`
55 ms (warning, id `PRF-7b52`), second `task new` exit 0 **without**
warning, `list` = 2 rows, then `sync` 95.1 s, 40 MB DB. The same flow at
140 and 1,000 tickets: 301 ms and 2,767 ms. `sample <pid> 5` during the
10k adoption: 3,414/3,414 samples under `adopt_new_dirs`,
`scan_owned_dirs` 1,259, `mirror_states_with_prefix` 896.

### 7.5 Dogfood question history

Run against a copy of `.ticket/ticket.db` and `-wal` in the scratch dir
(the live files were only read): 31 questions, 13 batches; status at the
question date taken from `tickets.status_history`. See §3.1.

## 8. Evidence index

| Claim | Where |
|---|---|
| Claims not atomic across worktrees; detected at merge | §7.1 (`e1`): both claims exit 0; `conflict in assignee` |
| Plan unavailable in a worktree DB | §7.1: `no stream "s1" in the plan`, exit 1 |
| 0 conflicts for disjoint work, with or without the driver | §7.2 `q3drv`, `q3nodrv` |
| 1 vs 2 conflicts when contended | §7.2 `q3c1`, `q3c0` |
| Merge = `advance`; adoption with no pause up to 25 | §7.3 N=5, 24; paused at N=30 |
| Reverse direction works; detached HEAD pauses | §7.3 |
| Adoption 0.3 s / 2.8 s / 95 s; 40 MB | §7.4 |
| Quadratic hot spots | §7.4 `sample`: `scan_owned_dirs`, `mirror_states_with_prefix` |
| Silent truncation after a pre-sync mutation | §7.4 |
| No mid-task questions in the dogfood history | §7.5 |
| `closed:` re-stamped on import | §3.3; `store/tickets.rs` (closed semantics block in the update path) |
