// The decision undo store (TCK-paa6). Module level, so a standing offer
// survives the question page's per-qid remount (App's `{#key route}`).
// One offer at a time: `offer` replaces it and restarts the 8 s window;
// `run` writes the inverse plan, `planWrites(after, before)`, through the
// question API (a clarify is undone by withdrawing it). A failure (the
// question was resolved meanwhile, …) shows the server's message verbatim
// in the toast. The host mounts UndoToast once per screen and routes `u`
// to `run` while an offer stands. The offer names its project (TCK-st5d),
// so it writes there whatever project's page is open by then.

import {
  questionAnswer,
  questionApprove,
  questionUnanswer,
  questionUnapprove,
  questionUnclarify,
} from "../api/questions.ts";
import { ConflictError } from "../api/envelope.ts";
import { invalidate } from "../state/queries.svelte.ts";
import { planWrites, runPlan, type DecisionRecord } from "./decisionModel.ts";

export const UNDO_MS = 8000;

export type UndoOffer = Pick<DecisionRecord, "project" | "qid" | "ticket" | "multiple" | "before" | "after" | "label"> & {
  kind?: DecisionRecord["kind"];
};

class UndoStore {
  /** The standing offer, or null. */
  current = $state.raw<UndoOffer | null>(null);
  /** Bumped per offer, so the toast restarts its draining bar. */
  seq = $state(0);
  pending = $state(false);
  error = $state<string | null>(null);
  #timer: ReturnType<typeof setTimeout> | null = null;

  offer(offer: UndoOffer): void {
    this.current = offer;
    this.error = null;
    this.pending = false;
    this.seq++;
    this.#arm();
  }

  dismiss(): void {
    this.#clear();
    this.current = null;
    this.error = null;
    this.pending = false;
  }

  /** Undo the standing offer. Resolves to it once the inverse plan landed,
   * or null (no offer, already running, or it failed). */
  async run(): Promise<UndoOffer | null> {
    const offer = this.current;
    if (offer === null || this.pending) return null;
    this.#clear();
    this.pending = true;
    this.error = null;
    const { project, ticket, qid } = offer;
    let failure: Error | undefined;
    try {
      if (offer.kind === "clarify") {
        await questionUnclarify(project, ticket, qid);
      } else {
        const result = await runPlan(planWrites(offer.after, offer.before, offer.multiple), {
          approve: (n) => questionApprove(project, ticket, qid, n),
          unapprove: (n) => questionUnapprove(project, ticket, qid, n),
          answer: (text) => questionAnswer(project, ticket, qid, text),
          unanswer: () => questionUnanswer(project, ticket, qid),
        });
        failure = result.error;
      }
    } catch (cause) {
      // A ConflictError committed (drift left): the undo landed.
      if (!(cause instanceof ConflictError)) failure = cause instanceof Error ? cause : new Error(String(cause));
    }
    invalidate("/api/questions");
    invalidate(`/api/tasks/${ticket}`);
    if (this.current !== offer) return failure ? null : offer; // replaced meanwhile
    this.pending = false;
    if (failure) {
      this.error = failure.message;
      this.#arm();
      return null;
    }
    this.current = null;
    return offer;
  }

  #arm(): void {
    this.#clear();
    this.#timer = setTimeout(() => {
      this.#timer = null;
      if (this.pending) return;
      this.current = null;
      this.error = null;
    }, UNDO_MS);
  }

  #clear(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
  }
}

export const undo = new UndoStore();
