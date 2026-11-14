# Don't let a first mutation hide an unadopted backlog

## Problem

`.ticket/ticket.db` is not committed, so every fresh clone (and every `TICKET_WORKTREE=local` worktree) starts with an empty database next to a populated task dir. Today the only protection is the TCK-0102 stderr hint, and it lasts only while the database has **zero** ticket rows. If the first command is a mutation (`task new`, or any API write from the SPA), the database gets one row. From then on:

- the hint is silent;
- the pre-mutation adoption (TCK-0134) records its baseline without adopting anything, so the existing directories stay invisible until some later directory change happens to trigger `new_ticket_dirs` (or exceeds the 25-dir cap and warns).

The backlog is hidden with no signal (ADR 0003, finding F4).

## Root cause

Both protections use "the DB has no ticket row at all" as their proxy for "not bootstrapped":

- `sync::adoption_hint` returns `None` as soon as `has_any_ticket()` is true (`crates/ticket/src/sync/mod.rs:1874`). It is printed only CLI-side, from `project::resolution::resolve` (`crates/ticket/src/project/resolution.rs:150`). The server never prints it.
- `mirror::checkout::preflight` returns early on an empty DB (`crates/ticket/src/mirror/checkout.rs:201`). On the next mutation (DB now non-empty), the **first-sight** branch (`:213-220`, git) records `git.reconciled` / `task_dir.mtime_ns` without checking or adopting. Outside git, the `_` branch (`:277-279`) records the mtime because `task_dir.mtime_ns` was absent. Either way the populated task dir becomes the accepted baseline.

The proxy is wrong once a single ticket exists. The state that matters is "has this database ever been reconciled with the task dir (a `ticket sync`, or a verified-empty task dir)?", and nothing records it.

## Proposed change

1. **A durable bootstrap marker.** Add a new `mirror_meta` key `bootstrap.adopted` (a const next to the others, `checkout.rs:54-60`) holding the UTC stamp at which the database was first reconciled with the task dir. `mirror_meta` is a key/value table, so no migration is needed.
   - Set by the mutating `ticket sync` at its end (`record_reconciled`, `checkout.rs:303`).
   - Set lazily, without a sync, when a check finds **no** unadopted directories (`new_ticket_dirs(resolved)` empty, `checkout.rs:495`). This covers a brand-new project, an upgraded database that is already complete, and an empty task dir. The check costs one readdir plus `ticket_id_set` and runs only while the marker is unset, so a bootstrapped project pays nothing.
2. **One gate, in the core.** A new `checkout::bootstrap_state(resolved) -> Bootstrapped | Unadopted(count)` replaces the `has_any_ticket()` test in both places. `preflight` uses it before anything else (it runs for CLI and API writes alike), and `adoption_hint` uses it for the stderr line.
3. **Policy while `Unadopted(n)`** (the question on this ticket decides; the draft below follows ADR F4's first option):
   - **Mutations refuse** with the needs-attention outcome used by the pause: exit 2 (CLI) / 409 `ok:true` (API), message `` N ticket directories in <task_dir> are not in the database — run `ticket sync` to adopt them before writing ``, and nothing written. `ticket sync`, `init`, `migrate`, `skill` and the read-only commands are exempt.
   - **Reads** keep the stderr hint (now keyed on the marker, not on row count), once per process.
   - A `TICKET_ALLOW_UNADOPTED=1` escape hatch is *not* proposed. `ticket sync` is cheap and is the fix.
4. Remove the stale early return at `checkout.rs:199-203` (TCK-0102's "nothing adopts into an empty DB"). The gate now covers that case, and the first-sight branch can stay as is, because it is only reachable once bootstrapped.
5. Server: the SPA must show the refusal. Check that the existing 409/needs-attention toast path renders this message (it already does for the pause). No SPA change is expected.

Interaction with TCK-stcf: adopting a large backlog through `ticket sync` is the path this gate forces, so the TCK-stcf speedup matters more after this. The two are independent to implement.

## Contract impact

- SPEC §5.2.1 "Fresh database over a populated task dir (TCK-0102)": rewrite it around the bootstrap marker and the refusal. Also update the "Pre-mutation adoption (TCK-0134)" sentence "While the database holds no ticket row at all, the pre-flight does nothing". SPEC §10 if it lists exit-2 causes. ARCHITECTURE §5 exit-code list gains "unadopted backlog". SPEC changelog entry plus a CHANGELOG line.
- SKILL.md: the fresh-clone/worktree paragraph says to run `ticket sync` first. Make it say mutations refuse until then.
- Exit codes: a new exit-2 cause (the code itself is unchanged, and exit 2 already means needs attention). CLI tree: unchanged. Markdown output: the refusal is an error/warning line. If it renders through the warnings channel into a golden, re-pin it and move `MD_FMT_VERSION`. Otherwise (stderr/error envelope only) there is no golden move. `scripts/check-goldens.sh` decides.
- Schema: none (new `mirror_meta` key only).

## Test plan

`crates/ticket/tests/fresh_db.rs` (it already has `fresh_root_over_populated_task_dir`):
- fresh DB over N dirs: `task new` exits 2, writes nothing (no new dir, DB still empty), and stderr names `ticket sync`. Same for `task <ID> move`, comment add, and so on (one or two representatives).
- the regression: insert one ticket row directly through the store (simulating a DB created before this fix), then `task new` still exits 2 and the hint still prints on a read command.
- `ticket sync` adopts them and sets the marker. A later `task new` succeeds, and a later pull of new dirs still auto-adopts (TCK-0134 path unchanged; `tests/checkout.rs` stays green).
- a brand-new project (empty task dir): the first `task new` succeeds and the marker is set lazily.
- an upgraded, complete DB (all dirs adopted, marker absent): the first mutation sets the marker, and a second mutation performs no readdir (assert through a counter or a perf smoke).
- API: `POST /api/tasks` on an unadopted project → 409 `ok:true` with the message (`tests/api.rs` or `serve.rs`), and `tests/parity.rs` agrees with the CLI.
- `tests/worktree.rs`: the `TICKET_WORKTREE=local` worktree path refuses until sync.
- `scripts/e2e-loop.sh` green (sync/mirror behavior touched).

## Done criteria

- No sequence of CLI or API writes on a fresh clone can leave existing ticket directories silently unadopted: each write refuses (or, if the user picks "warn", warns) until `ticket sync` runs.
- Bootstrapped projects see no extra I/O per mutation.
- SPEC, SKILL.md and CHANGELOG updated in the same commit; `just check`, `cargo test --features embeddings`, `scripts/e2e-loop.sh` green.
