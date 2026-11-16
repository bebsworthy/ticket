// Ticket-id links (TCK-paa6) — a post-render DOM pass for MarkdownView's
// opt-in `linkifyIds`. Text outside `code`, `pre` and existing links that
// names a ticket of the CURRENT project (`<CODE>-<suffix>`, the router's
// alias shape) becomes `<a class="tid" href="/<code>/t/<ID>">`. A plain
// click calls `onopen(id)`; ⌘/ctrl-click opens a new tab natively. Clicks
// on a link never reach an enclosing control (an option card). Built from
// DOM nodes, never innerHTML.

const SKIP = new Set(["CODE", "PRE", "A", "KBD", "SCRIPT", "STYLE"]);

function escape(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** The pattern for `code`'s ids: the code as written, a dash, and a
 * lowercase hash or a number, standing alone as a word. */
export function ticketIdPattern(code: string): RegExp {
  return new RegExp(`(?<![0-9A-Za-z_-])${escape(code)}-[0-9a-z]{2,}(?![0-9A-Za-z_])`, "g");
}

/** Wrap every id of `code` in `root`'s text. */
export function linkifyTicketIds(
  root: Node,
  code: string,
  onopen: ((id: string) => void) | undefined,
  doc: Document = document,
): number {
  if (!/^[A-Za-z][A-Za-z0-9]*$/.test(code)) return 0;
  const pattern = ticketIdPattern(code);
  const texts: Text[] = [];
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      for (let el = node.parentElement; el !== null && el !== root; el = el.parentElement) {
        if (SKIP.has(el.tagName)) return NodeFilter.FILTER_REJECT;
      }
      return NodeFilter.FILTER_ACCEPT;
    },
  });
  for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) texts.push(node as Text);

  let count = 0;
  for (const text of texts) {
    const value = text.data;
    pattern.lastIndex = 0;
    if (!pattern.test(value)) continue;
    pattern.lastIndex = 0;
    const parts: Node[] = [];
    let at = 0;
    for (const match of value.matchAll(pattern)) {
      const id = match[0];
      const start = match.index ?? 0;
      if (start > at) parts.push(doc.createTextNode(value.slice(at, start)));
      const link = doc.createElement("a");
      link.className = "tid";
      link.href = `/${code}/t/${encodeURIComponent(id)}`;
      link.textContent = id;
      link.dataset.ticket = id;
      link.addEventListener("click", (event) => {
        event.stopPropagation();
        if (event.defaultPrevented || event.button !== 0) return;
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        if (!onopen) return;
        event.preventDefault();
        onopen(id);
      });
      parts.push(link);
      at = start + id.length;
      count++;
    }
    if (at < value.length) parts.push(doc.createTextNode(value.slice(at)));
    text.replaceWith(...parts);
  }
  return count;
}
