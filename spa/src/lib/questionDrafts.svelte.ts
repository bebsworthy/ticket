// Question answer drafts (TCK-7v8m), keyed by qid at module level so a
// half-written answer survives navigation: the question page remounts per
// qid (App's `{#key route}`), and the same question can be open on the
// page, in the inbox and in the detail panel — one draft for all three.

export const questionDrafts = $state<Record<string, string>>({});

/** Drop a draft once its text was sent (an answer, or a clarify note). */
export function clearQuestionDraft(qid: string): void {
  delete questionDrafts[qid];
}
