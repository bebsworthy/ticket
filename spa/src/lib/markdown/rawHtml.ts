// What the raw HTML of a project document stands for (TCK-k59a), and the
// HTML comments of a ticket's documents (TCK-e97g). No markup
// from a file enters the DOM: the renderer only learns which scroll targets
// a piece names, whether it is a line break, and whether a reader should see
// its source. Comments, bare anchors and `<br>` show nothing; they stay
// tracked leaves, hidden by CSS, so that every source character is mapped.

export interface RawHtml {
  /** `id`/`name` of its `<a>` tags. */
  anchors: string[];
  /** Its `<br>` tags. */
  breaks: number;
  /** Nothing in it is for the reader. */
  hidden: boolean;
  /** A bare `<a …>` without its `</a>`. */
  opensAnchor: boolean;
}

const COMMENT = /<!--[\s\S]*?(?:-->|$)/g;
const ANCHOR = /<a((?:\s+[a-zA-Z_:][\w:.-]*(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>`]+))?)*)\s*\/?>/gi;
const ATTRIBUTE = /([a-zA-Z_:][\w:.-]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g;
const BREAK = /<br\s*\/?>/gi;

const COMMENTS_ONLY: RawHtml = { anchors: [], breaks: 0, hidden: true, opensAnchor: false };

/** An html node of comments alone, as a ticket's documents hide it; null for
 * any other. */
export function readComments(value: string): RawHtml | null {
  return value.replace(COMMENT, "").trim() === "" ? COMMENTS_ONLY : null;
}

/** Read one html node; `anchorOpen`: a hidden `<a>` waits for its `</a>`. */
export function readRawHtml(value: string, anchorOpen = false): RawHtml {
  const anchors: string[] = [];
  let open = anchorOpen ? 1 : 0;
  let rest = value.replace(COMMENT, "");
  rest = rest.replace(ANCHOR, (tag, attributes: string) => {
    const names: string[] = [];
    let target = null;
    for (const [, key, double, single, bare] of attributes.matchAll(ATTRIBUTE)) {
      const text = double ?? single ?? bare ?? "";
      if (/^(?:id|name)$/i.test(key as string) && text !== "") names.push(text);
      if (/^href$/i.test(key as string)) target = text;
    }
    anchors.push(...names);
    // A link, or an `<a>` that names nothing, is for the reader.
    if (target !== null || names.length === 0) return tag;
    if (!tag.endsWith("/>")) open += 1;
    return "";
  });
  rest = rest.replace(/<\/a\s*>/gi, (tag) => {
    if (open === 0) return tag;
    open -= 1;
    return "";
  });
  let breaks = 0;
  rest = rest.replace(BREAK, () => {
    breaks += 1;
    return "";
  });
  return { anchors, breaks, hidden: rest.trim() === "", opensAnchor: open > 0 };
}
