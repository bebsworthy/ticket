// What the find field filters the ticket views by (TCK-yj16). Plain words
// filter at once, in the page (lib/boardFilters.ts). A text with a known
// `key:` (lib/query.ts) is a query, which the server evaluates once the
// typing pauses; until it answers, and when it refuses, the last text that
// held still filters.
//
// The answer is a cache entry, so the events that refresh the lists refresh
// it (events/feed.svelte.ts). The views' host drives it (`watch`).

import { untrack } from "svelte";
import { ApiError } from "../api/envelope.ts";
import { queryIds, queryIdsPath, type QueryIds } from "../api/query.ts";
import { projectKey, useQuery, type QueryEntry } from "../state/queries.svelte.ts";
import { queryIn } from "./query.ts";
import type { QueryMatch } from "./sharedFilters.ts";

/** A pause in the typing: the query is asked. */
export const ASK_MS = 300;
/** A longer one: what is wrong with it shows. */
export const PROBLEM_MS = 500;

interface Asked {
  text: string;
  entry: QueryEntry<QueryIds>;
}

/** Why the server refused, with what it expects, in one line. */
function reasonOf(error: unknown): string {
  if (error instanceof ApiError) {
    const reason = (error.details as { reason?: unknown } | null)?.reason;
    if (typeof reason === "string") return reason;
  }
  return error instanceof Error ? error.message : String(error);
}

export class FindText {
  /** The plain words that filter ("" with a query). */
  plain = $state("");
  /** The first answer to the text a page opened with is still out. */
  waiting = $state(false);
  /** The query that filters. */
  private good = $state.raw<Asked | null>(null);
  /** The one whose answer is out. */
  private asked = $state.raw<Asked | null>(null);
  private refused = $state<string | null>(null);

  private code: string | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;

  readonly match: QueryMatch | null = $derived.by(() => {
    const data = this.good?.entry.data;
    return this.good && data ? { text: this.good.text, ids: new Set(data.ids) } : null;
  });

  /** What is wrong with the query, or null. */
  readonly problem: string | null = $derived.by(() => {
    if (this.refused !== null) return this.refused;
    const error = this.good?.entry.error;
    return error === undefined ? null : reasonOf(error);
  });

  /** A page of `code` opened with `text`. */
  land(code: string | null, text: string): void {
    this.code = code;
    this.forget();
    const query = queryIn(text);
    this.plain = query === null ? text : "";
    this.waiting = query !== null;
    if (query !== null) this.ask(query);
  }

  /** `text` is in the field now. */
  typed(text: string): void {
    clearTimeout(this.timer);
    this.asked = null;
    const query = queryIn(text);
    if (query === null) {
      this.forget();
      this.plain = text;
    } else if (query === this.good?.text) {
      this.refused = null;
    } else {
      this.timer = setTimeout(() => this.ask(query), ASK_MS);
    }
  }

  /** Follow the entries, from a component's init. */
  watch(): void {
    $effect(() => {
      const entries = [this.good?.entry, this.asked?.entry].filter((entry) => entry !== undefined);
      for (const entry of entries) entry.mounted = true;
      return () => {
        for (const entry of entries) entry.mounted = false;
      };
    });
    $effect(() => {
      const asked = this.asked;
      if (asked === null || asked.entry.loading) return;
      const { data, error } = asked.entry;
      if (error !== undefined) {
        this.waiting = false;
        const timer = setTimeout(() => (this.refused = reasonOf(error)), PROBLEM_MS);
        return () => clearTimeout(timer);
      }
      if (data !== undefined) untrack(() => this.took(asked));
      return undefined;
    });
    $effect(() => () => clearTimeout(this.timer));
  }

  private took(asked: Asked): void {
    this.forget();
    this.plain = "";
    this.good = asked;
  }

  private ask(text: string): void {
    const code = this.code;
    const key = projectKey(code, queryIdsPath(text));
    this.asked = { text, entry: useQuery<QueryIds>(key, () => queryIds(text, code)) };
  }

  private forget(): void {
    clearTimeout(this.timer);
    this.good = null;
    this.asked = null;
    this.refused = null;
    this.waiting = false;
  }
}
