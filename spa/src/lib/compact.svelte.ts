// A phone-width or touch screen (TCK-sf0w; the query tokens.css uses for
// its 40px targets): menus open as bottom sheets there.
import { MediaQuery } from "svelte/reactivity";

// jsdom ships no matchMedia; browsers always do.
const query =
  typeof matchMedia === "function" ? new MediaQuery("(max-width: 767.98px), (pointer: coarse)", false) : null;

export const compact = {
  get current(): boolean {
    return query?.current ?? false;
  },
};
