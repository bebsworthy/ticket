# docs/tasks — the TCK project's markdown mirror

This directory is the live mirror of this repository's own tracker (project
`TCK`), written by `ticket`. One directory per ticket (`ticket.md`,
`spec.md`, `history.log`, `discussion.jsonl`, generated `questions.md`,
`assets/`), the theme registry in `_themes/`, purges in `_purged.log`.

Use the CLI (`ticket list`, `ticket task <ID>`) rather than editing files by
hand; hand edits import on the next command, or surface as conflicts in
`ticket sync`. The format is specified in [SPEC.md §5.2](../SPEC.md).
