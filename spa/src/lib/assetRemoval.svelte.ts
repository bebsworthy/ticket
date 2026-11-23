// Asset removal with undo (TCK-sf0w): nothing is sent for `UNDO_MS`; the
// row reads as removed meanwhile, then one DELETE goes out. Module level,
// keyed per project + ticket, so every panel of a ticket (the page, a peek
// drawer) hides the row, whatever a live refetch brings in the window.
//
// One removal stands at a time: the next one sends it, and so do leaving
// the page (`pagehide`) and the panel that started it going away. An undo
// never reaches the server.

import { assetDelete } from "../api/assets.ts";
import { ApiError } from "../api/envelope.ts";
import type { AssetRow } from "../api/types.ts";
import { invalidate, projectKey } from "../state/queries.svelte.ts";
import { UNDO_MS } from "./undo.svelte.ts";

export interface Removal {
  code: string | null;
  ticket: string;
  asset: AssetRow;
  /** The panel that started it. */
  owner: object;
  /** The undo offer is over (undone, or the DELETE is on its way). */
  onSettled: () => void;
  onError: (message: string) => void;
}

class RemovalStore {
  /** `<project key>|<aid>` of every asset that reads as removed. */
  #hidden = $state.raw<ReadonlySet<string>>(new Set());
  #standing: Removal | null = null;
  #timer: ReturnType<typeof setTimeout> | undefined;

  /** Does `aid` read as removed? */
  has(code: string | null, ticket: string, aid: string): boolean {
    return this.#hidden.has(keyOf(code, ticket, aid));
  }

  start(removal: Removal): void {
    this.flush();
    this.#mark(removal, true);
    this.#standing = removal;
    this.#timer = setTimeout(() => this.flush(), UNDO_MS);
  }

  /** Take the standing removal back, when it is `asset`'s. */
  undo(asset: AssetRow): void {
    const standing = this.#standing;
    if (standing === null || standing.asset.id !== asset.id) return;
    this.#clear();
    this.#mark(standing, false);
    standing.onSettled();
  }

  /** Send the standing removal now (`owner`: only if it is that panel's). */
  flush(owner?: object): void {
    const standing = this.#standing;
    if (standing === null || (owner !== undefined && standing.owner !== owner)) return;
    this.#clear();
    standing.onSettled();
    void this.#send(standing);
  }

  async #send(removal: Removal): Promise<void> {
    const { code, ticket, asset, onError } = removal;
    try {
      await assetDelete(ticket, asset.id, code);
    } catch (cause) {
      // 404: removed elsewhere meanwhile.
      if (!(cause instanceof ApiError && cause.status === 404)) {
        this.#mark(removal, false);
        onError(`could not remove ${asset.filename}: ${cause instanceof ApiError ? cause.message : String(cause)}`);
      }
    }
    // The row stays hidden until the refetch has dropped it.
    await invalidate(`/api/tasks/${ticket}`);
    this.#mark(removal, false);
  }

  #clear(): void {
    clearTimeout(this.#timer);
    this.#standing = null;
  }

  #mark({ code, ticket, asset }: Removal, on: boolean): void {
    const next = new Set(this.#hidden);
    if (on) next.add(keyOf(code, ticket, asset.id));
    else next.delete(keyOf(code, ticket, asset.id));
    this.#hidden = next;
  }
}

const keyOf = (code: string | null, ticket: string, aid: string): string => `${projectKey(code, ticket)}|${aid}`;

export const removals = new RemovalStore();

if (typeof window !== "undefined") window.addEventListener("pagehide", () => removals.flush());
