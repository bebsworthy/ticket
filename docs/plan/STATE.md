# Autonomous Execution State

updated: 2026-08-24T18:41:08Z
current: TCK-0004
phase: P0
attempts: {implement: 0, fix: 0}
cutover: pending
gates: {G1: pending, G2: pending, G3: pending, G4: pending}
blocked: none

## History

| ticket | verdict | fix cycles | commit | note |
|---|---|---|---|---|
| — | — | — | c38e44e | baseline: SPEC v0.3 + 31-ticket backlog |
| TCK-0001 | PASS (journal Runs 3+5; 39/0 tests, gates clean) | 1 advisory (help-contract polish, findings 1–4) | feat(TCK-0001) | research-driven: PATH/clippy/clap gotchas curated into CONVENTIONS; stub map frozen; help byte-stable |
| TCK-0002 | PASS (journal Run 2; 53/0 tests, gates clean; DDL byte-identical to spec) | 0 | feat(TCK-0002) | FTS5 verified in bundled build; forward notes → TCK-0003 (init race), TCK-0004 (alloc+insert one txn) |
| TCK-0003 | PASS (journal Runs 2+4; 91/0 tests, gates clean) | 1 (registry lost-update major → flock+reload-merge) | feat(TCK-0003) | decision table + resolution live; race fixes incl. WAL-switch retry; fs2 dep; forward note: cli_tree env::set_var |

## Deviations

| ticket | change | rationale | spec-updated? |
|---|---|---|---|
| TCK-0001 | clap features extended to `["derive","env"]`; stream routing pinned (JSON errors→stdout, markdown errors→stderr); `theme` arg shapes + `serve --port 7878` default chosen; invisible `t` alias | env feature required by ticket's own `TICKET_PROJECT` mandate; streams unspecified in spec; shapes fill SPEC §6's `<…>` gaps (TCK-0008 owns final surface); alias is SPEC §3 text | no (choices within spec gaps, documented in journal Run 2 + help text) |
| TCK-0002 | chrono chosen (clock+std only); `Store::open(project_root)` derives `.ticket/ticket.db` from consts; `next_id` returns number only (padding = render concern); `Store::conn()` escape hatch is tests/store-internal; enum-like columns stay String until lifecycle tickets; theme display names invented | spec left chrono-vs-time open; ticket scope wording names `<project>/.ticket/ticket.db`; SPEC §4.1 makes padding render-time; invalid-write tests need raw conn; CHECK constraints enforce value sets at DB boundary; README lists slugs only | no (all within spec gaps, accepted by verifier Run 2 B3) |
| TCK-0003 | `project register [DIR]`/`unregister <SHORTCODE>` arg shapes; `$TICKET_REGISTRY` env override; fs2 dep for flock; `--task-dir` mismatch enforced only when flag passed; task_dir uniqueness across registry entries; `--force-register` = refresh-only; config.name = dirname basename; init creates missing `--path` dir | arg shapes per this ticket's spec; env override is the hermetic-test injection hook (default path unchanged); flock is the serialized-registry fix; omitted flag = "no opinion" per §8 rule-3 no-op reading (adjudicated ACCEPT); uniqueness implements the spec's symlink edge case; flag pre-existed undefined; no --name flag exists; canonicalization needs the dir | no (all adjudicated ACCEPT by verifier Run 2 B3 / Run 4) |
