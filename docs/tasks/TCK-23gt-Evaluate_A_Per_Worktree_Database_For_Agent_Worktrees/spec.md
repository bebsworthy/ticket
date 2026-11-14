## Goal

Decide, with evidence, whether agent worktrees should default to their own database with the committed files as the source of truth (option C in TCK-f1th), instead of the TCK-5j2x redirect (option A). Output: `docs/adr/` entry with the decision; on "go", a follow-up spec. No behavior change in this ticket.

## Preconditions

TCK-17w7 to TCK-an1q landed (everything shared lives in mergeable files), TCK-7mwg (pull detection) and TCK-mjzs (actor, claims). Linked as blockers.

## Questions the evaluation must answer

1. **Agent↔human loop.** With a per-worktree DB, a question an agent asks reaches the human only when the branch merges. Measure how often agents ask mid-task in the dogfood history, and whether a "push questions now" path is needed (for example the agent commits `discussion.jsonl` on its branch and the human reads it with `git show`, or a narrow cross-DB write for questions only).
2. **Claims and the plan.** TCK-mjzs claims and the TCK-mawc plan rely on one shared DB to be atomic across agents. With per-worktree DBs a claim is only local. Options: keep claims and the plan in the main checkout's DB (a hybrid), or accept merge-time detection (two clones claiming one ticket conflict on `assignee:`).
3. **Merge-back cost.** Prototype: two agents in two worktrees each implement one ticket (move, comment, question, answer), then merge both branches into main. Count conflicts with and without the TCK-9rzk driver, and check that `ticket sync` on main exits 0.
4. **Branch-only tickets.** Tickets created on an agent branch appear in main only after merge; check that TCK-7mwg adoption handles it without a pause for typical merges (fewer than 25 tickets).
5. **Disk and startup.** A worktree's DB is a rebuild from files: measure first-command latency on the 10k fixture (adopt-all) and the DB size.

## Method

- Hermetic prototype script (temp repo, two `git worktree add`, `TICKET_WORKTREE=local`), committed under `scripts/` only if useful afterwards.
- Compare A vs C on: data loss risk, conflicts per merge, latency of the question loop, claim safety, implementation cost.

## Done when

The ADR is merged with the decision and its evidence; on "go", a follow-up ticket with a spec exists; TCK-cnj4's description is updated either way.
