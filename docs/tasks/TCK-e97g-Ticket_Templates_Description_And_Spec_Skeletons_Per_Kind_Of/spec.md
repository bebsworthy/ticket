# Proposal

Templates are markdown files in the task dir; `task new --template` and the composer start a ticket from one. Decided: a template fills the spec too, and the todo-without-spec check learns skeletons (q-yxq540a); `init` writes three by default, and an existing project can install them (q-ztam8px).

## What I found

- `<task_dir>/_templates/` needs no work in the mirror: `ticket sync` ignores it (tried), as `_themes` and `_docs` it is no ticket folder.
- The similarity problem (TCK-6se1) is done: a heading is embedded with its section, and a heading alone is dropped. HTML comments of a skeleton must not bring it back: they are left out of what is embedded.

## 1. A template

`<task_dir>/_templates/<name>.md`, committed, and optionally `<name>.spec.md` beside it. `<name>` is a slug (`[a-z0-9-]`, up to 40).

```markdown
---
title: Bug report            # shown in the picker; default: the name
status: backlog              # optional
theme: core                  # optional
release: 3                   # optional
---
## Problem

<!-- what happens, and how to see it -->

## Done when
```

- The files are the authority, as documents are: no table, no import, no mirror row. Read when used.
- The body of `<name>.md` is the description; `<name>.spec.md` is the spec (no frontmatter). Byte for byte after canonicalization, HTML comments included (the page does not show them).
- Frontmatter keys are the ones above. Another key, a bad status, an unknown theme, a file over 64 KiB, or a spec part that is not a skeleton (§2) makes that template invalid: it is listed with the reason, and using it exits 1. The others still work.
- A `.spec.md` without its `.md` is a problem of that name, not a template.

## 2. Skeletons

A text is a **skeleton** when nothing is left after taking out HTML comments, heading lines, thematic breaks, and empty list items and checkboxes (`-`, `- [ ]`, `1.`). Blank is the simplest skeleton. Anything in a code fence counts as text.

- `Ticket::todo_without_spec` becomes "in todo and the spec is a skeleton": one function, used by the readiness flag, the advice, `ready`, and the board/list/detail of the web UI. The web UI takes the server's flag; where it decides by itself, the same rule with the same test table.
- As a template's spec part must be a skeleton, a spec that still equals its template always counts as blank. No record of which template was used is needed.
- A spec with one line of text counts as written.
- `spec` outline and "N lines" stay as they are.

## 3. CLI

- `task new --template <name> <TITLE>`: creates with the template's status, theme and release, its description and spec, in one transaction. A flag given wins. An unknown name exits 1 and lists the names; nothing is created. With `--key`, a hit applies nothing.
- `ticket template list` (name, title, status, theme, spec yes/no, problem) and `ticket template show <name>`. No add or remove: they are files.
- `ticket template install`: writes the built-in ones (bug, feature, spike) whose files do not exist. An existing file is never changed (`kept`); a second run writes nothing. Reports each file as `written` or `kept`.
- `ticket init` does the same after creating the project; `--no-templates` leaves it out. Its output names the files. Init on an already initialized project (`--force-register`) writes none.

The built-in ones are short, with guidance in comments:

| Name | Description | Spec |
|---|---|---|
| bug | Problem · Expected · Steps · Done when | Cause · Fix · Tests |
| feature | Why · What · Done when | Design · Contract · Tests · Out of scope |
| spike | Question · Why now · Time limit | Approach · Findings |

None sets a status, theme or release.

## 4. API and web UI

- `GET /api/projects/{CODE}/templates` → `[{name, title, status, theme, release, description, spec, problem?}]`. `POST …/tasks` takes `template`.
- The composer gets a "Template" select, left out when there is none. Choosing one sets status, theme and release where the user has not chosen; description and spec are filled on create. The command palette lists "New <title>".
- Editing templates: in an editor. The Docs view does not reach the task dir, and this does not change it.

## 5. Documents

SPEC §4.1 (create; blank spec), §5.2 (the folder), §6, §7, §8 (init), version; `MD_FMT_VERSION` and goldens; README; SKILL.md: "use `--template` when the project has one that fits (`ticket template list`)"; CHANGELOG.

## 6. Tests

- Engine: each key, each invalid file, flags over template, `--key` hit, CRLF and BOM, empty body, symlinks out of the folder not followed, names with `..` or `/` refused.
- Skeleton rule: a table (comments over several lines, an unclosed comment, fences, nested empty items, a lone emphasis, tables); the built-in spec parts are skeletons; the same table against the SPA's copy if there is one.
- CLI: goldens; the failing create writes nothing; `install` twice; `install` beside a changed file; `init` with and without `--no-templates`.
- Server parity; unit and e2e of the composer (pick, override the theme, create: description and spec are there, the card has the no-spec flag when moved to todo).
- Sync: a project with templates audits clean; adoption, `--repair` and a branch switch leave the folder alone.

## Decisions I took (debatable first)

1. **The spec part must be a skeleton**, so "unchanged counts as blank" needs no bookkeeping. Standing text (gates, say) goes into a comment or AGENTS.md.
2. **Two files** rather than a separator inside one.
3. **Existing projects get nothing by themselves**; `template install` is the way in.
4. **No placeholders, no "save as template".**

## Size

M.

## Out of scope

Triggered tickets (TCK-ebse, which will use templates), default links, intake forms, templates for questions or reports.
