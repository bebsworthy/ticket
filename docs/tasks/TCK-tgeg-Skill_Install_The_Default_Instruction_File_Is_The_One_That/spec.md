## Contract

The default of the instructions decision (prompt, `--yes`, non-TTY) is the union of:

1. per agent, its file: `AGENTS.md` for zcode and cursor. For claude `CLAUDE.md`; but `AGENTS.md` when `CLAUDE.md` has no block and reads `AGENTS.md`: it imports it (`@AGENTS.md` or `@./AGENTS.md`, a word of its own, outside fenced code) or is the same file (a symlink);
2. every file that already has the block, any version, so no copy stays old.

`--instructions` and a typed answer are followed as given. The report of a default says when `CLAUDE.md` reads `AGENTS.md`. No CLI tree, help or golden change.

## Tests

Engine: no files; claude with an importing `CLAUDE.md`, with and without the block in `AGENTS.md`; block in `CLAUDE.md` and an import; block only in `AGENTS.md` without an import; symlink; import in a fence or inside a word; `all`; the prompt's default; a flag wins; a second install changes nothing.
