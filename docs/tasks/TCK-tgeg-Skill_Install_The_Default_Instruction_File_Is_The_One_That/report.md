## Result

`ticket skill install` no longer adds a second block when `CLAUDE.md` already leads to `AGENTS.md`.

- The default is `Instructions::default_for` (`crates/ticket/src/skill/mod.rs`); the prompt, `--yes` and a run without a TTY share it.
- The report of such a default reads `instructions: agents (default for claude — CLAUDE.md reads AGENTS.md)`.
- SPEC 0.9.86 §8. `just check` and the embeddings leg are green.

## Decisions made on the way

- When the two names are one file, the block goes into the file itself, whichever name it has: an atomic write through the link would replace the link by a copy.
- A file that already has both the import and a block is refreshed, not cleaned: removing a block is `skill uninstall`'s job.
- The help of `--instructions` is unchanged (frozen); it still gives the plain pairing as the default.
