# TCK-0047 — rustfmt drift chore

## Problem

The tree was formatted by an older stable's rustfmt. The default
toolchain's newer rustfmt (1.95/1.97 — new call-breaking style) flagged
48 sites across 16 files, so `cargo fmt --check` (local AND CI's
floating-stable gate) failed regardless of any code change.

## Fix

One-off `cargo fmt` on the default toolchain. Verified pure formatting:
the hunks are exclusively one-arg-per-line call reflows; `cargo test`
exit 0 (60 result-lines, 0 failures), clippy -D warnings clean, and
`cargo fmt --check` clean under BOTH 1.95 and 1.97 (CI's floating
stable resolves to either). CONVENTIONS gains the per-generation note
so the next toolchain update doesn't re-cause the confusion.
