//! The `contract` test binary (TCK-q9f7): the frozen-contract checks —
//! the rendered-markdown goldens (`render_golden`), the CLI tree and help
//! text (`cli_tree`), and the `--json` envelope (`envelope`). The golden
//! data itself stays in `tests/golden/` (hard-coded by
//! `scripts/check-goldens.sh`), which is why this target is not named
//! `golden`.
//!
//! Filter by module: `cargo test --test contract render_golden::`.

#[path = "../common/mod.rs"]
mod common;

mod cli_tree;
mod envelope;
mod render_golden;
