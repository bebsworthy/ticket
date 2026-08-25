# Journal — GATE-1 (M1 milestone review)

- Scope: M1 = TCK-0001..0012 (commits 3d55c89..97030d3). Pipeline pauses until PASS (AUTONOMOUS-PLAN §5).
- Reviewer: milestone-reviewer sub-agent; PASS/FAIL with findings.

## Mandate (from AUTONOMOUS-PLAN §5 + accumulated forward notes)

1. Run every cross-ticket flow end-to-end as a user/agent would (SPEC §6 workflow).
2. Sweep docs/help for lies (help text, SKILL.md, README, CHANGELOG, CONVENTIONS).
3. Curate CONVENTIONS.md (journal discoveries → gotchas; fix stale lines).
4. Update CHANGELOG (+ version if warranted).
5. Confirm M2 tickets (TCK-0013..0018) are still accurately scoped; spec drift →
   logged deviations or new questions in docs/QUESTIONS.md for the human.

## Forward notes owed at this gate

- **CI golden-governance diff-base is likely inert under shallow checkout@v4**
  (TCK-0009 verifier finding 1) — harden: fetch PR base / github.event.before.
- **CONVENTIONS exit-2 list** still names skill-not-installed (TCK-0012) — hint is
  exit-0 by design; fix the line.
- **skill install home-dir guard** absent (cwd=$HOME writes ~/AGENTS.md) — decide:
  add guard (small fix, mirrors init) or document as accepted (TCK-0031 candidate).
- **BSD script(1) forwards ^D into a pty when its own stdin closes** (TCK-0012) —
  CONVENTIONS test-hygiene gotcha.
- Curation candidates: skill target-path table (conventions check), pty-test
  pattern (hold stdin open), mirror self-heal semantics summary, zsh word-split
  already there.
- README quickstart: expand the minimal README into a real M1 quickstart
  (install-from-source, init, create/list/show, sync, skill install) — first
  usable milestone deserves a landing doc.

## Reports

## Outcome — PASS (2026-08-25T01:10:00Z)

- Verdict: **PASS** — M1 releasable as a unit. Full E2E lifecycle on the built binary (incl. pty edit, drift flow resolved by hand, purge survivors), docs sweep clean, gates 358/0 (+2 home-guard tests).
- Applied in-gate: skill home-dir guard (+2 tests); CI golden-governance diff-base hardening; README quickstart; CHANGELOG M1 marker; CONVENTIONS curation (exit-2 list, script ^D gotchas, mirror-drift trap, clippy gate form fix).
- Findings: 1 fixed (home guard); 4 deferred with owners — (2) deleted-with-recorded-hash drift trap → TCK-0018 named case; (3) help wording "TCK-0018" → fix folds into 0017; (4) SKILL.md M2 annotation → TCK-0015 vehicle; (5) Rel-column cosmetics → on record.
- M2 P0 brief adjustments recorded: TCK-0017 no-row adoption branch (cutover depends on it); TCK-0016 FTS5 = schema v2 migration; TCK-0013 stdin-text wins over §6 sketch; TCK-0018 new deps + lost+found.

## Run 1 — milestone-reviewer (2026-08-25)

### Summary

GATE-1 executed in full: end-to-end SPEC §6 lifecycle on the built binary in a
/tmp git-repo sandbox (injected `HOME` + `TICKET_REGISTRY`; the real home and
repo untouched except the allowed doc/curation files), docs/help lie-sweep,
CONVENTIONS curation, CI golden-governance hardening, README quickstart,
CHANGELOG M1 marker, the skill home-dir guard (implemented + 2 tests), M2
scope check vs shipped seams, and the full gate suite fresh.
**Verdict: PASS** — M1 is releasable as a unit; findings are minor (one fixed
in-gate, the rest logged/deferred with owners).

### E2E narrative (real binary, /tmp/gate1-e2e git repo; exit codes captured)

- `init TCK --path . --task-dir docs/tasks` → exit 0; skill hint on stderr;
  `.ticket/{config.toml,ticket.db}` + registry entry; re-run = idempotent
  no-op (exit 0); task-dir mismatch → exit 1 conflict; `--path $HOME` →
  exit 1 refusal; bad shortcode `1bad` → exit 1 with the charset rule;
  shortcode-registered-elsewhere → exit 1 with both paths.
- `skill install` (non-TTY): zcode default via heuristics, SKILL.md →
  `$HOME/.agents/skills/ticket/`, block appended to `AGENTS.md`; second run
  byte-idempotent (`unchanged` ×2, exit 0); `skill uninstall` strips the
  block, lists skill files left in place, exit 0.
- `task new` ×3 (theme/release/status variants) → `TCK-0001..0003`, mirror
  dirs auto-created with title-case slugs; `list` five-column table; filters
  `--status/--theme/--release/--closed/--all` all correct (deleted hidden
  until `--all`).
- `desc set/append`, `spec set/append` → spec-exact one-line summaries
  (`desc: 0 → 1 lines · hash e3b0→1023 · rev …`), `desc get` byte
  round-trip; empty stdin → exit 1 with the `--allow-empty` hint.
- `update` merge-patch (theme+release), `move doing/done/todo` — `closed_at`
  set on Done, cleared on reopen (verified via `--json`), free-form
  transitions fine; invalid status `wip` → exit 1 enumerating the set;
  unknown patch key / wrong type / empty stdin → exit 1 each.
- `link add blocks` → exit 0; `blocked-by` sugar of the same edge → exit 1
  "link already exists… remove it first" (correct canonicalization);
  `related` normalized; closing edge `TCK-0003 blocks TCK-0001` →
  `⚠ blocks cycle detected: TCK-0001 → TCK-0002 → TCK-0003 → TCK-0001`,
  exit 0 (warning, not error — SPEC §4.4); `links` view shows derived
  inverse with titles; cross-project `PRJ-9999` → exit 1 explaining the
  shortcode rule.
- `task show` full render (status-bracket header, links inline, spec summary)
  and `--json` envelope shapes match the frozen contract.
- `edit` via `$EDITOR` under a **real pty** (BSD `script(1)`, piped stdin
  held open): exit 0, description replaced; non-TTY `edit` → exit 2 with the
  `desc set` hint.
- `theme add` (slug derived), `rename` (`changed: name: … -> …`), `delete`
  of a referenced theme → exit 1 listing referrer ids + reassign guidance.
- `question add/list` → clean `not-implemented: this command lands in
  TCK-0015` (markdown stderr / JSON envelope), exit 1.
- `delete` (soft; `[DELETED]` banner + `restore` hint), `list` hides it,
  `--all` shows it, `restore` exact-state; `delete --purge` non-TTY without
  `--yes-purge` → exit 1 with the typed-confirmation explanation;
  `--purge --yes-purge` → row+cascade report (`3 links` removed), survivors'
  mirrors regenerated with purged ids dropped, dir removed.
- Title change → mirror dir renamed (`git mv` — repo stayed clean).
- **Drift flow:** hand-edit `ticket.md` → `sync` exit 2 (`drifted: 1 <path>`);
  subsequent `desc set` prints the spec-exact drift warning, **commits the
  DB** (summary line), leaves the hand edit on disk, exit 2 (`--json`:
  `ok:true` + `warnings`); `spec.md` (clean) still regenerated. Deleted
  whole dir → `sync` exit 2 `missing`; `sync --repair` recreated it
  (`repaired: 3`), still exit 2 while the other drift remained. Drift
  resolved **by hand**: restoring the file's exact canonical bytes →
  `sync` exit 0 clean (content-based clean check verified). Exit-code
  truthfulness audited un-piped (a first pass through `| head` masked
  codes — harness artifact, not the binary).
- Error paths as a new user: all exit 1 with actionable, candidate-listing
  messages (unknown ticket, unknown `--project`, outside-any-project walk-up
  failure, unknown theme on create/update, empty stdin desc/update, bad
  status, cross-project link). `sync --keep-file` → exit 1 naming TCK-0018.

Warts found (details in Findings): the deleted-with-recorded-hash mirror
file is drifted forever in M1 (`--repair` won't recreate it — demonstrated);
`skill install` from `$HOME` wrote `~/AGENTS.md` (fixed in-gate); help says
auto-import "lands with TCK-0018" (it's TCK-0017); SKILL.md teaches the
question loop as live.

### Docs sweep results (per-file)

- **`--help` pages** (root + init/project×4/task/list/theme×4/sync/skill×2/
  version/serve/search): all claims spot-verified against behavior — list
  defaults and filter semantics, sync exit-2 rule and `--repair` scope,
  skill prompt gating and detection defaults, theme rename identity
  sentence, purge confirmation, keep-file/keep-db stubs. One wording nit:
  root + sync help say "auto-import and conflict flags land with TCK-0018"
  — auto-import lands with **TCK-0017** (Finding 3).
- **SKILL.md**: command tree = the live parse surface (sync test pins it);
  exit-code table correct incl. the clap-2 overload; stdin-payload rule
  correct; Mirror-rule section honestly scopes M1 vs M2. Gap: Workflow
  etiquette teaches the question loop as if live (Finding 4).
- **README**: was a 12-line stub (truthful, no quickstart) → replaced with a
  real M1 quickstart (below).
- **CHANGELOG**: 12 entries match commits 3d55c89..97030d3 line-for-line;
  added the GATE-1 entry and made the M1-complete marker explicit in the
  heading.
- **CONVENTIONS**: exit-2 list fixed (was naming skill-not-installed — the
  hint is exit 0 by design), stale `cargo clippy -D warnings` gate form in
  the Rust section fixed, three gotcha groups added (below).
- **`version --json` vs Cargo.toml**: `0.1.0` == workspace `version = "0.1.0"`
  (schema 1 / md_fmt 1 both real). ✓

### Curation/fixes applied (files changed + rationale)

- `crates/ticket/src/skill/mod.rs` — **skill home-dir guard** (the owed
  decision: guard chosen over documentation). `install_with` refuses
  instruction-file management when the resolved project root == `$HOME`
  (comparison canonicalizes the home side so `/tmp` → `/private/tmp`
  aliases can't hide it; rendered paths keep the raw home), mirroring
  `init`'s SPEC §8 guard; `--instructions none` remains allowed (the zcode
  user-scope SKILL.md is a legitimate target from home). Verified live:
  from `$HOME` → exit 1 refusal, no `~/AGENTS.md`; with
  `--instructions none` → exit 0, only the skill file.
- `crates/ticket/tests/skill.rs` — 2 tests: default-instructions refusal
  (kind Invalid, message names the flag, nothing written) and the
  `--instructions none` escape hatch (skill file only).
- `.github/workflows/ci.yml` — **golden-governance hardening** (TCK-0009
  verifier finding, owed here): new `fetch golden-governance diff base`
  step materializes a real `origin/main` for `scripts/check-goldens.sh` —
  on `pull_request` it fetches `refs/heads/$GITHUB_BASE_REF` onto
  `refs/remotes/origin/main` (the ref name the script looks for); on
  `push` it fetches `github.event.before` and `update-ref`s it (zero-SHA
  new-branch case degrades to the old HEAD fallback). Mechanics simulated
  in a scratch repo (fetch + update-ref + `git diff origin/main -- golden`
  shows the golden-only change); YAML validated. The check now actually
  sees PR/push diffs instead of silently passing "no golden-file changes".
- `README.md` — real M1 quickstart (58 lines): build/install (MSRV 1.85),
  init → skill install → create/desc/spec/move/link/list/theme with real
  commands, exit-code + `--json` contract, the mirror drift workflow
  (sync / --repair / restore-canonical-by-hand), skill install summary,
  gates pointer.
- `CHANGELOG.md` — `## Unreleased — M1 complete (GATE-1 PASS, 2026-08-25)`
  heading + a GATE-1 entry documenting the guard, the CI hardening, the
  README, and the 358-test count.
- `docs/plan/CONVENTIONS.md` — exit-2 list corrected (drift on mutation,
  sync attention, non-TTY edit; skill hint = exit 0; clap-2 overload
  kept); Rust gates line now carries the working clippy form + MSRV +
  `just check`; new gotchas: BSD `script(1)` ^D-into-pty + the
  harness-socket failure mode (piped-stdin spawn is the reliable shape),
  the skill target-path table summary + the new home guard, and the M1
  mirror-drift trap (see Finding 2).
- `docs/QUESTIONS.md` — **no addition**: nothing at this gate needs a human
  product decision (the one candidate, hand-era mirror adoption, is already
  decided by AUTONOMOUS-PLAN §8 + SPEC §5.2.1; it's brief material).

### M2 scope check (TCK-0013..0018 vs shipped M1)

Seams verified present and shaped as the M2 specs assume:
`comments::re_anchor` no-op seam wired into the TCK-0006 content path;
`sync --keep-file/--keep-db` parse and refuse with NotImplemented naming
TCK-0018; `mirror_state` carries `ticket_revision` (written in the same
transaction as the DB mutation — TCK-0017/0018's conflict predicate is
directly implementable); `hashes::revision_only_refresh` exists for
TCK-0013/0015; comments/questions/suggestions tables already in schema v1.

Drift list (adjustments for the M2 P0 briefs; no spec rewrite required):

1. **TCK-0017** — the spec's decision matrix assumes a `mirror_state` row
   exists (`stored.hash`); hand-era directories (no rows — this repo's own
   `docs/tasks` at cutover) audit as *drifted* in M1. The no-row adoption
   branch (parse → validate → adopt-or-conflict) must be in the P0 brief;
   plan §8's cutover depends on it (already ordered after 0017, before
   0018 — correct).
2. **TCK-0016** — schema v1 has no FTS5 virtual table (TCK-0002 verified
   the capability only); creating it is a v2 migration:
   `STORAGE_SCHEMA_VERSION` 1→2 (user-visible `ticket version` change).
   If TCK-0013 adds `edited_date`, migration versions compose in ID order
   (2, 3). Append-only convention holds.
3. **TCK-0013** — SPEC §6 tree sketch says `comment add … --stdin-text`;
   the ticket spec puts text on stdin + `--src-text` cross-check. Ticket
   spec wins; note in the brief (SPEC deviation only if the human objects).
4. **TCK-0018** — new runtime deps (dialoguer-style picker, `similar` for
   diffs, pager fallback) + `.ticket/lost+found/`; MSRV 1.85 re-check at
   P0. Finding 2's trap (deleted-with-recorded-hash) resolves here via
   `--keep-db` — make it a named conflict case in the brief.
5. Help-text wording (Finding 3) and SKILL.md M2 annotations (Finding 4)
   fold into the TCK-0017/TCK-0015 briefs respectively.

### Gates (fresh, on the final tree)

```
cargo test                                    → 358 passed, 0 failed
  (baseline at 97030d3 verified by stash-run: 356 passed, 0 failed;
   +2 = the new home-guard tests)
cargo clippy --all-targets -- -D warnings     → Finished, clean
cargo fmt --check                             → clean
cargo +1.85 check --workspace --all-targets   → Finished, clean (MSRV)
just check                                    → green incl. check-goldens
  (check-goldens: no golden-file changes — correct, none touched)
```

### Findings

1. **Minor — FIXED in-gate.** `skill install` run from `$HOME` (outside any
   project) managed `~/AGENTS.md` (E2E-reproduced). Guard added + 2 tests;
   `--instructions none` escape hatch preserved; gates green.
2. **Minor — known M1 boundary, now documented + M2-owned.** A mirror file
   deleted while its hash is recorded audits as *drifted* (spec-literal),
   `sync --repair` will not recreate it, and M1 has no force-regenerate —
   every later mutation exits 2 with the drift warning until TCK-0018's
   `--keep-db`. E2E proved the only M1 resolution: restore the file's exact
   canonical bytes (e.g. `git checkout` when committed after the last
   regen; the clean check is content-based). Curated into CONVENTIONS;
   flagged as a named case for TCK-0018's brief.
3. **Minor — reported, not fixed (code change beyond gate allowance).**
   Root + `sync --help` say "auto-import and conflict flags land with
   TCK-0018"; auto-import lands with TCK-0017. Fold the wording fix into
   TCK-0017's implementation.
4. **Minor — reported.** SKILL.md's Workflow etiquette teaches the
   question/comment loop as live; at M1 those commands answer
   `not-implemented` (exit 1, clean message naming the ticket). Recoverable
   for an agent; annotate as M2 when SKILL.md next changes (TCK-0015's
   sync-test co-change is the natural vehicle).
5. **Cosmetic — accepted, on record.** `list`'s `Rel` column means total
   link count (TCK-0009 frozen contract) but reads like `release`; and
   `project show` takes no positional (uses resolution/`--project` — help
   documents it, SPEC §6 sketch is ambiguous). No action at MD_FMT_VERSION 1.

### Verdict

**PASS** — M1 is releasable as a unit. All twelve tickets' behavior holds
together end-to-end with truthful help, honest exit codes, and a
never-destroy mirror contract; the gate's own deliverables (CONVENTIONS
curation, CI hardening, README quickstart, CHANGELOG marker, skill home
guard) are in the tree with the full suite green at 358/0. The five
findings are minor: one fixed, one documented with a named M2 owner, three
deferred with owning briefs.
