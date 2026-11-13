# Question editing (reword in place)

Add an `edit` operation to the question loop so a poorly-worded question can
be clarified in place instead of the current `resolve` + re-`add` workaround
(which leaves a dead qid and splits the thread). The question log stays clean.

## Surfaces to touch

- **CLI** — `ticket task <ID> question edit <qid>`, JSON patch on stdin
  (`{"question": "…", "suggestions": [{"text": "…"}…]}`); suggestions replace
  wholesale, same shape as `question add`. Output prints the updated question.
- **Store** — new op in `store/questions.rs` (never raw SQL — FTS reindex of
  the question text must happen through the store layer). Sibling invariance:
  follow the comment/question rule — bump ticket `modified_at` only, not
  hashes/revision.
- **API** — `PATCH /api/tasks/{id}/questions/{qid}` mirroring the CLI payload;
  SSE announce so open Q&A panels update live.
- **SPA** — edit affordance in the Q&A panel (mirrors comment edit UX);
  respect whatever lifecycle guard we ratify.
- **Contracts** — SPEC §4.3 (edit step + guard), §6 CLI tree (frozen: goldens
  move in the same diff; MD_FMT_VERSION if output format changes), §7, §8;
  CHANGELOG line in the same commit.

## Lifecycle guard (needs ratification — see questions)

Draft: editing allowed while `open` only. Once a suggestion is approved or a
free answer is written, the question is the fixed referent of that answer and
rewording it would rewrite what was agreed.

## Acceptance criteria

- `question edit` rewords text and replaces suggestions; `question list` /
  `task show` reflect it immediately.
- Editing outside the ratified guard fails cleanly (exit 1 / API 4xx), no
  partial write.
- FTS `--scope questions` finds the new wording, not the old.
- `questions.md` mirror view regenerates (generated view — no import surface,
  no sync implications).
- API PATCH + SSE frame verified; SPA edit flow in Playwright.
- `just check` green; SPEC + CHANGELOG updated in the same commit.
