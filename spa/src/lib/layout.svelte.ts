// The shell's layout (TCK-f5at): the sidebar's fold, and the width it
// leaves the page. Views lay themselves out by that width, not by the
// window's, so a media query can't say it; a size container can't either
// (position: fixed inside one is relative to it: drawer, composer, menus).
import { MediaQuery } from "svelte/reactivity";

const KEY = "ticket.spa.sidebar";
/** Folded below this window width unless the human chose. */
const ROOMY = 1200;
const OPEN = 208;
const FOLDED = 52;
const REM = 16;

type Choice = "open" | "folded";

// jsdom ships no matchMedia; browsers always do.
const measured = typeof matchMedia === "function";
const phoneQuery = measured ? new MediaQuery("(max-width: 48rem)", false) : null;

class Layout {
  private choice = $state<Choice | null>(null);
  private width = $state(window.innerWidth);
  /** The phone panel is open. */
  panel = $state(false);

  constructor() {
    window.addEventListener("resize", () => {
      this.width = window.innerWidth;
    });
  }

  /** Read the stored choice (the shell, on mount). */
  load(): void {
    try {
      const value = localStorage.getItem(KEY);
      this.choice = value === "open" || value === "folded" ? value : null;
    } catch {
      this.choice = null;
    }
  }

  /** Phone width: no sidebar but a panel, and the fold does not apply. */
  get phone(): boolean {
    return phoneQuery?.current ?? false;
  }

  get folded(): boolean {
    return this.choice === null ? this.width < ROOMY : this.choice === "folded";
  }

  toggle(): void {
    this.choice = this.folded ? "open" : "folded";
    try {
      localStorage.setItem(KEY, this.choice);
    } catch {
      // private mode — the choice still works in-memory
    }
  }

  /** What the sidebar takes from the window, px. */
  get side(): number {
    return this.phone ? 0 : this.folded ? FOLDED : OPEN;
  }

  /** The page is narrower than `px`. */
  under(px: number): boolean {
    return measured && this.width - this.side < px;
  }

  /** The page (`overlay`: the window, for what lies over the page) is
   * narrower than `rem`. */
  underRem(rem: number, overlay = false): boolean {
    return this.under(rem * REM - (overlay ? this.side : 0));
  }

  /** The question surfaces: there is room for the ticket drawer beside the
   * question (PeekDrawer's `docked` and its hosts). */
  get docks(): boolean {
    return measured && !this.underRem(62.5);
  }
}

export const layout = new Layout();
