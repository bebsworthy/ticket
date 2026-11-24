## Contract

`ticket task <ID> desc|spec patch [--allow-empty]`, the patch on stdin. Output, JSON shape (`op: "patch"`), re-anchoring, artifact hint, actor and mirror write are those of `set`.

**Input.** Canonicalized like a document (CRLF and lone CR to LF, BOM dropped). The first line that is not blank picks the form: `<<<<<<< SEARCH` is blocks; `---`, `diff --git ` or `@@` is a unified diff; anything else (empty stdin too) is refused with the block form in the error.

**Blocks.**
- Markers are 7 or more `<`, `=` and `>`; trailing blanks are ignored. Only blank lines may stand between blocks.
- The opening line sets the marker length of its block. Markers of another length are content: that is how a document that holds marker lines is edited. A marker line of the block's own length inside it is ambiguous and refused, with the hint to lengthen the markers.
- SEARCH and REPLACE are their lines joined by LF, without a last line break, so SEARCH may be part of a line. A blank first or last SEARCH line matches a blank line only (a match never ends half way between two lines).
- REPLACE with no line deletes; a match of whole lines goes with its line break. REPLACE of one blank line leaves a blank line. SEARCH with no text is an error.

**Diff.**
- Each `@@` hunk is an edit of whole lines: context + `-` = SEARCH, context + `+` = REPLACE. Numbers and heading text after `@@` are ignored.
- An empty line in a hunk is an empty context line; at the end of a hunk it is dropped. `\ …` lines are ignored.
- `--- x` in a hunk is a deleted `-- x`, unless `+++ ` and `@@` lines follow: then it is a second file.
- Refused: two files, a hunk with no context or deleted line, no hunk at all, any other line outside a hunk, a hunk line with another first character.

**Apply.** In order, each edit on the result of the one before, inside the write transaction. Each SEARCH must match exactly one place (overlapping matches count). 0 or several: `invalid`, exit 1, nothing written; the message names the edit and the count, the lines of the matches, or the closest line; `details: {target, op, edit, edits, matches}`. A result that is empty needs `--allow-empty`. A patch that changes nothing is a no-op, as for `set`.

**HTTP API:** no route. Its clients save whole documents under `expect_revision`, which already refuses stale text. The core is `content_expecting_with`, so a route is one line later.

## Code

- `task/patch.rs`: pure parse + apply. `ContentOp::Patch` in `task/mod.rs`, over `ContentTarget`.
- `Store::rewrite_ticket_content`: the one content write path, with the new text computed from the stored one in the transaction; `set_ticket_content_expecting` goes through it.
- One help text (`PATCH_HELP`) for every document's `patch`.

## Tests

Unit (parse, apply, a generated-diff property), in-process (both targets, re-anchoring, imported hand edit, guard, nothing written), CLI wiring, tree, error rows, goldens (`MD_FMT_VERSION` 29). SPEC, CHANGELOG, README, ARCHITECTURE, SKILL.md.
