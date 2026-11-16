---
id: TCK-vhsa

title: 'Markdown question input — heredoc format for question add'

status: done
closed: 2026-11-16T17:02:02Z
status_changed: 2026-11-16T17:02:02Z

theme: cli

release:

created: 2026-11-14T18:43:50Z

blocks: [TCK-1fxx]

related: []

parent: TCK-1hys

rank:
---

# Description

`ticket task <ID> question add` accepts markdown on stdin, sent as a quoted heredoc so there is no shell or JSON escaping. The markdown form is a second front-end that lowers to exactly TCK-97av's `QuestionBody`. JSONL stays accepted.

## Decision (epic TCK-1hys, 2026-11-14 — settled)
`#` = a question (one line, shown in lists), body until the first `##` = context, `##` = an option (`(recommended)` suffix = the flag), the option body is free markdown (no structural sub-sections), optional front matter (`default`, `blocking`). Several `#` = several questions in one call. JSONL stays accepted (leading `{`). Local image paths upload as ticket assets. Missing context → warn only, never refuse.

```
ticket task PRJ-k3v9 question add <<'EOF'
---
default: 1
blocking: true
---
# One-line question

Context until the first ##: why, what was found, links, mermaid, images.

## Option title (recommended)
Free markdown: explanation, tradeoffs, a table, a diagram — whatever explains it.
EOF
```

## Problem
Today `parse_batch` (`questions.rs:392`) reads JSONL only. Markdown inside JSON needs shell, JSON, fence and mermaid escaping all at once, so agents write terse one-liners.

## Scope
**In:** input detection, the fence-aware markdown parser, front matter, the `(recommended)` suffix, line-numbered errors, input-quality warnings (both formats), local-image upload that is atomic with the add, help text, SPEC/CHANGELOG.
**Out:**
- The data model, validation and names (TCK-97av).
- `question template`, the skill and the pointer from the warnings to the template (TCK-1fxx).
- Rendering (TCK-hg07).
- `question edit` (TCK-sydn), which reuses this parser.
- Markdown over the HTTP API.
- Reference-style images (`![a][id]`) and links to local non-image files. Both are left untouched.

## Design

**Detection** (`questions::parse_input`). Strip a UTF-8 BOM. If the first non-whitespace char is `{`, the input is JSONL (today's path plus 97av). Anything else is markdown. Empty input keeps the empty-batch error, reworded to show the markdown minimum (`# Your question?`) next to the JSONL one. CRLF is normalized to LF.

**Parser** (new `crates/ticket/src/questions/markdown.rs`; `questions.rs` becomes `questions/mod.rs`).
- It is a hand-rolled line scanner. The dependency tree has no markdown crate (`Cargo.lock` has no pulldown-cmark or comrak), and only a few block rules matter here. A scanner gives exact physical line numbers for free, and `plan set` (`plan.rs:84`) is the precedent.
- CommonMark block rules it honours:
  - **Fenced code:** an opening fence is up to 3 spaces of indent, then ≥3 `` ` `` or `~`; a backtick info string contains no backtick. The closing fence uses the same char, is at least as long, has ≤3 spaces of indent and nothing after it but whitespace. Inside a fence everything is content: `#`, `##`, `---` and image syntax.
  - **ATX headings:** up to 3 spaces of indent, then `#` or `##` followed by a space, a tab or end of line. An optional closing `#` sequence is stripped. `#tag` and `    # x` (indented code) are not headings.
- An unclosed fence is an **error**: `line N: code fence opened here is never closed — everything after it would become content`. Per CommonMark it would swallow the rest of the batch silently.
- Output: `Vec<ParsedQuestion { input: QuestionInput, lines: InputLines }>`.
  - `QuestionInput` is 97av's JSONL deserialize target: `question`, `context`, `suggestions[{text, detail, recommended}]`, `default`, `blocking`, `multiple`.
  - `InputLines { question, default, multiple, recommended: Vec<usize>, suggestions: Vec<usize> }` records the physical line of each construct.
- Both front-ends then call one 97av function, `question_from_input(input, &lines) -> Result<NewQuestion, TicketError>`. It normalizes (trims; empty means none) and validates, and its errors are `line N: …`. For JSONL every entry in `lines` is that line's number. This ticket asks 97av to factor that function out of `parse_batch`. No second set of validation rules exists.
- Structure:
  - Before the first `#`, only blank lines and the front matter are allowed. Anything else is an error: `line N: text before the first "# " question`.
  - The `#` text is trimmed. If it is empty: `line N: question must be non-empty`.
  - The lines up to the next `##` or `#` are the context.
  - The `##` text is trimmed and becomes `suggestions[].text`. If it is empty: `line N: option title must be non-empty`.
  - The lines up to the next `##` or `#` are the option's `detail`.
  - Bodies are kept verbatim apart from 97av's trim. `###` and deeper headings are content.
- **`(recommended)`:** a trailing ` (recommended)` on a `##` line, ASCII case-insensitive, after the closing-`#` strip. It sets `recommended: true` and is removed from the title. A literal title keeps it by escaping: `\(recommended)` is stored as `(recommended)` with no flag. A second recommended option fails with 97av's `at most one suggestion may be recommended (2 are)`, at the second `##` line.
- **`(default)` is not a suffix.** The default lives in front matter only, as the epic decided. A `##` ending in `(default)` gets a warning (`"(default)" is not a marker — use front matter "default: N"`), and the text is kept as written.
- **Front matter:** allowed only when the first non-blank line is `---`, and it runs to the next `---` line.
  - Unclosed: `line N: front matter is never closed`.
  - It is parsed with `serde_yaml` (already a runtime dependency, `Cargo.toml`) into `#[serde(deny_unknown_fields)] FrontMatter { default: Option<i64>, blocking: Option<bool>, multiple: Option<bool> }`. `multiple: true` marks a multiple-choice question (TCK-97av's `multiple`, q-mrbd2rx): the human may approve several options. It is front matter only, like `default` — there is no `##` suffix for it.
  - YAML errors are shifted to physical lines. Unknown keys get a message that names `default`, `blocking` and `multiple`.
  - **Scope (q-eycsebh, decided): front matter applies to one question.** With two or more `#`, any front matter is an error: `line 1: front matter applies to a single question — this call has 3 (lines 5, 14, 30); send one call per question, or drop the front matter`. `default`/`blocking`/`multiple` are per-question in the model, a silent copy onto every question is wrong for at least one of them, and `question edit` (one `#`) gets the same rule for free.
  - A `default:` out of range is reported at the `default:` line; `multiple: true` with fewer than two options (97av's rule) at the `multiple:` line.

**Warnings** (advisory, exit 0). These are `Output::advisories` lines carrying their own `warning:` prefix: stderr in markdown mode, `data.warnings` in `--json` (envelope `json_payload`, the `plan set` precedent at `plan.rs:911`). They fire for **both** formats because they run on the lowered input:
- `warning: line N: question "<first 60 chars>" has no context — say why you ask, what you found, what is at stake`
- `warning: line N: options 1, 3 have no detail — say what choosing each one means` (one line per question)
- the `(default)` warning above
- setext underlines: a `===` line, or a `---` directly under a paragraph line, in a body renders as a heading. The warning says to use `###`.
- `(recommended)` on a `#` line (it marks options, not questions)

**Local images.** In context and detail only (not in the question text or titles):
- Scope: inline `![alt](dest "title")` outside fences and single-line code spans.
- Local means the destination has no URL scheme (`^[A-Za-z][A-Za-z0-9+.-]*:`) and does not start with `//`, `#` or `assets/`.
- Path resolution:
  - `<…>` destinations are taken literally. Otherwise backslash escapes are removed and `%XX` is decoded.
  - The path resolves against the **caller's cwd**, exactly like `asset add` (`assets.rs:63-66`). `~` is not expanded: it is an error with a hint that the shell does not expand it inside a quoted heredoc.
- Reading and checking:
  - All reads happen **before the lock**: open, the `ASSET_MAX_BYTES` cap, non-empty, `sniff_mime`, `sanitize_asset_filename`.
  - Any failure is `line N: image ./x.png: <reason>`, and nothing is written.
  - A non-raster file (SVG) uploads with a warning that it will not display inline until TCK-2fpe.
- Naming and de-duplication:
  - The same path used twice in one call uploads once.
  - A live asset of the ticket with the same sha256 is **reused**: no new file, and the link points at its filename. This makes agent retries idempotent.
  - Otherwise the name is the sanitized basename, deduplicated with `-2` against live assets and the call's other uploads (`dedupe_asset_filename`, `assets.rs:493`).
  - The caption is the alt text when it is non-empty.
- The rewrite is `assets/<filename>`, with bytes outside `[A-Za-z0-9._~-]` percent-encoded. That is the form TCK-hg07's renderer resolves: `/^assets\/([^/]+)$/` → `decodeURIComponent` → the `assetUrls` filename map (`spa/src/lib/markdown/render.ts:184-188`, `Detail.svelte:158`). The title is kept.
- An existing `assets/<name>` reference that matches no live asset gets a warning, not an error.

**Atomicity (SPEC §10, TCK-5cra).** `add_with` gains `files: LocalFiles` (`Cwd(PathBuf)` from the CLI, `Disabled` from the API). Order:
1. Parse, validate and read images.
2. Take the lock, `stamp_actor` and run the import pass (`questions.rs:115-120`).
3. `ensure_unique_dir` and locate the dir. Compute names against `list_assets`.
4. Write each new file with `write_mirror_file_unrecorded` (`mirror/mod.rs:2465`).
5. One `BEGIN IMMEDIATE`: the new `Store::add_questions_with_assets(id, &[NewAsset], &batch)`. It contains the `add_asset` body as `add_asset_tx` (`store/assets.rs:67`), the mirror_state records, the `add_questions` body (`store/questions.rs:103`), and one FTS reindex.
6. If the transaction fails, delete the files from step 4 and return the error.

A crash between steps 4 and 5 leaves orphans that the reconcile adopts. That is §4.6's documented window, and a crash is not a failing command. After the commit come the regenerations, then the asset `created` and question `created` events.
- The shared preparation is factored out of `assets::add_with`: `prepare_asset(bytes, raw_name) -> PreparedAsset` (pure).

**Output.**
- Markdown: today's table. Then, when images were handled, one line each: `image ./shot.png → assets/shot.png (a-000012)` or `… (a-000007, already attached)`. Then the summary line.
- `--json` adds `images: [{source, filename, asset, reused}]`, only when non-empty (the additive convention).

**API** (`server/api.rs:1402-1440`). It stays JSON only. It passes `LocalFiles::Disabled`, so a server-local path is never read: the link is left verbatim with a warning. Uploading files the server can read on behalf of an HTTP client is an exfiltration path. The SPA has no question authoring, and a remote agent's local files are not the server's. Markdown over HTTP can be a follow-up.

**Help** (frozen contract). The `Add` doc comment (`cli/mod.rs:801`):
- Short: `Add questions from stdin (markdown, or JSONL)`.
- Long: a `plan set`-style paragraph (`help-tree.txt:871-874`) covering `#`/`##`, `(recommended)`, front matter `default`/`blocking`/`multiple`, `###`+ in bodies, fences are content, local images upload, JSONL when the first char is `{`.

## Contract impact
- **SPEC:**
  - §4.3: a new "Input" paragraph for the markdown form and its rules.
  - §4.6: assets may also arrive through `question add`.
  - §6: the tree comment becomes `# markdown (or JSONL) from stdin`, and the agent-loop example becomes a heredoc.
  - §10: no change (the rule is followed).
- **Goldens:** `help-tree.txt` (the question add/question help) and a new `question-add-images.md`. `MD_FMT_VERSION` moves (it folds into 97av's 11 if both land in one release, else 12).
- **No change:** `cli_tree` (no new command or flag; `question add` parse test unchanged), storage schema, event format (TCK-97av's v2 lines carry the lowered body; nothing format-specific is stored).
- **CHANGELOG** line.

## Acceptance criteria
- The heredoc example lands one question equal (`--json`) to the equivalent JSONL line.
- `##`, `---` and `![](x)` inside a ``` or ~~~ fence stay content.
- Three `#` in one call add three questions in order. Front matter with two or more `#` exits 1 and names the lines.
- Front matter `multiple: true` gives `multiple: true` in `--json`, the same as the JSONL key.
- Errors are `line N: …` (physical line), exit 1, and the DB, mirror and asset files are unchanged (TCK-5cra snapshot, `tests/cli/errors.rs`). The cases: text before the first `#`, an empty `#`/`##`, an unclosed fence or front matter, an unknown front-matter key, two recommended, `default` out of range, `multiple` with one option, a missing image, an oversized image.
- An empty context or option without detail exits 0, with `warning:` on stderr and `data.warnings`.
- `![s](./s.png)` creates the asset, the stored context reads `![s](assets/s.png)`, and the SPA shows the image. A retry reuses it. A same-name file with different bytes becomes `s-2.png`.
- A failed question insert after the files were written leaves no asset file.
- An API POST with a local path reads no file.

## Test plan
- `markdown.rs` units: fence rules (lengths, tilde vs backtick, indent, info string), ATX edge cases, the suffix and its escape, front matter, setext warnings, line mapping.
- `fuzz_props` extended: arbitrary text never panics, every error names a real line, and a rendered valid batch round-trips. Do this for both front-ends, and check markdown ≡ JSONL on the same `QuestionBody`.
- CLI tests in `tests/cli/questions*` with heredoc stdin, cwd-relative images and the poison-hook failure path.
- `tests/engine/assets.rs` for dedupe and reuse.
- An API parity test for `Disabled`.
- Goldens.

## Gates
- `just check` (goldens and SPA gates).
- `cargo test --features embeddings`.
- `scripts/e2e-loop.sh` (assets and discussion travel).
- A Playwright check that a question image renders, once TCK-hg07 has landed.

Commit `feat(TCK-vhsa): …` with SPEC and CHANGELOG.

## Risks / open points
- Front-matter scope: settled by q-eycsebh (single question only).
- Multi-line code spans and HTML blocks are not tracked: an image inside one would upload. This is documented.
- Lands after TCK-97av (names, `question_from_input`). TCK-sydn's `question edit` should take this markdown form with exactly one `#`.
