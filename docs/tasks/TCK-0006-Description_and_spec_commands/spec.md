# Spec — Description and spec commands

Reference: SPEC §6 (tree), TCK-0005 (canonicalization/hashes).

## Behavior

- `desc get` / `spec get`: print stored bytes verbatim (already canonical).
  JSON mode: `{"ok":true,"data":{"target":"spec","hash":"…","content":"…"}}`.
- `desc set` / `spec set`: read stdin to EOF → canonicalize → store → recompute
  doc hash + revision (TCK-0005) → `modified_at` → mirror hook → print summary:
  `spec: 12 → 31 lines · hash 4f2a→9c11 · rev 77bd0231→e0f5aa42`.
- `desc append` / `spec append`: ensure existing content ends with exactly one
  `\n`, then `\n` + canonical(new) (one blank line between blocks), same pipeline.
- `--allow-empty` on set: stores empty string (hash of ""), append on empty just sets.

## Implementation notes

- Shared `content_cmd(target, op, input)` — desc/spec differ only in field and
  mirror filename; no duplicated logic.
- Stdin read: raw bytes → `String::from_utf8` (error names encoding + byte offset;
  markdown is text, binary input is a user mistake).
- Markdown mode of `set` echoes the summary line only (not the whole ticket) —
  agents re-read with `desc get` when they need the body.

## Tests

- Byte-exact round-trip for tricky content: code fences with backticks, CRLF input,
  no trailing newline, unicode, very long lines.
- append separation on: empty doc, doc without trailing newline, doc ending in
  fenced block (blank line before new content keeps fences intact).
- Hash/revision change verification per TCK-0005 definitions.
