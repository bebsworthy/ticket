// Where the window scrolls on a Docs page (TCK-k59a). A link leads to the top
// or to its fragment; Back and Forward to where the reader was. The browser
// restores the latter too early: the document is not there yet.

const positions = new Map<string, number>();
let stepped = false;

const here = (): string => location.pathname + location.hash;

// Capture: before the router's own listener changes the route.
window.addEventListener(
  "popstate",
  () => {
    stepped = true;
    setTimeout(() => (stepped = false));
  },
  true,
);

/** Note where the reader is (the page's scroll listener). */
export function noteScroll(): void {
  positions.set(here(), window.scrollY);
}

/** Where this URL was left, when a history step just led here; else null. */
export function scrollToRestore(): number | null {
  return stepped ? (positions.get(here()) ?? null) : null;
}
