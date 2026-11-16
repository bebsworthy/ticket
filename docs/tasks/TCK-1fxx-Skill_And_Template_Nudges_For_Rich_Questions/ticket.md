---
id: TCK-1fxx

title: Skill and template nudges for rich questions

status: done
closed: 2026-11-16T18:09:56Z
status_changed: 2026-11-16T18:09:56Z

theme: agent-integration

release:

created: 2026-11-14T18:43:50Z

blocks: []

related: [TCK-5kha]

parent: TCK-1hys

rank:
---

# Description

Teach agents to write questions a human can decide alone. Three parts: a question-writing standard in the skill, a `question template` command that prints the format, and warnings that point at it.

## Decision (epic TCK-1hys, 2026-11-14 — settled)
Markdown heredoc input (TCK-vhsa); an option is a title plus free markdown, with no pros/cons structure. A pros/cons list or a table is ordinary markdown the agent may write. Missing context warns and never refuses. Clarify is a flag; the agent answers it by editing the question in place.

## Problem
The skill's only question example is `{"question":"Use A or B?","suggestions":[{"text":"A"},{"text":"B"}]}` (`skill/SKILL.md:98-100`). The managed AGENTS.md/CLAUDE.md block says `question add` takes "(JSONL stdin)" (`skill/mod.rs:70`). The `brief` footer says "(JSONL on stdin)" (`render/mod.rs:1140`). All three teach the format that produces context-free questions.

## Scope
**In:** SKILL.md text; `question template`; the warning hint; the managed block (v2); the brief footer; help; goldens.
**Out:** the parser and warnings themselves (TCK-vhsa), `blocking` semantics (TCK-97av q-zhvj5xh), the clarify flag and `question edit` (TCK-6cbv, TCK-sydn).

## Design

**`ticket task <ID> question template`** is a new read-only leaf. A flag such as `question add --template` was rejected: a flag that turns a stdin-reading mutation into a print-only read muddles both the stdin contract and the help.
- It resolves the id (canonical form; `NotFound` on an unknown ticket). It takes no lock, runs no import pass and writes nothing.
- It prints the ready-to-paste command for this ticket through `Output::raw`, byte-exact:

````text
ticket task PRJ-k3v9 question add <<'EOF'
---
default: 1      # optional: the option you take if nobody answers
blocking: true  # optional: you will not proceed on this point without an answer
multiple: false # optional: true when the human may approve several options
---
# One-line question, ending in "?"

Why you ask, what you found (file:line, numbers, links), what is at stake.
A ```mermaid block or an image (./shot.png uploads) when it explains faster.

## First option (recommended)
What choosing it means: effect, cost, risk, what changes for the user.
Prose, a list or a table, whichever explains it.

## Second option
…
EOF
````

- `--json` returns `{ticket, template}`, where `template` is the heredoc body without the `ticket … <<'EOF'` and `EOF` lines.
- The YAML comments are legal: TCK-vhsa parses front matter with `serde_yaml`. TCK-vhsa's parser and this template must agree: a test pipes the template body into `question add` and expects exit 0 with no warnings.

**Warnings point at it.** When `question add` emits any input-quality warning from TCK-vhsa (no context, no detail, `(default)`, setext, `(recommended)` on `#`), it adds one hint per call: `hint: \`ticket task <ID> question template\` prints the question format`. It uses `Output::with_hint`, so it goes to stderr in both modes, never into JSON, and is exit-neutral (`envelope.rs:66-71`).

**Managed block v2** (`skill/mod.rs:57-73`). `BLOCK_BEGIN` becomes `(v2)`, which replaces v1 blocks in place through the version-agnostic matcher. The sentence reads: ask humans via `ticket task <ID> question add` (a markdown heredoc on stdin; `question template` shows the form). `block_text_is_spec_verbatim` (`tests/engine/skill.rs:170`) is re-pinned. The repo's own AGENTS.md block updates on the next `ticket skill install`, as a CHANGELOG note.

**`brief` footer** (`render/mod.rs:1140`): `- ask: \`ticket task <ID> question add\` (markdown on stdin — \`question template\` shows the form); \`question resolve <qid>\` after acting on an answer`.

**SKILL.md.**
- `## Commands`: add `ticket task <ID> question template`. The sync test (`tests/engine/skill.rs:588`) requires every live leaf to be listed.
- The stdin list leads with the heredoc form and keeps JSONL as "also accepted (first char `{`): keys `question`, `context`, `suggestions[].text`/`detail`/`recommended`, `default`, `blocking`, `multiple`". This supersedes the one-line key list that TCK-97av adds.
- New section **`## Asking the human`**, placed after Workflow etiquette:
  1. **The standard.** The human decides from the question alone: no chat scrollback, no code open. The `#` line is one decidable question. The context says why you ask now, what you found (file:line, measurements, links) and what breaks or costs what. Each option says what choosing it means: the effect, the cost, the risk. A table, pros/cons bullets or a diagram are fine when they explain faster, and nothing parses them. Mark at most one `(recommended)` and say why in its body. Set `default` when you will go ahead with an option if nobody answers. One concern per question, and batch related ones in one call.
  2. **Worked example, bad then good.** *Bad:* `# Use A or B?` with options `## A` / `## B` and no bodies (it prints two warnings). *Good:* a full heredoc. The question is `# Invalidate the search cache on every write, or on a 500 ms debounce?`. The context gives the measured write rate and a small `mermaid` sequence diagram of write → reindex → SSE. It has two options with prose bodies, one a two-row table of latency vs. consistency, and `(recommended)` on one. Front matter `default: 1`. The SKILL.md example uses a 4-backtick outer fence so the inner `mermaid` fence survives.
  3. **When to set `blocking`.** Write this against TCK-97av's recommended default: `blocking` is a marker only. Set `blocking: true` only when you will not proceed on this point without an answer: an irreversible or costly choice (schema or public contract, deleting data, spending money), or a product call you have no basis to make. Then continue with other work, or end your turn; never poll. Otherwise leave it off, set `default`, proceed with the default, note in the spec that the answer may change it, and act on the answer when it comes. Today `blocking` is shown to the human (inbox, `question list`, `task show`) but does not stop `next` handing out the ticket. If q-zhvj5xh lands the scheduler variant, add one sentence here.
  4. **When to set `multiple`** (q-mrbd2rx). Set `multiple: true` only when the options are not alternatives — the human may sensibly take several at once ("which of these cleanups should I do?", "which platforms must the release cover?"). Then each option must stand alone, approve adds instead of replacing, and you act on every approved option. Leave it off for a choice between alternatives (the default): approve then replaces, so the human can change their mind. Never use `multiple` to mean "A plus part of C" — that is a free answer. A multiple question needs at least two options; `default` and `(recommended)` still name a single option.
  5. **Answering a clarify flag.** When `question list` (or `brief`) shows an open question flagged for clarification with the human's note, the question was not decidable. Rewrite it in place with `ticket task <ID> question edit <qid>`: the same markdown form, exactly one `#`. Address the note in the context or option bodies, keep the qid, and never re-ask it as a new question or answer it in chat. The edit clears the flag. Editing also works on an answered question (q-5eq4p1a), but changing its options (or `multiple`) clears the human's approvals and the question is open again — do that only to fix a real mistake or answer a clarify, and say in the context what changed. The command shape follows TCK-sydn/TCK-6cbv; the orchestrator aligns the wording when those land.
  6. Images: reference local files (`./shot.png`) and they upload; don't paste base64.
- SPEC §9: the taught items gain "the question-writing standard (context, option detail, recommended, default, blocking, multiple) and answering a clarify flag".

**Help** (frozen). The `QuestionCommand::Template` doc comment reads `Print the question format as a ready-to-paste \`question add\` heredoc for this ticket`. TCK-vhsa's `question add` long help gains a final sentence: "`question template` prints the skeleton."

## Contract impact
- **CLI tree:** a new leaf `question template`.
  - `cli_tree` gets a parse test entry (`tests/contract/cli_tree.rs:379`).
  - Root and `task` help per-ticket lists (`help-tree.txt:101,144`) become `question add|list|answer|approve|resolve|reopen|template`.
  - SPEC §6 tree gets a new line.
- **Goldens:** `help-tree.txt`, the three `brief-*.md`, and a new `question-template.md`. `MD_FMT_VERSION` moves (it shares a bump with TCK-vhsa/TCK-97av when they ship in one release).
- **Unchanged:** storage schema and event format.
- **SKILL.md** (sync test) and SPEC §9 (the block text is not quoted in SPEC).
- **CHANGELOG:** re-run `ticket skill install` to pick up the new skill and block.

## Acceptance criteria
- `question template` prints the heredoc with the canonical id and exits 0; on an unknown id it exits 1 `not-found`. Its body piped into `question add` exits 0 with no warnings.
- A context-free `question add` prints the warnings plus exactly one `hint:` naming `question template`. `--json` stdout carries `data.warnings` and no hint.
- `skill install` replaces a v1 block with v2 in place; surrounding bytes are preserved.
- SKILL.md's command list passes the sync test, and its good example is accepted by `question add` with no warnings (a test extracts the fenced example from `SKILL_MD` and runs it in a hermetic world).

## Test plan
- `tests/cli/questions*`: template output (golden), unknown id, round-trip into `add`, hint on/off.
- `tests/engine/skill.rs`: block v2 pin, v1 → v2 replacement, the sync test.
- A new test that the SKILL.md example parses warning-free.
- Brief goldens.

## Gates
`just check` and `cargo test --features embeddings`. No SPA or sync change, so Playwright and e2e-loop are not needed. Commit `feat(TCK-1fxx): …` with SPEC and CHANGELOG.

## Risks / open points
- The blocking guidance depends on q-zhvj5xh (TCK-97av). The clarify paragraph depends on TCK-sydn/TCK-6cbv's verb; it is written generically.
- Agents with an already-installed v1 skill keep the old guidance until they re-install. There is no auto-detection, which is acceptable.
