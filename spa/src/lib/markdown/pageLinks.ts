// A click on a link of a rendered project document (TCK-k59a): a plain one
// routes, a fragment too (the page scrolls to it).

import { isPlainClick, router } from "../router.svelte.ts";

/** Whether the click was on such a link. */
export function followPageLink(event: MouseEvent): boolean {
  const link = (event.target as Element | null)?.closest?.<HTMLAnchorElement>("a.md-page, a.md-fragment");
  if (!link) return false;
  if (isPlainClick(event)) {
    event.preventDefault();
    const href = link.getAttribute("href") ?? "";
    router.go(href.startsWith("#") ? location.pathname + location.search + href : href);
  }
  return true;
}
