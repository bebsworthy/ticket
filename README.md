# Ticket

A deliberately simple task tracker for personal, single-user projects, optimized
as the primary tracking interface for LLM coding agents: one binary, one embedded
SQLite database per project, and a git-friendly markdown mirror.
Full specification: [docs/SPEC.md](docs/SPEC.md).

- MSRV: Rust **1.85** (`rust-version` in `Cargo.toml`; raised only when a
  dependency bump requires it, recorded as a deviation).
- Gates: `just check` — `cargo test` · `cargo clippy --all-targets -- -D warnings`
  · `cargo fmt --check` (same commands in `.github/workflows/ci.yml`).
