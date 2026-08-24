# Autonomous Execution State

updated: 2026-08-24T20:58:23Z
current: TCK-0007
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
| TCK-0004 | PASS (journal Run 2; 142/0 tests, gates clean; 150-create hammer + 40-kill crash hammer) | 0 | feat(TCK-0004) | CRUD+IDs+lifecycle live; single-txn allocation; EPIPE fix; hash sentinel for TCK-0005 |
| TCK-0005 | PASS (journal Run 2; 154/0 tests, gates clean; independent shasum/python cross-checks) | 0 | feat(TCK-0005) | canonicalization + doc_hash/revision byte-contract live; sentinel removed; SPEC 0.3.1 (§4.1 comment/revision wording) |
| TCK-0006 | PASS (journal Run 2; 182/0 tests, gates clean; byte-exact round-trips, summary line spec-exact) | 0 | feat(TCK-0006) | desc/spec get/set/append live; Output::raw verbatim channel; re-anchor seam; SPEC 0.3.2 (§6 desc append) |

## Deviations

| ticket | change | rationale | spec-updated? |
|---|---|---|---|
| TCK-0001 | clap features extended to `["derive","env"]`; stream routing pinned (JSON errors→stdout, markdown errors→stderr); `theme` arg shapes + `serve --port 7878` default chosen; invisible `t` alias | env feature required by ticket's own `TICKET_PROJECT` mandate; streams unspecified in spec; shapes fill SPEC §6's `<…>` gaps (TCK-0008 owns final surface); alias is SPEC §3 text | no (choices within spec gaps, documented in journal Run 2 + help text) |
| TCK-0002 | chrono chosen (clock+std only); `Store::open(project_root)` derives `.ticket/ticket.db` from consts; `next_id` returns number only (padding = render concern); `Store::conn()` escape hatch is tests/store-internal; enum-like columns stay String until lifecycle tickets; theme display names invented | spec left chrono-vs-time open; ticket scope wording names `<project>/.ticket/ticket.db`; SPEC §4.1 makes padding render-time; invalid-write tests need raw conn; CHECK constraints enforce value sets at DB boundary; README lists slugs only | no (all within spec gaps, accepted by verifier Run 2 B3) |
| TCK-0003 | `project register [DIR]`/`unregister <SHORTCODE>` arg shapes; `$TICKET_REGISTRY` env override; fs2 dep for flock; `--task-dir` mismatch enforced only when flag passed; task_dir uniqueness across registry entries; `--force-register` = refresh-only; config.name = dirname basename; init creates missing `--path` dir | arg shapes per this ticket's spec; env override is the hermetic-test injection hook (default path unchanged); flock is the serialized-registry fix; omitted flag = "no opinion" per §8 rule-3 no-op reading (adjudicated ACCEPT); uniqueness implements the spec's symlink edge case; flag pre-existed undefined; no --name flag exists; canonicalization needs the dir | no (all adjudicated ACCEPT by verifier Run 2 B3 / Run 4) |
| TCK-0004 | default status `todo`; rollback does NOT consume counter (test-pinned choice); delete/restore don't bump modified_at; soft-deleted mutation refused; `{}` = success no-op; exit-2 override `needs_attention()` (kinds frozen); `--yes-purge` requires `--purge`; purge prompts TTY-only; canceled→done refreshes closed_at; EPIPE fix in envelope::emit; mirror seam takes ResolvedProject; provisional renders+goldens | SPEC §6 fixes no default; spec's Tests line leaves rollback choice open; "restore exact prior state" acceptance wins over scope line; defensive; RFC 7396 empty patch is legitimate; SPEC §8 needs exit 2 without new kinds; safer reading; §8 non-interactive policy; SPEC defines set/clear only; CONVENTIONS no-panics rule; TCK-0010 needs root+task_dir; TCK-0009 owns contract | no (all adjudicated ACCEPT by verifier Run 2 B3; §4.1 wording clarification suggested but not required) |
| TCK-0005 | top-level `hashes` module (outside TCK-0001 layout sketch); spec sketch compile fixes (as_deref/unwrap_or_else/b"\x1f") with hashed bytes identical; canonical-equality no-op on content writes; leading-only BOM strip; newline-only docs → ""; no migration for sentinel rows (self-heal on next write) | hashing is cross-cutting (store/mirror/anchors) and single-source; sketch didn't compile as written; mirrors update no-op semantics; mid-doc BOM is content (ZWSP) not a stream signature; idempotent pinned reading; only test data at sentinel | **yes** — SPEC §4.1 line-96 reworded + Changelog 0.3.1 (verifier-adjudicated: formula is the design, prose was the outlier) |
| TCK-0006 | JSON write envelope {target,op,old/new lines+hashes+revisions} full 16-char values; `desc append` beyond §6 tree; `--allow-empty` also on append; canonical-empty guard (newline/BOM-only errors); get-on-deleted no banner; `Output::raw` envelope channel; no-op write prints summary; top-level `comments.rs` re-anchor seam | spec silent on JSON writes (pre-authorized in journal); symmetric bodies; uniform guard; canonicalization defines emptiness; byte-exact channel wins over banner; verbatim get requires raw channel; honest feedback; mirror-seam pattern | **yes** — SPEC §6 tree gained `desc append` + Changelog 0.3.2 (verifier adjudicated) |
