// Search-snippet highlight markers (TCK-0095). The server's FTS5
// `snippet()` wraps every matched term in `«…»` (store/fts.rs) — the CLI
// markdown output prints them as-is (a frozen contract), so the SPA owns
// the translation: split into text/mark segments and render the hits as
// `<mark>` through SnippetText.svelte. Never raw HTML — snippets are
// user-authored text; the segments render as plain text nodes.

export const MARK_OPEN = "«";
export const MARK_CLOSE = "»";

export interface SnippetSegment {
  text: string;
  mark: boolean;
}

/**
 * Split a marked snippet into alternating plain/hit segments. A `«`
 * opens a hit only outside one and a `»` closes only inside one — a stray
 * marker (a literal guillemet in the ticket text) stays literal text. An
 * unclosed hit runs to the end (FTS5 always closes; tolerate anyway).
 * Empty segments are dropped, adjacent same-kind runs merged.
 */
export function snippetSegments(snippet: string): SnippetSegment[] {
  const segments: SnippetSegment[] = [];
  let buffer = "";
  let inMark = false;
  const flush = (): void => {
    if (buffer === "") return;
    const last = segments[segments.length - 1];
    if (last && last.mark === inMark) last.text += buffer;
    else segments.push({ text: buffer, mark: inMark });
    buffer = "";
  };
  for (const char of snippet) {
    if (char === MARK_OPEN && !inMark) {
      flush();
      inMark = true;
    } else if (char === MARK_CLOSE && inMark) {
      flush();
      inMark = false;
    } else {
      buffer += char;
    }
  }
  flush();
  return segments;
}

/** The snippet with its highlight markers removed — for plain-text
 * surfaces (a `title` tooltip, an aria label). */
export function snippetPlain(snippet: string): string {
  return snippetSegments(snippet)
    .map((segment) => segment.text)
    .join("");
}
