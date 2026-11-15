---
id: TCK-w7ea

title: 'Fuzz harness: round-trip properties, per-parser tests, new targets'

status: done
closed: 2026-11-15T21:30:18Z
status_changed: 2026-11-15T21:30:18Z

theme: quality

release:

created: 2026-11-15T11:35:23Z

blocks: []

related: []

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified 2026-11-15)

`crates/ticket/tests/fuzz_parsers.rs` (413 lines) is one serial `#[test]` (`:404`) running 10⁶ iterations of `fuzz_iteration`.

- **Measured runtime:** 58.9 s in debug on this machine, run alone. The draft said 116 s, which is presumably under parallel load. Even at 58.9 s it is the longest single binary of the default suite.
- A successful `ticket.md` parse is ignored (`:261` `Ok(_) => {}`). No test checks `parse(render(t)) == t` over generated tickets. `tests/mirror.rs:642` covers only adversarial titles, through serde_yaml directly. Round-trips do exist for the history fold (`:274`), the discussion log (`:296-309`) and themes (`:332`).
- `positioned_or_known` (`:230-241`) accepts any message containing `line`, `column`, `offset` or `position`. YAML errors come through as `"ticket.md frontmatter is not valid YAML: {err}"` (`src/mirror/import.rs:495-498`). Any semantic error whose text happens to mention a "line" passes. The error **kind** is never checked.
- Cadence: discussion and themes run only on every 4th iteration (`:290`, `:321`), merge on every 8th (`:347`). Inputs are truncated to 4096 bytes (`:259`). There are single seeds: one ticket (`seed_ticket`, which never sets `parent`, `assignee`, history, `was` or `card_rank`) and one 3-event log.
- **Draft corrections:** `discussion::parse_log` and `mirror::themes::parse` **are** already fuzzed (`:296`, `:332`), and `purged::fold` is fuzzed at `:341` (which calls `parse_line`). The remaining parsers really are unfuzzed:
  - `task::parse_patch` (`src/task/mod.rs:1772`, pub)
  - `questions::parse_batch` (`src/questions.rs:392`, **private**)
  - `plan::parse_plan` (`src/plan.rs:84`, pub). There is a single example-based round-trip in `tests/plan.rs:403`.
  - `comments::Anchor::parse` (`src/comments.rs:433`, pub)
  - `search::SearchScope::parse` (`src/search.rs:102`)
  - `search::title_query` (`src/search.rs:386`, **private**; its doc promises "never an error")
  - `git_state::parse_packed_refs` (`src/project/git_state.rs:163`, **private**)

## Scope

**In:** split the harness into one parallel test per parser; an iteration knob; a structured `ticket.md` round-trip; a tighter error-shape check; new properties for the parsers above; cargo-fuzz mirrors for the two most valuable new ones.
**Out:** config and registry TOML (serde over files we write; little value). Git HEAD parsing (no standalone fn; `read_small` + inline). The CI plumbing (TCK-mkp8, which blocks this ticket).

## Design

1. **Harness layout** (`tests/fuzz_parsers.rs`, or `tests/fuzz/` if TCK-q9f7 has landed):
   - Keep `Rng`, `TOKENS` and `mutate`.
   - Add `fn iterations() -> u64`, which reads `TICKET_FUZZ_ITERS` (test-only env, default `100_000`).
   - One `#[test]` per target, each with its own fixed seed constant:
     - `ticket_md_no_panic_classified_errors`
     - `ticket_md_round_trip`
     - `history_fold_fixed_point`
     - `discussion_log_fixed_point`
     - `themes_fixed_point`
     - `merge_driver_properties`
     - `spec_md_offset_errors`
     - `patch_json`
     - `plan_round_trip`
     - `anchor_parse`
     - `search_scope_parse`
   - No more every-Nth cadence: each property gets its own iteration budget, and the slow ones (merge, discussion) can take `iterations() / 4`.
2. **Structured ticket generator** `fn gen_ticket(rng) -> (Ticket, blocks, related, parent)`. It draws titles from `TOKENS` plus unicode, all six statuses, optional theme, release, assignee, `card_rank`, `was`, a 0–5 entry `status_history`, and descriptions with CRLF, `---` lines and trailing-newline variants. Render it with `render_ticket_md_with_parent`, parse it with `parse_ticket_md`, and assert field equality on the projection the file carries: `id, was, title, status, theme, release, created, closed, status_changed, blocks, related, parent, rank, assignee, description`. Write that as one `fn md_projection(&Ticket, …) -> ParsedTicketMd`-shaped comparison. History goes through the `history.log` render plus `fold_status_history`, not the frontmatter.
3. **Error classification:** replace `positioned_or_known` with `classify(&TicketError) -> Class`.
   - YAML errors must match `not valid YAML: .* at line \d+ column \d+`, or `more than one document`.
   - Every other error must be an exact prefix from an enumerated `KNOWN_SEMANTIC` list taken from `import.rs` (the `---` scan, unterminated, id/dir mismatch, unknown status, and so on).
   - `err.kind` must be `Conflict` or `Invalid`, never `Io`, `Storage` or `NotImplemented`. An unclassified error fails and prints the input.
4. **New properties:**
   - `parse_patch`: no panic, and the error kind is `Invalid`. For generated *valid* patch objects, parse succeeds and the fields come back.
   - `parse_plan`: a generated stream set rendered in the input format must parse back equal. Mutated text must give no panic and a positioned `Invalid` error.
   - `Anchor::parse`: no panic. A generated valid `Lx-Cy` anchor parses back to the same numbers.
   - `SearchScope::parse`: no panic, and a valid scope list round-trips.
   - The **private** parsers are tested in-crate: `#[cfg(test)] mod fuzz_props` in `questions.rs`, `search.rs` and `git_state.rs`, with a 10-line xorshift copy (or a `#[cfg(test)] pub(crate) mod test_rng` in `lib.rs`), at 10⁴ iterations each. For `title_query`, an in-memory `Store::open(tempdir)` FTS table must accept every generated query with no MATCH error, and an all-punctuation title must give an empty query and zero rows. `parse_batch` gets no panic plus a line-numbered `Invalid` error. `parse_packed_refs` gets no panic, and a rendered map parses back.
5. **cargo-fuzz mirrors** in `fuzz/fuzz_targets/`: `parse_patch.rs` and `parse_plan.rs` (round-trip assert), with seeds in `fuzz/seeds/` following TCK-mkp8's layout.
6. Update the module doc (`:1-21`) and the fuzz row of ARCHITECTURE §6.

## Contract impact

None: no CLI, goldens, SPEC or migrations are touched. There are fuzz targets in `fuzz/` (built by TCK-mkp8's CI job). `TICKET_FUZZ_ITERS` is read only by tests.

## Acceptance criteria

- `cargo test --test fuzz_parsers` takes < 30 s wall in debug with the default thread count. Record before (58.9 s) and after in the commit message.
- `TICKET_FUZZ_ITERS=1000000 cargo test --release --test fuzz_parsers` is green.
- The `ticket_md_round_trip` property passes. A deliberately broken render (for example, dropping `parent:`) makes it fail. Check this once by hand.
- An error message containing "line" but not matching a known class fails `classify`.
- Every parser listed under Problem has a no-panic property and at least one semantic property.
- `cargo +nightly fuzz build` builds the two new targets.

## Gates

`just check`, `cargo test --features embeddings`, and `cargo +nightly fuzz build` (needs cargo-fuzz).

## Risks / open points

- The round-trip may surface real render/parse asymmetries, such as whitespace normalisation of descriptions. Fix the parser or renderer in a separate ticket. Don't weaken the property; document known normalisations in `md_projection`.
- In-crate property tests add to `cargo test --lib` time. Keep them at 10⁴ iterations.
