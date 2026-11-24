## As built (2026-11-24)

- Line 127 is quoted. The three workflow files parse (Ruby's YAML parser), `ci.yml` with its six jobs; `TICKET_REQUIRE_SPA=1 cargo test --test server spa::` runs 9 tests, all green; `just check` green.
- Not verified on GitHub: the jobs cannot start while the account has a billing problem, and the file has not run since 2026-11-16, so a later step may be stale too.
