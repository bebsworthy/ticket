---
id: TCK-0126
title: 'Dependency audit gates, advisory fixes, dist drift check, unwrap lint'
status: done
theme:
release:
created: 2026-11-12T21:55:40Z
modified: 2026-11-12T21:55:42Z
closed: 2026-11-12T21:55:42Z
status_changed: 2026-11-12T21:55:42Z
history:
- todo@2026-11-12T21:55:40Z
- done@2026-11-12T21:55:42Z
revision: 695a8e902411da46
blocks: []
related: []
parent:
---

# Description

Tooling review findings, first group. No dependency scanning existed: cargo audit found 8 RustSec vulnerabilities (bundled SQLite CVE via libsqlite3-sys 0.38, rustls/webpki on the embeddings download path, unsound tokio/rustix) and npm audit 10 (2 critical, dev-only; devalue high in the shipped bundle). Fix them (rusqlite 0.40→0.42, cargo update, npm audit fix, vitest 3→4) and gate both trees in a new Audit workflow (push, PR, weekly). CI never verified the committed byte-deterministic dist against a fresh build — add that check. The no-unwrap/expect rule had no lint — deny clippy::unwrap_used/expect_used at the crate roots (tests exempt) and fix the 3 remaining calls.
