// Question drafts (TCK-7v8m), keyed at module level so a half-written
// text survives navigation: the question page remounts per qid (App's
// `{#key route}`), and the same question can be open on the page, in the
// inbox and in the detail panel — one draft for all three. TCK-paa6: the
// decision panel keeps one draft per box (`draftKey(qid, box)`).

export const questionDrafts = $state<Record<string, string>>({});

/** The draft key of one of a question's text boxes. */
export function draftKey(qid: string, box: string): string {
  return `${qid}#${box}`;
}

/** Drop a draft once its text was sent. */
export function clearQuestionDraft(key: string): void {
  delete questionDrafts[key];
}
