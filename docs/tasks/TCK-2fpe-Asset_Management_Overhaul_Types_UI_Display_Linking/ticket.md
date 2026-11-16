---
id: TCK-2fpe

title: 'Asset management overhaul — types, UI, display, linking, embedding, editing, import'

status: backlog
closed:
status_changed: 2026-11-14T19:06:35Z

theme: web-ui

release:

created: 2026-11-14T19:06:35Z

blocks: []

related: [TCK-5kha, TCK-hg07, TCK-nmah]

parent:

rank: 4698112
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

## Children and implementation order (specced 2026-11-16)
Blockers are in brackets. Each child takes the next free `MD_FMT_VERSION`, `STORAGE_SCHEMA_VERSION` and SPEC number at merge.

1. **TCK-payc**: data-loss fix. Sync deletes a live asset file when a removed asset shares its name.
2. **TCK-4wqq**: media types. Kind, detection, serving headers, and the reference syntax per kind.
3. **TCK-5kha** [4wqq]: agent nudge. The skill rule and the `brief` assets section.
4. **TCK-33rh** [4wqq]: editing. Replace, caption, rename, versions, `assets.jsonl`, hash ids, schema v22.
5. **TCK-97s7** [4wqq]: `AssetViewer` / `AssetViewerDialog`, preview by kind.
6. **TCK-8n07** [payc, 33rh]: import and sync. Rename detection, conflicts C1–C5, cross-branch merges.
7. **TCK-sf0w** [33rh, 97s7]: panel redesign (mockup pending approval). It also owns the text-asset editor and the versions UI.
8. **TCK-xfx1** [33rh, 97s7, sf0w]: assets in markdown. The picker, paste and drop into editors, inline embeds.
