// Keys pressed inside a surface with shortcuts of its own (TCK-sf0w: the
// assets panel and the surfaces it opens) never reach the page's or the
// board's single-key shortcuts. Modified keys (⌘K, ⌘S) and `?` do.

/** Keep a plain key to the surface that heard it. Escape passes: a floating
 * layer closes on it from the document. */
export function ownKeys(event: KeyboardEvent): void {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.key === "Escape" || event.key === "?") return;
  event.stopPropagation();
}

/** The event is about text being edited, not about the surface. */
export function inEditable(target: EventTarget | null): boolean {
  return (
    target instanceof Element &&
    target.closest('input, textarea, select, [contenteditable]:not([contenteditable="false"])') !== null
  );
}
