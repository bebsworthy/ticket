// Fixture for the anchored-comment editor spike (TCK-0022): assembled from
// the trickiest constructs in this project's own specs — code fences, a table
// shaped like SPEC §4.1's, the §4.2 comment example's long lines, plus the
// multibyte gauntlet (CJK, astral emoji + ZWJ, regional-indicator flags,
// combining marks), escapes, entities and a 300-char single line.
//
// This module is the single source of truth for the fixture; the cross-check
// harness serializes it to a file for the Rust CLI (`spec set`).

const FENCE = '```';

export const FIXTURE_MD = [
  '# Fixture — anchored-comment editor spike (TCK-0022)',
  '',
  'Paragraph with **bold**, *emphasis*, `inline code`, a [link](https://example.com/docs "title"),',
  'an escape \\*not emphasis\\* and an entity &amp; and a hard break  ',
  'after two spaces. The cat jumps on the table.',
  '',
  '## Table (shaped like SPEC §4.1)',
  '',
  '| Field | Type | Notes |',
  '| :--- | ---: | :--- |',
  '| `id` | string | Ticket id (TCK-NNNN) |',
  '| `desc_hash` / `spec_hash` | string | Content hashes — anchors reference these |',
  '| `from` | string | `L3-C1` — line-char start … |',
  '',
  '## Unicode gauntlet',
  '',
  '- CJK: \u9879\u76ee\u770b\u677f contains multibyte \u6c49\u5b57.',
  '- Emoji: single \u{1F600} astral, family \u{1F468}\u200D\u{1F469}\u200D\u{1F467} with ZWJ, flag \u{1F1F3}\u{1F1F4} regional indicators.',
  '- Combining: cafe\u0301 has combining acute, a\u0308 umlaut, and \u0BA8\u0BBF Tamil combining.',
  '',
  '## Long line (300 chars — reproduces `L?-C27x`-style anchors)',
  '',
  'The cat jumps on the table. The cat jumps on the table. The cat jumps on the table. The cat jumps on the table. The cat jumps on the table. The cat jumps on the table. The cat jumps on the table. The cat jumps on the table. The cat jumps on the table. The cat jumps on the table.',
  '',
  '## Code fence (from crates/ticket/src/hashes.rs)',
  '',
  FENCE + 'rust',
  '// canonicalize_document: CRLF/CR → LF, strip BOM, exactly one trailing LF',
  'fn canonicalize(content: &str) -> String {',
  '    let unified = content.replace("\\r\\n", "\\n"); // 😀 CJK 注释',
  '    unified.trim_end_matches(\'\\n\').to_string()',
  '}',
  FENCE,
  '',
  '> Blockquoted paragraph with `code` and **bold** inside — 项目看板 😀.',
  '',
  '1. ordered item one',
  '2. ordered item two',
  '   - nested bullet with 😀 emoji and 汉字',
  '',
  '```',
  'plain fenced block, no language',
  'second line',
  '```',
  '',
  'Trailing paragraph after everything else.',
  '',
].join('\n');

// Canonicalization torture inputs for the JS↔Rust canonicalizer parity check
// (mirrors hashes::canonicalize_document; the harness compares against what
// the CLI actually stores).
export const CANON_CASES = [
  {
    name: 'crlf + bom + trailing newlines',
    raw: '﻿line one\r\nline two 😀\r\r\n\n\n',
    expected: 'line one\nline two 😀\n',
  },
  {
    name: 'lone cr',
    raw: 'a\rb\r',
    expected: 'a\nb\n',
  },
  {
    name: 'only newlines → empty',
    raw: '\n\n\n',
    expected: '',
  },
  {
    name: 'already canonical (idempotent)',
    raw: 'x\n',
    expected: 'x\n',
  },
  {
    name: 'no trailing newline',
    raw: '项目\n看板',
    expected: '项目\n看板\n',
  },
];
