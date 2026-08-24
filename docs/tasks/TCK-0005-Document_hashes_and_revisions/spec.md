# Spec — Document hashes and revisions

Reference: SPEC §4.1 (`revision` = hash(desc_hash, spec_hash, metadata)), §4.2
(anchors reference the per-document hash).

## Canonicalization

Before hashing a document (description or spec):

1. Replace `\r\n` and lone `\r` with `\n`.
2. Strip a UTF-8 BOM if present.
3. Ensure exactly one trailing `\n` (empty document → empty string, no newline).

Store documents canonicalized too — the DB, the hash input, and the mirror file all
hold the same bytes (this also makes mirror file hashing deterministic, TCK-0011).

## Hash definitions

```rust
const HASH_LEN: usize = 16; // hex chars = 8 bytes

fn doc_hash(content: &str) -> String {
    let mut h = Sha256::new(); h.update(canonical(content).as_bytes());
    hex(&h.finalize())[..HASH_LEN].to_string()
}

fn revision(t: &Ticket) -> String {
    let meta = format!("{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        t.title, t.status, t.theme.unwrap_or("-"),
        t.release.map(|r| r.to_string()).unwrap_or("-".into()),
        t.closed_at.unwrap_or("-"), /* id included: */ t.id);
    let mut h = Sha256::new();
    h.update(t.desc_hash); h.update(0x1f); h.update(t.spec_hash);
    h.update(0x1f); h.update(meta.as_bytes());
    hex(&h.finalize())[..HASH_LEN].to_string()
}
```

`\u{1f}` (unit separator) delimits fields — no accidental concatenation collisions.

## Write-path integration

One helper, `recompute_hashes(&mut ticket)`, called by every mutation in
TCK-0004/0006 before persisting. Comments (TCK-0013) and questions (TCK-0015) call
`revision_only_refresh` which recomputes `revision` (metadata may have changed via
`modified_at`? no — `modified_at` is deliberately **not** hashed; otherwise every
touch would invalidate anchors-by-revision bookkeeping).

## Notes

- Truncation to 8 bytes: collision risk is irrelevant at personal-project scale and
  keeps frontmatter/CLI output short.
- Anchors store `target_revision` = the **document hash** (desc_hash or spec_hash
  of the target doc), not the composite revision — naming in code should make this
  unambiguous: `anchor.target_doc_hash`.

## Tests

- Canonicalization matrix (CRLF, BOM, missing/trailing newlines).
- Invariance: comment add / question add / link add → hashes unchanged, revision
  changed only if metadata changed (link/theme-name changes don't touch revision;
  document that links are outside revision scope).
- Property test: distinct tickets ⇒ distinct revisions across 10k samples.
