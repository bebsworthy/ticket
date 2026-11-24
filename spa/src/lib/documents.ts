// A ticket's documents (TCK-071v), in reading order: asked, planned,
// happened. One list, so a pane, a comment or a link of one is a pane, a
// comment or a link of all.

import type { ContentTarget } from "../api/types.ts";

export const DOCUMENTS: readonly ContentTarget[] = ["desc", "spec", "report"];

/** How a sentence names each one. */
export const DOC_NAMES: Record<ContentTarget, string> = {
  desc: "description",
  spec: "spec",
  report: "report",
};

/** How a heading or a tab names it. */
export function docTitle(target: ContentTarget): string {
  return DOC_NAMES[target].replace(/^./, (c) => c.toUpperCase());
}

export function isDocument(value: string | null): value is ContentTarget {
  return DOCUMENTS.some((target) => target === value);
}

/** One of something per document. */
export function perDocument<T>(make: (target: ContentTarget) => T): Record<ContentTarget, T> {
  return { desc: make("desc"), spec: make("spec"), report: make("report") };
}
