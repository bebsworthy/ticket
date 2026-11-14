---
id: TCK-nym7
was: TCK-0072

title: just install ships the embeddings feature

status: done
closed: 2026-08-28T17:20:01Z
status_changed: 2026-08-28T17:20:01Z

theme:

release:

created: 2026-08-28T17:18:18Z

blocks: []

related: []

parent:

rank:
---

# Description

`just install` currently runs a feature-less `cargo install`, so the daily-driver binary at ~/.cargo/bin/ticket lacks `ticket similar` / `ticket index` (hidden without the feature). The operator wants the personal install feature-on.

**Change**: the `install` recipe adds `--features embeddings`. Default builds (`cargo build`, `cargo test`, `just check`) and the CI feature-off leg stay exactly as they are — ADR 0002's "default builds gain zero dependencies" contract is untouched; only the install recipe opts in. `--locked` still holds: the feature deps are already resolved in Cargo.lock (CI's embeddings leg uses them).

**Runtime consequence** (informational): first `ticket index build` downloads the pinned ~23 MB MiniLM model to ~/.cache/ticket/models/ (TICKET_EMBED_MODELS_DIR overrides) and creates the embeddings tables lazily. fastembed stays pinned at =5.7.0 per ADR 0002 §2 amendment.

**Acceptance**: `just install` completes; `ticket --help` shows the `index` and `similar` commands; serve relaunches on the new binary.
