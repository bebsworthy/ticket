---
id: TCK-5kha

title: 'Artifacts with the ticket — store and nudge agreed mockups, diagrams and decisions'

status: done
closed: 2026-11-16T23:09:45Z
status_changed: 2026-11-16T23:09:45Z

theme: agent-integration

release:

created: 2026-11-14T19:00:32Z

blocks: []

related: [TCK-1fxx, TCK-2fpe, TCK-7v8m, TCK-hg07, TCK-tdvj]

parent:

rank:
---

# Description

## From the user

Original description (2026-11-14), verbatim except the "Gaps" section, which has moved (see below):

> **Problem.** Designs get agreed in conversation (a mockup, a diagram, a decision table) and never reach the ticket: TCK-7v8m's agreed question-page mockup existed only in a chat widget until the user noticed. The implementer later works from prose and re-derives (or misremembers) what was agreed. Assets exist (`ticket task <ID> asset add`, TCK-0086–0088) but nothing tells the agent to use them, and they handle non-image artifacts poorly.
>
> **Nudge (agent side)**
> - Skill rule: **when the human agrees a mockup, diagram, schema, sample output or any artifact, attach it to the ticket in the same turn** (`asset add`, with a caption saying what was agreed and when) **and link it from the description or spec**. Superseded versions stay attached but the link points to the agreed one.
> - Prefer source over pictures: the HTML/SVG/mermaid source of a mockup (reviewable, diffable), plus a screenshot if useful.
> - `brief` lists the ticket's assets with captions, so the implementer sees the agreed artifacts.
> - Possibly a `asset add` hint when a spec mentions "mockup"/"diagram" but has no asset (cheap heuristic; optional).
>
> **Done when** An agent following the skill attaches an agreed artifact unprompted; the detail page shows it; `brief` mentions it; HTML/SVG get correct types and previews.

**Moved:** the "Gaps found attaching the first one (2026-11-14)" section now lives in **TCK-4wqq** (types and reference syntax), where it is quoted verbatim. Its preview item belongs to **TCK-97s7**. The "HTML/SVG get correct types and previews" clause of *Done when* is satisfied by those two tickets, not here.

## Problem

Agents never attach agreed artifacts, because nothing tells them to. The skill only mentions assets as question images (`crates/ticket/src/skill/SKILL.md:311–312`). The managed AGENTS.md/CLAUDE.md block, which is always in context, does not mention them at all (`skill/mod.rs:68–76`). `brief` compiles description, spec, questions, links and comments but no assets (`brief.rs:39–118`, `render/mod.rs:1239–1330`), so a sub-agent handed a brief never learns that a mockup exists.

## Scope

**In:** the skill rule, an optional managed-block line (see the question filed on this ticket), the `## Assets` section of `brief`, and the content-write hint.

**Out:** detection, types and reference syntax (TCK-4wqq, the blocker). Previews (TCK-97s7). `asset update`/replace, which is needed to re-caption a superseded version from the CLI (TCK-33rh). The rule below therefore asks the agent only to *move the link*, never to edit an old caption.

## Design

### 1. Skill rule: `crates/ticket/src/skill/SKILL.md`

This is the single embedded source (`skill/mod.rs:51`, `include_str!`). It has no version of its own: `skill install` rewrites any installed copy whose bytes differ. Add a new section between `## Asking the human` and `## Parallelize the backlog`, with this exact text:

```markdown
## Agreed artifacts

When the human agrees a mockup, diagram, schema, sample output or any
other artifact, attach it to the ticket **in the same turn** — never leave
it only in chat or a scratch file:

    ticket task <ID> asset add mockup.html --caption "Question page mockup — agreed 2026-11-14"

`asset add` prints a `reference:` line (image syntax for images and SVG,
a link for everything else); put it in the description or spec
(`desc append` / `spec append`) next to the decision it records.

- **Source over pictures.** Attach the HTML, SVG, mermaid (`.mmd`),
  markdown or JSON source: it is reviewable and diffable. Add a
  screenshot beside it when that helps.
- **Superseded versions stay.** When a new version is agreed, attach it
  as a new asset and move the link to it; never remove the old one.
- The caption says what was agreed and when. `ticket task <ID> brief`
  lists every asset, so the implementer starts from the agreed artifact.
```

The command-list sync test (`tests/engine/skill.rs:615`) is unaffected because no command changes. After merge, the dogfood copy (`.claude/skills/ticket/SKILL.md`) is refreshed by `ticket skill install` in a separate `chore:` commit, following the 4ad75b5 precedent.

### 2. Managed block: v2 → v3 (recommended; question filed)

The skill loads on trigger, but agreement happens mid-conversation, often while the skill is not loaded. That is exactly how TCK-7v8m's mockup was lost, and why the user now keeps a personal memory rule for it. The fix is to append one sentence to `BLOCK_INNER` (`skill/mod.rs:68`) and bump `BLOCK_BEGIN` to `(v3)`:

```
When the human agrees a mockup, diagram or other artifact, attach it in
the same turn (`ticket task <ID> asset add <file> --caption …`) and link
it from the spec.
```

The any-version replacement already exists (`skill/mod.rs:62–104`), so re-running `skill install` swaps the block in place. If the answer is "no", drop this step: everything else stands.

### 3. `brief` lists assets

`brief_with` (`brief.rs:39`) loads `resolved.store.list_assets(id, false)` (live only) and passes it to `render::task_brief` as a new `assets: &[Asset]` parameter. The renderer adds a block **after `## Spec` and before `## Open questions`**, omitted when there are no live assets. Asset-free briefs keep their exact bytes, so `brief-full.md`, `brief-minimal.md`, `brief-parent.md` and `brief-clarify.md` do not move:

```
## Assets

Files in docs/tasks/TCK-7v8m-Questions_UI_V2/assets/ — `linked` marks the ones the description or spec references.

- a-000004 · question-page-v2.html · html · 14.2 KiB · linked from spec
  Question page mockup — agreed 2026-11-14
- a-000003 · question-page-v1.html · html · 11.0 KiB
  First draft (superseded)
```

- The rows come newest first: `created_at` descending, ties by id, so the latest agreed version leads. Not id order: after TCK-33rh, ids are `a-xxxxxxx` hash ids, which do not sort by age. The ids print as stored (counter ids until 33rh, hash ids after); nothing here parses an id, and 33rh re-pins `brief-assets.md`. The fields are id, filename, `kind` (from TCK-4wqq), human size, and the `linked from description|spec|description, spec` marker. The caption, when present, goes on a continuation line, as in the `## Assets` show section.
- The directory is the brief's existing `mirror_dir` (`brief.rs:80`) plus `/assets/`. Agents read the files in place, so `asset get` is not needed.
- `linked` comes from a new helper `assets::doc_references_asset(doc: &str, filename: &str) -> bool`. It looks for `assets/<file>` in either spelling, the raw filename or TCK-4wqq's percent-encoded form, followed by `)`, `>`, whitespace, `#`, `?` or end of text, so `a.png` does not match `a.png.bak`. TCK-33rh extends it to the asset's former names, since those keep resolving after a rename (q-zs4442w default).
- The server's brief route calls `brief_with`, so the CLI and API stay byte-identical by construction.

### 4. The hint (optional, cheap)

On `desc|spec set|append`, the CLI and the content PUT share the core `task/mod.rs:785` `content_expecting_with`. At the success return (`:895`), it attaches one stderr hint through `Output::with_hint` (`envelope.rs:132`; precedent `questions/mod.rs:301`) when **all** of these hold:
- the written document matches `\b(mockups?|wireframes?|diagrams?|screenshots?)\b`, case-insensitively;
- the ticket has no live assets;
- the document contains no `assets/` reference and no ```` ```mermaid ```` fence (an inline diagram already *is* the artifact).

```
hint: the spec mentions a mockup but TCK-xxxx has no assets — attach the agreed artifact: ticket task TCK-xxxx asset add <file> --caption "<what was agreed, when>"
```

The hint names the first matched word and the target document (`description`/`spec`). It never changes the exit code or the JSON, and it stops on its own once one asset exists. "schema" is left out on purpose: in this codebase it mostly means the storage schema. The function is `content_artifact_hint(target, doc, live_assets) -> Option<String>` in `task/mod.rs`.

## Contract impact

- **SPEC:**
  - §6: the `brief` bullet (`:682` area) gains the `## Assets` section rule.
  - §9: the skill teaches agreed artifacts.
  - §8: block v3, if approved.
  - Version bump and a CHANGELOG line ("re-run `ticket skill install`").
- **Goldens:** new `brief-assets.md` and a bump of `MD_FMT_VERSION` to the next free value at merge (expected 17, after TCK-4wqq's 16).
- **Not touched:** help-tree, cli_tree, storage schema, events.
- **Block test:** `tests/engine/skill.rs:174–209` pins the v2 text, so it moves to v3 if approved.

## Order and contract numbers

Family merge order, with blockers in brackets: 1 TCK-payc → 2 TCK-4wqq → 3 TCK-5kha [4wqq] → 4 TCK-33rh [4wqq] → 5 TCK-97s7 [4wqq] → 6 TCK-8n07 [payc, 33rh] → 7 TCK-sf0w [33rh, 97s7] → 8 TCK-xfx1 [33rh, 97s7, sf0w]. 97s7 may run in parallel with 5kha and 33rh, and 8n07 in parallel with 97s7 and sf0w.

Every ticket takes **the next free number at merge**, never one written in a spec: the SPEC version (0.9.25 today), `MD_FMT_VERSION` (15 today, `render/mod.rs:200`) and `STORAGE_SCHEMA_VERSION` (21 today, `consts.rs:41`). This ticket moves the SPEC version and `MD_FMT_VERSION` (expected 0.9.28 and 17). TCK-33rh, which merges after it, edits the same `SKILL.md` (its command block) and re-pins `brief-assets.md` for hash ids.

## Acceptance criteria

1. SKILL.md carries the section verbatim, and `skill install` writes it.
2. `brief` on a ticket with two assets, one of them referenced from the spec, prints the section exactly as above. An asset-free brief is byte-identical to today's.
3. `spec set` with "the agreed mockup" on an asset-less ticket prints the hint on stderr and exits 0. After `asset add`, the same write prints no hint. A doc with a mermaid fence prints none.
4. If the block question is approved: a fresh install writes a v3 block, and a v2 block is replaced in place.

## Test plan

- `tests/contract/render_golden.rs`: `brief-assets.md`, plus the unchanged existing brief goldens.
- `tests/engine/assets.rs`: `doc_references_asset` edge cases (prefix names, percent-encoded destinations, `#`/`?` suffixes).
- `tests/cli/content.rs`: hint on and off (word match, assets present, mermaid fence, an existing `assets/` ref) and the exit code.
- `tests/engine/skill.rs`: the block v3 bump; SKILL.md contains `## Agreed artifacts`.
- `tests/server/parity.rs`: the brief route still equals the CLI with assets present.

## Gates

`just check` · `cargo test --features embeddings` · `scripts/check-goldens.sh`. No SPA, perf or sync change, so no e2e. One commit: `feat(TCK-5kha): artifacts with the ticket — skill rule, brief assets, hint`.

## Risks and open points

- Whether the skill rule actually changes agent behavior can only be checked by use. The "attaches unprompted" clause of *Done when* is validated by dogfooding, not by a test.
- The hint's word list may fire on prose like "no diagram needed". It goes to stderr only and disappears once an asset exists, which keeps the cost acceptable.
- The brief shows `kind`, so it depends on TCK-4wqq (`Asset.kind`). That is the reason for the blocked-by edge.
