// The ticket views' shared state (TCK-jg75). Board, List, Timeline and
// Streams look at the same tickets, so they share one set of filters; each
// also keeps its own options (the grouping lens; the timeline's range,
// zoom, …). Two rules:
//
//   - The URL you land on wins: entering a view (a link, Back, a reload,
//     a typed URL) reads the shared filters and that view's options from
//     it, defaults included. Changes are written back (replaceState).
//   - Links are built from here (`href`), so a switch carries the filters
//     and brings the other view's options back.
//
// It belongs to one project at a time: another project's themes and
// releases differ, so nothing follows a project switch.

import { boardFiltersSearch, parseGroup, type BoardFilters } from "./boardFilters.ts";
import type { GroupMode } from "./boardModel.ts";
import {
  clearHistoryFilters,
  defaultTimelineOptions,
  historyFilterCount,
  historyFiltersSearch,
  parseTimelineOptions,
  type HistoryFilters,
  type TimelineOptions,
} from "./history.ts";
import { isLaneView, isTicketView, lastLane, lastView, rememberView, type TicketView } from "./lastView.ts";
import { requestNewTicket, type NewTicketPreset } from "./newTicket.svelte.ts";
import { navSection, router, type Origin, type Section } from "./router.svelte.ts";
import {
  noSharedFilters,
  parseSharedFilters,
  sharedFilterCount,
  sharedFiltersParams,
  type SharedFilters,
} from "./sharedFilters.ts";

class TicketViews {
  /** The project this state is about (null: no view entered yet). */
  code = $state<string | null>(null);
  /** The view entered last. */
  view = $state<TicketView>("board");
  shared = $state.raw<SharedFilters>(noSharedFilters());
  group = $state<GroupMode>("none");
  options = $state.raw<TimelineOptions>(defaultTimelineOptions());

  /** What the shown view offers the filter row: the releases its tickets
   * carry, and the parent filter's title when it knows it. */
  releases = $state.raw<number[]>([]);
  parentTitle = $state<string | null>(null);

  readonly board: BoardFilters = $derived({ ...this.shared, group: this.group });
  readonly timeline: HistoryFilters = $derived({ ...this.shared, ...this.options });

  /** How many filters narrow the shown view. */
  readonly count: number = $derived(
    this.view === "timeline" ? historyFilterCount(this.timeline) : sharedFilterCount(this.shared),
  );

  /** Land on `view` of `code`: the URL wins. */
  enter(code: string, view: TicketView): void {
    if (code !== this.code) this.reset(code);
    const search = location.search;
    this.view = view;
    this.shared = parseSharedFilters(search);
    if (isLaneView(view)) this.group = parseGroup(search);
    else if (view === "timeline") this.options = parseTimelineOptions(search);
    rememberView(code, view);
  }

  reset(code: string | null): void {
    this.code = code;
    this.shared = noSharedFilters();
    this.group = "none";
    this.options = defaultTimelineOptions();
    this.releases = [];
    this.parentTitle = null;
  }

  /** The URL of `view` in `code`, filters and that view's options included. */
  href(view: TicketView, code: string): string {
    const path = `/${code}/${view}`;
    if (code !== this.code) return path;
    const search = isLaneView(view)
      ? boardFiltersSearch(this.board)
      : view === "timeline"
        ? historyFiltersSearch(this.timeline)
        : sharedFiltersParams(this.shared).toString();
    return search ? `${path}?${search}` : path;
  }

  /** The shown view's own URL with `peek` open (null = closed). */
  url(peek: string | null): string {
    const href = this.href(this.view, this.code ?? "");
    if (peek === null) return href;
    return `${href}${href.includes("?") ? "&" : "?"}peek=${encodeURIComponent(peek)}`;
  }

  /** The last view used, as a link (where a ticket opened directly, the
   * project's breadcrumb in a drawer, and such go back to). */
  home(code: string): string {
    return this.href(lastView(code), code);
  }

  /** Board or List, whichever was used last: the composer's host. */
  lanes(code: string): string {
    return this.href(lastLane(code), code);
  }

  setShared<K extends keyof SharedFilters>(key: K, value: SharedFilters[K]): void {
    this.shared = { ...this.shared, [key]: value };
    this.sync();
  }

  setGroup(group: GroupMode): void {
    this.group = group;
    this.sync();
  }

  setOption<K extends keyof TimelineOptions>(key: K, value: TimelineOptions[K]): void {
    this.options = { ...this.options, [key]: value };
    this.sync();
  }

  /** Clear what narrows the shown view: the shared filters, and on the
   * timeline its own (view options stay). */
  clear(): void {
    if (this.view === "timeline") {
      const { range, mode, statuses } = clearHistoryFilters(this.timeline);
      this.options = { ...this.options, range, mode, statuses };
    }
    this.shared = noSharedFilters();
    this.sync();
  }

  /** Write the live state over the current entry (an open peek stays). */
  private sync(): void {
    const peek = new URLSearchParams(location.search).get("peek");
    history.replaceState(history.state, "", this.url(peek));
  }
}

export const views = new TicketViews();

// Before anything renders the new route: a mounted view's own popstate
// handler re-asserts the live filters over the entry it lands on, so they
// must already be that entry's when the view changed.
router.onRoute(() => {
  const route = router.route;
  if (isTicketView(route.name) && "code" in route) views.enter(route.code!, route.name);
  else if ("code" in route && route.code !== views.code) views.reset(null);
});

/** Where the ticket page of `code` goes back to. */
export function originOf(code: string): Origin {
  return router.from ?? { section: lastView(code), url: views.home(code) };
}

/** The nav entry the current route belongs to. */
export function currentSection(): Section | null {
  const route = router.route;
  return navSection(route, route.name === "detail" ? originOf(route.code).section : null);
}

/** Switching to project `code` keeps the page and drops the filters. */
export function projectPath(code: string): string {
  const section = currentSection();
  if (section === null) return `/${code}`;
  return `/${code}/${section === "questions" ? "q" : section}`;
}

/** Open the composer: it lives on Board and List, so go there first. */
export function newTicketIn(code: string, preset: Partial<NewTicketPreset> = {}): void {
  if (isLaneView(router.route.name)) requestNewTicket(preset);
  // A refused navigation (unsaved edits) opens nothing.
  else router.go(views.lanes(code), () => requestNewTicket(preset));
}
