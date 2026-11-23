// Question drafts (TCK-7v8m), keyed at module level so a half-written
// text survives navigation: the question page remounts per qid (App's
// `{#key route}`), and the same question can be open on the page, in the
// inbox and in the detail panel — one draft for all three. TCK-paa6: the
// decision panel keeps one draft per box; TCK-st5d: per project too.

import { questionKey } from "./questionKey.ts";

export const questionDrafts = $state<Record<string, string>>({});

/** The draft key of one of a question's text boxes. */
export function draftKey(project: string, qid: string, box: string): string {
  return `${questionKey(project, qid)}#${box}`;
}

/** Drop a draft once its text was sent. */
export function clearQuestionDraft(key: string): void {
  delete questionDrafts[key];
}
