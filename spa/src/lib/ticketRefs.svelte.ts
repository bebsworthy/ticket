// Ticket references (TCK-ag4w), the live half: which ids the mounted texts
// name, one request per project for all of them, and the tickets behind
// them. `lib/markdown/ticketRefs.ts` makes the chips.
//
// The answer is the query `<code>|/api/refs`, so a task event refetches it
// (events/feed.svelte.ts). Texts that mount together ask together; a text
// with an id nobody asked about yet asks again for the lot.

import { untrack } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { ticketRefs as fetchRefs, type RefRow } from "../api/refs.ts";
import { projectKey, refetch, trackMounted, useQuery, type QueryEntry } from "../state/queries.svelte.ts";
import type { RenderedLeaf } from "./markdown/anchor.ts";
import { candidateIds, paintRef, wrapTicketRefs } from "./markdown/ticketRefs.ts";
import { openRefMenu } from "./refMenu.svelte.ts";
import { router } from "./router.svelte.ts";

/** What a markdown host needs to show ticket references. */
export interface TicketRefs {
  code: string;
  /** The ticket the text is on: never a reference to itself, and what the
   * menu links. Without it the chips have no menu. */
  self?: string;
  /** Show a ticket (default: go to its page). */
  onopen?: (id: string) => void;
  /** No menu (a deleted ticket takes no links). */
  readonly?: boolean;
}

type Answer = { rows: RefRow[] };

/** How many mounted texts name each id, per project. */
const wanted = new Map<string, Map<string, number>>();
/** The ids of the request started last, per project. */
const asked = new Map<string, Set<string>>();
const entries = new SvelteMap<string, QueryEntry<Answer>>();
const pending = new Set<string>();
const indexes = new WeakMap<Answer, Map<string, RefRow>>();

/** Keep `ids` of `code` answered until the returned function runs. */
export function wantRefs(code: string, ids: string[]): () => void {
  const counts = wanted.get(code) ?? new Map<string, number>();
  wanted.set(code, counts);
  for (const id of ids) counts.set(id, (counts.get(id) ?? 0) + 1);
  schedule(code);
  return () => {
    for (const id of ids) {
      const left = (counts.get(id) ?? 1) - 1;
      if (left > 0) counts.set(id, left);
      else counts.delete(id);
    }
    schedule(code);
  };
}

function schedule(code: string): void {
  if (pending.has(code)) return;
  pending.add(code);
  queueMicrotask(() => {
    pending.delete(code);
    flush(code);
  });
}

function flush(code: string): void {
  const ids = [...(wanted.get(code)?.keys() ?? [])];
  const key = projectKey(code, "/api/refs");
  if (ids.length === 0) {
    const entry = entries.get(code);
    if (entry) trackMounted(entry, false);
    entries.delete(code);
    return;
  }
  const entry = useQuery<Answer>(key, () => {
    const now = [...(wanted.get(code)?.keys() ?? [])].sort();
    asked.set(code, new Set(now));
    return fetchRefs(code, now);
  });
  trackMounted(entry, true);
  if (entries.get(code) !== entry) entries.set(code, entry);
  if (ids.some((id) => !asked.get(code)?.has(id))) void refetch(key);
}

/** The ticket behind `id`; undefined while unknown, or when there is none. */
export function refRow(code: string, id: string): RefRow | undefined {
  const answer = entries.get(code)?.data;
  if (!answer) return undefined;
  let index = indexes.get(answer);
  if (!index) indexes.set(answer, (index = new Map(answer.rows.map((row) => [row.ref, row]))));
  return index.get(id);
}

export interface RefsHandle {
  /** Changes when a chip must appear, go or lead elsewhere: the render
   * effect reads it. */
  readonly key: string;
  /** Make the chips in a fresh render; returns the leaves to anchor against. */
  wrap(leaves: RenderedLeaf[], host: HTMLElement): RenderedLeaf[];
  /** Bring the chips' titles and statuses up to date. */
  paint(host: HTMLElement): void;
}

/** A markdown host's references (call while the component initialises).
 * `delayMs`: how long a text must rest before its ids are asked for. */
export function useTicketRefs(
  refs: () => TicketRefs | undefined,
  source: () => string,
  delayMs: () => number = () => 0,
): RefsHandle {
  const code = $derived(refs()?.code ?? null);
  const self = $derived(refs()?.self);
  const menu = $derived(self !== undefined && !refs()?.readonly);
  // Strings, so an equal list is no change.
  const ids = $derived(code === null ? "" : candidateIds(source(), code).join(" "));

  function linked(id: string): RefRow | undefined {
    const row = code === null ? undefined : refRow(code, id);
    return row && row.id !== self ? row : undefined;
  }

  const key = $derived.by(() => {
    if (ids === "") return "";
    const found = ids.split(" ").flatMap((id) => {
      const row = linked(id);
      return row ? [`${id}=${row.id}${row.deleted ? "!" : ""}`] : [];
    });
    return found.length === 0 ? "" : `${code} ${menu} ${found.join(" ")}`;
  });

  // The ids before stay wanted until the new ones are: chips do not blink.
  let release: (() => void) | null = null;
  function want(project: string | null, list: string[]): void {
    const before = release;
    release = project === null || list.length === 0 ? null : wantRefs(project, list);
    before?.();
  }
  $effect(() => {
    const project = code;
    const list = ids === "" ? [] : ids.split(" ");
    const wait = untrack(delayMs);
    if (wait === 0) {
      untrack(() => want(project, list));
      return;
    }
    const timer = setTimeout(() => want(project, list), wait);
    return () => clearTimeout(timer);
  });
  $effect(() => () => want(null, []));

  return {
    get key() {
      return key;
    },
    wrap: (leaves, host) =>
      untrack(() => {
        const project = code;
        if (project === null || key === "") return leaves;
        return wrapTicketRefs(leaves, {
          code: project,
          row: linked,
          menu,
          onopen: (id) => {
            const open = refs()?.onopen;
            if (open) open(id);
            else router.go(`/${project}/t/${encodeURIComponent(id)}`);
          },
          onmenu: (row, chip) => {
            if (self !== undefined) openRefMenu({ code: project, self, target: row, chip, host });
          },
        });
      }),
    paint: (host) => {
      if (key === "") return; // also: again when a render made new chips
      for (const chip of host.querySelectorAll<HTMLElement>(".tref")) {
        const row = linked(chip.dataset.ref ?? "");
        if (row) paintRef(chip, row);
      }
    },
  };
}
