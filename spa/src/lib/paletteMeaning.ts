// Which palette queries are searched by meaning too (TCK-1qaa): a phrase.
// One word is what the text search is for, and ids say nothing.

import { isWrittenId } from "./paletteLookup.ts";

const WORDS_MIN = 2;
const LENGTH_MIN = 8;

/** The search takes a phrase, not a document: more than the model reads. */
export const MEANING_MAX = 2000;

export function wantsMeaning(text: string): boolean {
  const words = text.split(/\s+/).filter((word) => /[\p{L}\p{N}]/u.test(word) && !isWrittenId(word));
  return words.length >= WORDS_MIN && words.join(" ").length >= LENGTH_MIN;
}
