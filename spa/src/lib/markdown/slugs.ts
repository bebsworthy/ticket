// Heading ids as GitHub makes them (TCK-k59a), so that a link written for
// GitHub finds its heading here.
//
// Lower case; everything but letters, marks, digits, `_`-like punctuation,
// `-` and spaces is dropped; a space becomes `-` (two become two). A slug
// already taken gets `-1`, `-2`, …

const DROPPED = /[^\p{Alphabetic}\p{M}\p{Nd}\p{Pc}\- ]/gu;

/** The slug of a heading's text, before duplicates are told apart. */
export function slug(text: string): string {
  return text.toLowerCase().replace(DROPPED, "").replaceAll(" ", "-");
}

/** Slugs of one document, each once. */
export class Slugs {
  private taken = new Map<string, number>();

  next(text: string): string {
    const base = slug(text);
    let found = base;
    while (this.taken.has(found)) {
      const count = (this.taken.get(base) as number) + 1;
      this.taken.set(base, count);
      found = `${base}-${count}`;
    }
    this.taken.set(found, 0);
    return found;
  }
}

/** The ids of a document's headings and anchors in the DOM: no document can
 * name an element of the app. */
export const ANCHOR_PREFIX = "doc-";

/** The element a fragment names inside `root`: an anchor as written, or a
 * heading; GitHub does not mind the case. */
export function findAnchor(root: ParentNode, fragment: string): HTMLElement | null {
  let name = fragment;
  try {
    name = decodeURIComponent(fragment);
  } catch {
    // As written.
  }
  if (name === "") return null;
  const ids = [name, name.toLowerCase()].map((id) => ANCHOR_PREFIX + id);
  const all = [...root.querySelectorAll<HTMLElement>(`[id^="${ANCHOR_PREFIX}"]`)];
  for (const id of ids) {
    const found = all.find((el) => el.id === id);
    if (found) return found;
  }
  return null;
}
