# Question revision (reopen a resolved question)

## Ratified design (owner, 2026-10-23, in chat)

- **Shape — a `reopen` verb.** `ticket task <ID> question reopen <qid>`: `resolved` → `answered`, mirroring comment `close|reopen`. Revision then uses the existing verbs (`answer` overwrites, `approve` approves), and the agent `resolve`s again after acting on the new decision. `answer`/`approve` stay refused on `resolved` — resolved still means "acted on"; reopen is the explicit way back.
- **Superseded decision — overwrite + mark revised.** The new answer replaces the old (today's `answer` overwrite semantics). The question gains a `revised` date (set by `reopen`), shown in CLI markdown, `--json`, `questions.md`, the brief, and the SPA, so the log says the decision changed after it was resolved. No answer-history table.
- **Approvals — reopen clears them.** `reopen` resets every suggestion's `approved` flag and keeps the answer text, so the new decision is whatever is approved/answered next. No `unapprove` verb.

## Edge rules (draft — confirm while building)

- `reopen` on `open`/`answered` → Invalid (idempotent-error, like `resolve` on resolved).
- Reopened with approvals cleared and no answer text → the question would satisfy neither answered condition; land in `open` in that case (status always derivable: approved ≥1 or answer ⇒ answered).
- Deleted ticket → the usual `deleted_mutation_error`.
- Bumps ticket `modified_at` only (sibling invariance — comment/question rule); FTS reindex not needed unless the answer text changes (it does not on reopen).

## Surfaces

- **Store** — `reopen_question` in `store/questions.rs`; migration adds `revised_at` to `questions` (append-only, bump `STORAGE_SCHEMA_VERSION`).
- **CLI** — `question reopen <qid>` in the §6 tree (frozen: goldens move in the same diff; `MD_FMT_VERSION` if the question block format changes for `revised`).
- **API** — reopen endpoint mirroring the CLI; SSE `question` announce.
- **SPA** — `Reopen` on resolved questions in the Q&A panel (and inbox if it lists resolved).
- **Contracts** — SPEC §4.3 lifecycle (`resolved → answered` via reopen, `revised` field), §6, §7; CHANGELOG line in the same commit. Skill text: teach agents to `reopen` + re-answer when an owner reverses a decision, never to leave a stale decision of record.

## Related

- TCK-0091 (reword a question's text) — separate concern; its q-000026 (edit guard on answered/resolved) should be answered consistently with this: wording stays frozen once answered, decisions are revised via reopen.

## Acceptance criteria

- `reopen` → `answer` → `resolve` on a resolved question round-trips; `question list` / `task show` / `questions.md` / brief show the new answer and `revised`.
- Approvals are cleared by reopen; the status rule above holds.
- Invalid states fail cleanly (exit 1 / API 4xx), no partial write.
- `just check` green; `cargo test --features embeddings` green; Playwright green for the SPA reopen flow.
