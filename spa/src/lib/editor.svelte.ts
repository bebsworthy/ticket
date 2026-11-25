// The editor's state core (TCK-0025): the per-tab draft/dirty/stale
// machine, the localStorage crash guard, the mutation-summary formatter,
// and the sidebar PATCH currency guard. Pure functions + one runes class
// (the QueryEntry pattern: $state fields on a class in a .svelte.ts
// module); Detail.svelte only wires them to queries and DOM.
//
// Canonicalization REUSES the ADR port's twin (lib/markdown/anchor.ts
// canonicalizeDocument — byte-parity with hashes::canonicalize_document,
// spot-tested in TCK-0023): the preview renders the canonical draft and
// dirty is a CANONICAL comparison, so what the user sees in the preview
// is exactly what a save lands. There is no second canonicalizer.
//
// Concurrency etiquette (SPEC §10; TCK-0137 adds the stale-write check):
// every save sends the revision the pane loaded (`loadedRevision`), and a
// ticket changed elsewhere refuses it — the draft is kept, the pane goes
// `stale`, and a save made while stale is the explicit overwrite (it sends
// the latest known server revision). A stored draft keeps the text it was
// made from, so one that outlived a change of that text is stale when it is
// restored (TCK-cjwn). SSE events for the
// open ticket while a pane is CLEAN silently refetch (the pane adopts the
// fresh bytes); while DIRTY the draft is NEVER auto-merged — the pane
// flags `stale` and the route offers "reload sources". The metadata
// sidebar is always live (PATCH immediate, optimistic + rollback, guarded
// against out-of-order responses exactly like the board's moves).

import { canonicalizeDocument } from "./markdown/anchor.ts";
import type { ContentSetData, ContentTarget, Ticket } from "../api/types.ts";

// --- the draft crash guard -----------------------------------------------------------

/** localStorage key per ticket+tab (crash guard; cleared on save/revert). */
export function draftKey(id: string, tab: string): string {
  return `ticket.spa.draft.${id}.${tab}`;
}

/** Where the text a draft was made from is (TCK-cjwn). */
const draftBaseKey = (id: string, tab: string): string => `${draftKey(id, tab)}#base`;

function stored(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null; // storage unavailable (private mode) — the editor still works
  }
}

export function loadDraft(id: string, tab: string): string | null {
  return stored(draftKey(id, tab));
}

/** `base`: the text the draft was made from, null when it is not known. */
export function persistDraft(id: string, tab: string, text: string, base: string | null = null): void {
  const baseKey = draftBaseKey(id, tab);
  try {
    // Never a draft beside the base of another: if the storage is full, it has none.
    const moved = stored(baseKey) !== base;
    if (moved) localStorage.removeItem(baseKey);
    localStorage.setItem(draftKey(id, tab), text);
    if (moved && base !== null) localStorage.setItem(baseKey, base);
  } catch {
    // never lose keystrokes over storage
  }
}

export function clearDraft(id: string, tab: string): void {
  try {
    localStorage.removeItem(draftKey(id, tab));
    localStorage.removeItem(draftBaseKey(id, tab));
  } catch {
    // ignore
  }
}

// --- the mutation summary (byte-matches render::content_summary) ----------------------

/** The PUT data's wire type lives with the other api/types; re-exported
 * here so editor callers need only this module. */
export type { ContentSetData } from "../api/types.ts";

/**
 * The post-save toast line — the same bytes the CLI prints
 * (`render::content_summary`), rebuilt from the PUT's JSON data so the
 * toast is uniform across channels:
 * `spec: 12 → 14 lines · hash a1b2→c3d4 · rev 77bd0231→e0f5aa42`
 * plus ` · comments: N re-anchored (M fuzzy), K drifted` when the write
 * examined comments (the TCK-0014 report).
 */
export function formatContentSummary(data: ContentSetData): string {
  let line =
    `${data.target}: ${data.old_lines} → ${data.new_lines} lines` +
    ` · hash ${data.old_hash.slice(0, 4)}→${data.new_hash.slice(0, 4)}` +
    ` · rev ${data.old_revision.slice(0, 8)}→${data.new_revision.slice(0, 8)}`;
  const reanchor = data.reanchor;
  if (reanchor && reanchor.considered > 0) {
    line += ` · comments: ${reanchor.reanchored} re-anchored (${reanchor.fuzzy} fuzzy), ${reanchor.drifted} drifted`;
  }
  return line;
}

/** `render::canonical_line_count` twin: `\n` count of a canonical doc. */
export function canonicalLineCount(doc: string): number {
  let lines = 0;
  for (let i = 0; i < doc.length; i++) {
    if (doc.charCodeAt(i) === 10) lines += 1;
  }
  return lines;
}

// --- the per-tab pane ----------------------------------------------------------------

/**
 * One editor pane's state. `draft` is the textarea's bytes (may be
 * non-canonical — CRLF, BOM, missing trailing LF); `base` is the last
 * known SERVER canonical content; `stale` is the external-change banner.
 */
export class EditorPane<Tab extends string = ContentTarget> {
  draft = $state("");
  base = $state("");
  stale = $state(false);
  /** TCK-0137: the ticket revision the draft is based on — what a save
   * sends as `expect_revision`. Moves only when the pane ADOPTS server
   * content (load, clean refetch, save, revert); a dirty pane keeps it
   * while `base` moves. */
  loadedRevision = $state<string | null>(null);
  /** The newest ticket revision seen from the server (refetch, or a
   * stale-write refusal's `current_revision`) — the overwrite target. */
  serverRevision = $state<string | null>(null);

  /** The server's content has landed once. */
  loaded = $state(false);
  /** The revision `base` is of. */
  private baseRevision: string | null = null;
  /** The text the draft was made from; null: not known. Not its revision,
   * which also moves with what is not this text (a ticket's status, its
   * other documents). */
  private madeFrom: string | null = null;

  constructor(
    readonly id: string,
    readonly tab: Tab,
  ) {
    // Crash guard first: a stored draft survives into the session (the
    // server content becomes its baseline when it lands).
    const draft = loadDraft(id, tab);
    if (!draft) return;
    this.draft = draft;
    this.madeFrom = stored(draftBaseKey(id, tab));
  }

  /** The canonical form of the draft — what the preview renders. */
  get canonical(): string {
    return canonicalizeDocument(this.draft);
  }

  /** Dirty is a CANONICAL comparison (the twin): CRLF-only edits are not
   * changes — a save of them would land identical bytes. */
  get dirty(): boolean {
    return this.canonical !== this.base;
  }

  get lines(): number {
    return canonicalLineCount(this.canonical);
  }

  /** Keystrokes: update the draft + the crash guard. */
  setDraft(text: string): void {
    this.draft = text;
    this.guard();
  }

  private guard(): void {
    if (this.dirty) persistDraft(this.id, this.tab, this.draft, this.madeFrom);
    else clearDraft(this.id, this.tab);
  }

  /**
   * Server content landed (query fetch/refetch). Clean pane → adopt
   * (silent refetch). Dirty pane → NEVER merge: the baseline moves (dirty
   * is now "differs from the latest server bytes") and the stale banner
   * is sticky until the user saves, reverts, or reloads sources. A draft
   * that was there first is stale unless it was made from this content.
   */
  onServerContent(content: string, revision: string | null = null): void {
    if (revision !== null) this.serverRevision = revision;
    if (!this.loaded) {
      this.base = content;
      this.baseRevision = revision;
      if (this.draft === "") this.draft = content;
      this.loadedRevision = revision;
      this.loaded = true;
      if (this.dirty) this.stale = this.madeFrom !== content;
      else this.madeFrom = content;
      return;
    }
    const wasDirty = this.dirty;
    this.base = content;
    this.baseRevision = revision ?? this.baseRevision;
    if (wasDirty && this.dirty) return; // the draft is untouched; the banner stays
    if (wasDirty) clearDraft(this.id, this.tab); // the server came to hold it
    else this.draft = content; // clean: silent refetch adopt
    this.madeFrom = content;
    this.loadedRevision = revision ?? this.loadedRevision;
    this.stale = false; // converged with the server — nothing to warn about
  }

  /** The `expect_revision` a save sends: the loaded revision — or, while
   * stale (the user saw the warning and saves anyway), the newest server
   * revision: the explicit overwrite. */
  get saveRevision(): string | null {
    return this.stale ? (this.serverRevision ?? this.loadedRevision) : this.loadedRevision;
  }

  /** A save was refused as stale (TCK-0137): keep the draft, flag it,
   * remember the server's current revision for the overwrite. */
  onStaleSave(currentRevision: string | null): void {
    if (currentRevision !== null) this.serverRevision = currentRevision;
    this.stale = true;
  }

  /** This view's OWN write moved the ticket from `from` to `to` (a title
   * rename, a sidebar PATCH, the other pane's save): a draft based on
   * `from` is still current — follow it, so the next save is not refused
   * by our own write. */
  rebase(from: string | null | undefined, to: string): void {
    if (from && this.loadedRevision === from) this.loadedRevision = to;
    if (from && this.serverRevision === from) this.serverRevision = to;
    if (from && this.baseRevision === from) this.baseRevision = to;
  }

  /** SSE task/comment/question for the open ticket: banner only while dirty. */
  onExternalEvent(): void {
    if (this.dirty) this.stale = true;
  }

  /** A successful PUT: the server now holds `content`, by default the
   * draft's canonical bytes. What was typed since it was sent stays unsaved. */
  markSaved(revision: string | null = null, content: string = this.canonical): void {
    this.base = content;
    this.madeFrom = content;
    this.stale = false;
    if (revision !== null) {
      this.loadedRevision = revision;
      this.serverRevision = revision;
      this.baseRevision = revision;
    }
    this.guard();
  }

  /** Revert / reload sources: discard the draft onto the last server bytes. */
  revert(): void {
    this.draft = this.base;
    this.madeFrom = this.base;
    this.stale = false;
    // Not a newer revision whose content is still on its way.
    this.loadedRevision = this.baseRevision ?? this.serverRevision ?? this.loadedRevision;
    clearDraft(this.id, this.tab);
  }
}

// --- the sidebar's currency-guarded PATCHes -------------------------------------------

export type MetaField = "status" | "theme" | "release";
export type MetaValue = string | number | null;
export type MetaOverrides = Partial<Record<MetaField, MetaValue>>;

/** Per-field dispatched-PATCH sequences (boardModel's moveSeqs, per field). */
export type MetaSeqs = Record<string, number>;

/** Dispatch side: claim the next sequence for a PATCH on `field`. */
export function claimMetaPatch(seqs: MetaSeqs, field: MetaField): number {
  const next = (seqs[field] ?? 0) + 1;
  seqs[field] = next;
  return next;
}

/** Is `seq` still the newest dispatched PATCH for `field`? */
export function isCurrentMetaPatch(seqs: MetaSeqs, field: MetaField, seq: number): boolean {
  return seqs[field] === seq;
}

/** The displayed ticket: the fetched row with pending optimistic edits layered. */
export function layerMeta(ticket: Ticket, overrides: MetaOverrides): Ticket {
  const next = { ...ticket };
  // Per-field assignment keeps the Ticket field types (a spread would
  // widen them to MetaValue); callers only store field-valid values.
  if (overrides.status !== undefined) next.status = overrides.status as string;
  if (overrides.theme !== undefined) next.theme = overrides.theme as string | null;
  if (overrides.release !== undefined) next.release = overrides.release as number | null;
  return next;
}

/**
 * Success side, under arrival reordering (the board's reordering guard
 * for fields): merge the PATCH's authoritative row, release this field's
 * override, and RE-LAYER any other field's still-pending override (its
 * response owns that field) — a superseded response is dropped (null).
 */
export function applyMetaResponse(
  overrides: MetaOverrides,
  seqs: MetaSeqs,
  field: MetaField,
  seq: number,
  server: Ticket,
): { ticket: Ticket; overrides: MetaOverrides } | null {
  if (!isCurrentMetaPatch(seqs, field, seq)) return null;
  const nextOverrides: MetaOverrides = { ...overrides };
  delete nextOverrides[field];
  return { ticket: layerMeta(server, nextOverrides), overrides: nextOverrides };
}

/** Failure side (still current): release the override — the select snaps back. */
export function rollbackMetaPatch(overrides: MetaOverrides, field: MetaField): MetaOverrides {
  const next: MetaOverrides = { ...overrides };
  delete next[field];
  return next;
}
