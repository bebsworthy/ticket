// The ticket views' URLs, shared filters and origins (TCK-jg75).

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import TicketViews from "../src/routes/TicketViews.svelte";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import { lastLane, lastView } from "../src/lib/lastView.ts";
import { consumeNewTicketRequest } from "../src/lib/newTicket.svelte.ts";
import { createPeek } from "../src/lib/peek.svelte.ts";
import { canonicalPath, router } from "../src/lib/router.svelte.ts";
import {
  noSharedFilters,
  parseSharedFilters,
  sharedFilterCount,
  sharedFiltersParams,
} from "../src/lib/sharedFilters.ts";
import { currentSection, newTicketIn, originOf, projectPath, views } from "../src/lib/ticketViews.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { fakeApi, mountInto, navigate, settled } from "./helpers.ts";

const here = (): string => location.pathname + location.search + location.hash;

async function back(to: string): Promise<void> {
  history.back();
  await settled(() => expect(here()).toBe(to));
}

beforeEach(() => {
  localStorage.clear();
  consumeNewTicketRequest();
  navigate("/");
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("view URLs", () => {
  it("the bare project URL opens the last view, query and hash kept", () => {
    navigate("/TCK?parent=TCK-0001#x");
    expect(here()).toBe("/TCK/board?parent=TCK-0001#x");
    expect(router.route).toEqual({ name: "board", code: "TCK" });
    for (const view of ["list", "timeline", "streams", "board"]) {
      navigate(`/TCK/${view}`);
      navigate("/TCK?peek=TCK-0002");
      expect(here()).toBe(`/TCK/${view}?peek=TCK-0002`);
    }
    // Per project.
    navigate("/TCK/streams");
    navigate("/ALP");
    expect(here()).toBe("/ALP/board");
  });

  it("/:code/history is the timeline's old name", () => {
    navigate("/TCK/history?range=7d#x");
    expect(here()).toBe("/TCK/timeline?range=7d#x");
    expect(router.route).toEqual({ name: "timeline", code: "TCK" });
    expect(views.options.range).toBe("7d");
  });

  it("/:code/plan is Streams' old name (TCK-01fd)", async () => {
    navigate("/TCK/board");
    router.go("/TCK/plan?theme=web-ui&peek=TCK-0002#x");
    expect(here()).toBe("/TCK/streams?theme=web-ui&peek=TCK-0002#x");
    expect(router.route).toEqual({ name: "streams", code: "TCK" });
    expect(views.shared.theme).toBe("web-ui");
    // Replaced, not pushed: Back does not land on the old URL.
    await back("/TCK/board");
    expect(canonicalPath("/TCK/streams")).toBeNull();
    expect(canonicalPath("/TCK/plan/x")).toBeNull();
  });

  it("a last view stored as plan opens Streams (TCK-01fd)", () => {
    localStorage.setItem("ticket.spa.view.TCK", '"plan"');
    expect(lastView("TCK")).toBe("streams");
    navigate("/TCK?theme=web-ui");
    expect(here()).toBe("/TCK/streams?theme=web-ui");
    expect(localStorage.getItem("ticket.spa.view.TCK")).toBe('"streams"');
  });

  it("the old Board/List toggle seeds the last view once; Timeline keeps the last of the two", () => {
    localStorage.setItem("ticket.spa.board.TCK.view", '"list"');
    expect(canonicalPath("/TCK")).toBe("/TCK/list");
    navigate("/TCK/timeline");
    expect(lastView("TCK")).toBe("timeline");
    expect(lastLane("TCK")).toBe("list");
    navigate("/TCK/board");
    expect(lastLane("TCK")).toBe("board");
  });

  it("stored junk or no storage at all opens the board", () => {
    localStorage.setItem("ticket.spa.view.TCK", '"themes"');
    localStorage.setItem("ticket.spa.board.TCK.view", "{");
    expect(canonicalPath("/TCK")).toBe("/TCK/board");
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("denied");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("denied");
    });
    navigate("/TCK/list"); // remembers: must not throw
    navigate("/TCK");
    expect(here()).toBe("/TCK/board");
  });
});

describe("shared filters", () => {
  it("parse and serialize round-trip; malformed values are no filter", () => {
    const filters = { theme: "web-ui", release: 0, q: "a b", parent: "TCK-0001", ready: true };
    expect(sharedFiltersParams(filters).toString()).toBe("theme=web-ui&release=0&q=a+b&parent=TCK-0001&ready=1");
    expect(parseSharedFilters(`?${sharedFiltersParams(filters)}`)).toEqual(filters);
    expect(sharedFilterCount(filters)).toBe(5);
    expect(parseSharedFilters("?theme=&release=x&q=&parent=&ready=no&zoom=day")).toEqual(noSharedFilters());
    expect(sharedFilterCount({ ...noSharedFilters(), q: "  " })).toBe(0);
  });

  it("view links carry the filters and that view's own options", () => {
    navigate("/TCK/board?theme=web-ui&q=smu&group=theme");
    expect(views.href("board", "TCK")).toBe("/TCK/board?theme=web-ui&q=smu&group=theme");
    expect(views.href("list", "TCK")).toBe("/TCK/list?theme=web-ui&q=smu&group=theme");
    expect(views.href("timeline", "TCK")).toBe("/TCK/timeline?theme=web-ui&q=smu");
    expect(views.href("streams", "TCK")).toBe("/TCK/streams?theme=web-ui&q=smu");
    expect(views.href("board", "ALP")).toBe("/ALP/board");

    router.go(views.href("timeline", "TCK"));
    views.setOption("range", "7d");
    views.setShared("release", 3);
    expect(here()).toBe("/TCK/timeline?theme=web-ui&release=3&q=smu&range=7d");
    router.go(views.href("board", "TCK"));
    expect(here()).toBe("/TCK/board?theme=web-ui&release=3&q=smu&group=theme");
    router.go(views.href("timeline", "TCK"));
    expect(here()).toBe("/TCK/timeline?theme=web-ui&release=3&q=smu&range=7d");
  });

  it("Ready travels to every view and clears with the rest (TCK-p3gf)", () => {
    navigate("/TCK/timeline?ready=1");
    for (const view of ["list", "timeline", "streams"] as const) {
      expect(views.href(view, "TCK")).toContain(`/TCK/${view}?ready=1`);
      router.go(views.href(view, "TCK"));
      expect(views.shared.ready).toBe(true);
      expect(views.count).toBe(1);
    }
    views.clear();
    expect(here()).toBe("/TCK/streams");
  });

  it("the URL you land on wins, defaults included", () => {
    navigate("/TCK/timeline?range=7d&theme=web-ui");
    router.go("/TCK/timeline");
    navigate("/TCK/board");
    expect(views.shared).toEqual(noSharedFilters());
    expect(views.href("timeline", "TCK")).toBe("/TCK/timeline");
  });

  it("Back to another view restores that entry's filters", async () => {
    navigate("/TCK/board?theme=web-ui");
    router.go(views.href("timeline", "TCK"));
    views.setShared("theme", "storage");
    await back("/TCK/board?theme=web-ui");
    expect(views.shared.theme).toBe("web-ui");
  });

  it("a project switch keeps the page and drops the filters", () => {
    navigate("/TCK/timeline?theme=web-ui&range=7d");
    expect(projectPath("ALP")).toBe("/ALP/timeline");
    router.go(projectPath("ALP"));
    expect(views.shared).toEqual(noSharedFilters());
    expect(views.options.range).toBe("90d");
    expect(views.href("board", "TCK")).toBe("/TCK/board");
    navigate("/TCK/q");
    expect(projectPath("ALP")).toBe("/ALP/q");
    navigate("/TCK/themes");
    expect(projectPath("ALP")).toBe("/ALP/themes");
    navigate("/TCK/list");
    router.go("/TCK/t/TCK-0001");
    expect(projectPath("ALP")).toBe("/ALP/list");
  });

  it("the filters survive a visit to the project's other pages", () => {
    navigate("/TCK/board?theme=web-ui");
    router.go("/TCK/themes");
    expect(views.href("list", "TCK")).toBe("/TCK/list?theme=web-ui");
  });

  it("clear: the shared filters, and the timeline's own only while on it", () => {
    navigate("/TCK/timeline?theme=web-ui&range=7d&zoom=hour&mode=closed");
    views.clear();
    expect(here()).toBe("/TCK/timeline?zoom=hour");
    views.setOption("range", "7d");
    router.go("/TCK/board?theme=web-ui&group=theme&peek=TCK-0001");
    views.clear();
    expect(here()).toBe("/TCK/board?group=theme&peek=TCK-0001"); // an open peek stays
    expect(views.options.range).toBe("7d");
  });
});

describe("a ticket page's origin", () => {
  it("is the page it was opened from, without its peek; a ticket passes its own on", () => {
    navigate("/TCK/timeline?theme=web-ui&peek=TCK-0001");
    router.go("/TCK/t/TCK-0001");
    const origin = { section: "timeline", url: "/TCK/timeline?theme=web-ui" };
    expect(originOf("TCK")).toEqual(origin);
    expect(currentSection()).toBe("timeline");
    router.go("/TCK/t/TCK-0002");
    expect(originOf("TCK")).toEqual(origin);
  });

  it("survives the decide column, a canonical-id replace, a reload and Back", async () => {
    navigate("/TCK/list?q=smu");
    router.go("/TCK/t/TCK-1");
    const origin = { section: "list", url: "/TCK/list?q=smu" };
    router.replace("/TCK/t/TCK-0001");
    expect(originOf("TCK")).toEqual(origin);
    const decide = createPeek({ param: "decide", guard: false });
    decide.show("q-1");
    decide.show("q-2");
    expect(history.state).toEqual({ from: origin });
    window.dispatchEvent(new PopStateEvent("popstate")); // a reload re-reads the entry too
    expect(originOf("TCK")).toEqual(origin);
    router.go("/TCK/themes");
    expect(originOf("TCK").section).toBe("list"); // none here: the last view
    await back("/TCK/t/TCK-0001?decide=q-2");
    expect(originOf("TCK")).toEqual(origin);
  });

  it("what goes into history can be cloned, from a ticket with an origin too (TCK-hr1p)", () => {
    // A browser clones the state and throws on a Svelte proxy; jsdom keeps it.
    const states: unknown[] = [];
    for (const how of ["pushState", "replaceState"] as const) {
      const real = history[how].bind(history);
      vi.spyOn(history, how).mockImplementation((state, unused, url) => {
        states.push(structuredClone(state));
        real(state, unused, url);
      });
    }
    navigate("/TCK/list?theme=web-ui");
    const origin = { section: "list", url: "/TCK/list?theme=web-ui" };
    router.go("/TCK/t/TCK-0001");
    router.go("/TCK/t/TCK-0002");
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0002" });
    window.dispatchEvent(new PopStateEvent("popstate")); // a reload re-reads the entry
    router.go("/TCK/t/TCK-0003");
    router.replace("/TCK/t/TCK-0004");
    expect(states.slice(-4)).toEqual([{ from: origin }, { from: origin }, { from: origin }, { from: origin }]);
    expect(originOf("TCK")).toEqual(origin);
    vi.restoreAllMocks();
  });

  it("the inboxes and the question page count as Questions; themes as Themes", () => {
    for (const [path, section] of [
      ["/q", "questions"],
      ["/TCK/q?tab=waiting", "questions"],
      ["/TCK/q/q-1", "questions"],
      ["/TCK/themes", "themes"],
    ] as const) {
      navigate(path);
      router.go("/TCK/t/TCK-0001");
      expect(originOf("TCK")).toEqual({ section, url: path });
      expect(currentSection()).toBe(section);
    }
  });

  it("another project's page is no origin; a fresh tab goes to the last view", () => {
    navigate("/ALP/timeline?theme=x");
    router.go("/TCK/t/TCK-0001");
    expect(router.from).toBeNull();
    expect(originOf("TCK")).toEqual({ section: "board", url: "/TCK/board" });
    navigate("/TCK/streams");
    navigate("/TCK/t/TCK-0001");
    expect(originOf("TCK")).toEqual({ section: "streams", url: "/TCK/streams" });
    expect(currentSection()).toBe("streams");
  });
});

describe("new ticket", () => {
  it("goes to Board or List — whichever was last — and stays put on them", () => {
    navigate("/TCK/list?theme=web-ui");
    newTicketIn("TCK");
    expect(here()).toBe("/TCK/list?theme=web-ui");
    expect(consumeNewTicketRequest()).toEqual({ parent: null, template: null });
    router.go(views.href("streams", "TCK"));
    newTicketIn("TCK", { parent: "TCK-0001" });
    expect(here()).toBe("/TCK/list?theme=web-ui");
    expect(consumeNewTicketRequest()).toEqual({ parent: "TCK-0001", template: null });
  });

  it("with unsaved edits it opens on Leave only", () => {
    navigate("/TCK/t/TCK-0001");
    router.setLeaveGuard(() => "leave?");
    newTicketIn("TCK");
    expect(here()).toBe("/TCK/t/TCK-0001");
    expect(consumeNewTicketRequest()).toBe(false);
    router.answer(false);
    expect(here()).toBe("/TCK/t/TCK-0001");
    expect(consumeNewTicketRequest()).toBe(false);
    newTicketIn("TCK", { parent: "TCK-0001" });
    router.answer(true);
    router.setLeaveGuard(null);
    expect(here()).toMatch(/^\/TCK\/(board|list)/);
    expect(consumeNewTicketRequest()).toEqual({ parent: "TCK-0001", template: null });
  });
});

describe("the filter row (TicketViews)", () => {
  let cleanup: (() => void) | null = null;
  afterEach(() => {
    cleanup?.();
    cleanup = null;
    vi.unstubAllGlobals();
  });

  function mount(view: "board" | "list" | "timeline" | "streams"): HTMLElement {
    resetQueries();
    fakeApi({ tasks: [], themes: [{ slug: "storage", name: "Storage", color: null, description: "", in_use: 1 }] as never });
    const harness = mountInto(TicketViews, { code: "TCK", view, feed: new ProjectFeed() });
    cleanup = harness.destroy;
    flushSync();
    return harness.target;
  }
  const value = (target: HTMLElement, id: string): string =>
    target.querySelector<HTMLSelectElement>(`[data-testid="${id}"]`)!.value;

  it("offers the active theme and release even when nothing on screen has them", () => {
    navigate("/TCK/board?theme=gone&release=9");
    const target = mount("board");
    expect(value(target, "filter-theme")).toBe("gone");
    expect(value(target, "filter-release")).toBe("9");
    expect(target.querySelector('[data-testid="filter-count"]')?.textContent?.trim()).toBe("2 filters");
  });

  it("the timeline has the same row with its own options; mode marks Display", () => {
    navigate("/TCK/timeline?q=smu&mode=closed");
    const target = mount("timeline");
    expect(value(target, "filter-text")).toBe("smu");
    expect(target.querySelector('[data-testid="group-select"]')).toBeNull();
    expect(target.querySelector('[data-testid="history-filter-range"]')).not.toBeNull();
    const display = target.querySelector('[data-testid="history-display"]')!;
    expect(display.classList.contains("active")).toBe(true);
    expect(target.querySelector('[data-testid="filter-count"]')?.textContent?.trim()).toBe("2 filters");
    views.clear();
    flushSync();
    expect(display.classList.contains("active")).toBe(false);
  });

  it("/ focuses find on the timeline; Streams has the row, without options", () => {
    navigate("/TCK/timeline");
    const target = mount("timeline");
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true }));
    expect(document.activeElement).toBe(target.querySelector('[data-testid="filter-text"]'));
    cleanup?.();
    navigate("/TCK/streams");
    const streams = mount("streams");
    expect(streams.querySelector('[data-testid="view-filters"]')).not.toBeNull();
    expect(streams.querySelector('[data-testid="view-options"]')).toBeNull();
  });
});
