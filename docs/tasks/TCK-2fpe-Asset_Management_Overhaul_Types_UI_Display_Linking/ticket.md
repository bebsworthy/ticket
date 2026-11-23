---
id: TCK-2fpe

title: 'Asset management overhaul — types, UI, display, linking, embedding, editing, import'

status: done
closed: 2026-11-23T23:53:32Z
status_changed: 2026-11-23T23:53:32Z

theme: web-ui

release:

created: 2026-11-14T19:06:35Z

blocks: []

related: [TCK-5kha, TCK-hg07, TCK-nmah]

parent:

rank:
---

# Description

Assets (TCK-0086–0088) work at the storage level but are weak everywhere a person or an agent touches them. Scope, from the user (2026-11-14):

1. **Types.** Detect and store real media types: images, SVG, HTML, markdown, JSON, mermaid (`.mmd`), PDF, text. Today `.html` lands as `application/octet-stream`.
2. **Asset UI.** The current panel is poor; redesign how a ticket's assets are listed, added (drop, paste, pick), captioned, renamed and removed.
3. **Display.** Preview by type: images inline + lightbox; SVG as `<img>`; HTML in a sandboxed iframe (no scripts, no same-origin); markdown rendered; mermaid via TCK-hg07; PDF/text viewers; everything else a download.
4. **Linking.** Reference an asset from a description, spec, comment or question with correct syntax (a link for non-images — `asset add` currently always prints image syntax); a picker in the editor; stable references that survive renames.
5. **Embedding.** Inline display inside description / spec / comments / questions (images, SVG, mermaid, HTML preview cards), not just in the assets panel; local-path images in question markdown upload as assets (TCK-vhsa).
6. **Editing.** Replace an asset's bytes or caption (new version, old one kept or tombstoned) — from the UI by the user, and from the CLI by an agent (`asset replace`/`asset update`); text assets (HTML/SVG/md) editable in place.
7. **Import / sync.** Hand-added or git-pulled files under `assets/` adopt cleanly, renames/deletes reconcile, conflicts surface with the usual two commands; the merge story for binary assets across branches.

Bug first: asset URLs open in the wrong project — TCK-nmah. Agent nudge for storing agreed artifacts: TCK-5kha.

Split into child tickets before implementing; agree the UI with a mockup (and attach it — see TCK-5kha).

## Children and implementation order (specced 2026-11-16, reviewed 2026-11-23)
Each child takes the next free `MD_FMT_VERSION`, `STORAGE_SCHEMA_VERSION` and SPEC number at merge.

**Done:** TCK-payc (data-loss fix), TCK-4wqq (media types), TCK-5kha (agent nudge), TCK-97s7 (viewer and previews).

**Left, in order** (blockers in brackets; TCK-rcvp lands before all of them, so the asset log names agents correctly from its first line):

1. **TCK-5yyv** [4wqq]: the asset log `assets.jsonl`, hash ids, the family's only migration. Split from TCK-33rh on 2026-11-23.
2. **TCK-33rh** [5yyv]: editing. Replace, caption, rename, versions, former names.
3. **TCK-8n07** [payc, 33rh]: import and sync. Rename detection, conflicts C1–C5, cross-branch merges. Parallel with 4 and 5.
4. **TCK-sf0w** [33rh, 97s7]: panel redesign (mockup approved 2026-11-23, attached to the ticket). It also owns the text-asset editor and the versions UI.
5. **TCK-xfx1** [33rh, 97s7, sf0w]: assets in markdown. The picker, paste and drop into editors, inline embeds.
