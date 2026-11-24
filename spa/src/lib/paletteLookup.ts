// Which palette queries are worth a lookup by id (TCK-9hkw). The server
// reads the ids (`crates/ticket/src/lookup.rs`, SPEC §7 "Lookup by id");
// this only tells, without asking it, that a text holds none: a looser form
// of the same rules. What it lets through may still name nothing.

/** The characters of an id's suffix: no `i`, `l`, `o`, `u`. */
const ID = "[0-9a-hjkmnp-tv-z]";
/** `TCK-jva`, `q-ca1`, `TCK-jvaf-Title`. */
const WRITTEN = new RegExp(`^[a-z][a-z0-9-]*-${ID}+(?:[-_]|$)`, "i");
/** `jva`, `42`. */
const BARE = new RegExp(`^(?:\\d+|${ID}{3,})$`, "i");

function wordsOf(text: string): string[] {
  return text
    .split(/[^\p{L}\p{N}_-]+/u)
    .map((word) => word.replace(/^[-_]+|[-_]+$/g, ""))
    .filter((word) => word !== "");
}

/** Whether `text` holds an id with its code. */
export function isWrittenId(text: string): boolean {
  return wordsOf(text).some((word) => WRITTEN.test(word));
}

export function mayNameIds(text: string): boolean {
  const words = wordsOf(text);
  if (words.some((word) => WRITTEN.test(word))) return true;
  return words.length > 0 && words.every((word) => BARE.test(word));
}
