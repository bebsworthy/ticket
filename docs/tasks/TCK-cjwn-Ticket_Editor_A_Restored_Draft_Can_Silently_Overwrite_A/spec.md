## Build

`spa/src/lib/editor.svelte.ts` only, plus its wiring in `Detail.svelte` and the two project-document components.

- A stored draft keeps the **text it was made from** (key `ticket.spa.draft.<id>.<tab>#base`), in every pane. The `keepsBase` switch goes.
- When the server's text lands and a stored draft is restored over it: the draft is stale when that text differs from the one it was made from, or when that one is not known (a draft stored before this change, or typed before the text was there). Otherwise it is current, with the revision that landed.
- A stale restored draft shows the notice and the mark on its tab as any stale pane; its save is the explicit overwrite.
- The text, not the revision, decides: a ticket's revision also moves with its title, status, theme, release, assignee and its other documents. The exact text is stored, not a hash, so there is no wrong "unchanged".
- The two keys are never mixed: if the draft or its base cannot be stored, the base is gone and the draft is stale when it comes back.
- Nothing is saved before the server's text has landed.

Other ways to lose or overwrite a text in the same code are fixed only if an e2e test reproduces them.

## Tests

- e2e (`stale.spec.ts`): description, spec and report: a draft, the page gone, the text changed by the CLI, the page opened again: notice, one Save overwrites. Status, theme, another document and a comment do not make it stale, and it saves in one go. A draft without a base is stale.
- Unit (`editor.test.ts`, `docEdit.test.ts`): the same rules on the pane, a full storage, a document of other bytes but the same text.
