// The ticket reference menu (TCK-ag4w): which chip has it open. One menu for
// the app (components/TicketRefMenu.svelte, mounted by App): the chips are
// renderer DOM, and the text under the menu re-renders when a link is made.

import type { RefRow } from "../api/refs.ts";

export interface RefMenuTarget {
  code: string;
  /** The ticket the text is on: what gets linked. */
  self: string;
  /** The ticket the chip names. */
  target: RefRow;
  /** Where the chip is on screen. */
  rect: DOMRect;
  /** Back to the chip, or to the one that took its place. */
  refocus: () => void;
}

export const refMenu: { open: RefMenuTarget | null } = $state({ open: null });

export function openRefMenu(at: {
  code: string;
  self: string;
  target: RefRow;
  chip: HTMLElement;
  host: HTMLElement;
}): void {
  const { code, self, target, chip, host } = at;
  const chips = (): HTMLElement[] => [...host.querySelectorAll<HTMLElement>(".tref")];
  const index = chips().indexOf(chip);
  refMenu.open = {
    code,
    self,
    target,
    rect: chip.getBoundingClientRect(),
    refocus: () => chips()[index]?.querySelector<HTMLElement>(".tref-more")?.focus({ preventScroll: true }),
  };
}
