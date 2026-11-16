// Pure helpers for the Q&A surfaces (TCK-0027): status grouping + ordering
// for the ticket tab, the inbox row math (badge count, excerpt, age), the
// answer-overwrite confirm decision, and the deep-link param handling
// (`?tab=questions&focus=q-000045`). No fetches, no state — unit-tested
// directly; Detail/Questions/App consume these.

import type { QuestionInboxRow, QuestionView } from "../api/types.ts";

/** The tab's three groups; each list oldest-first (id-ascending — the
 * API's order, preserved as the stable sort key). */
export interface QuestionGroups {
  open: QuestionView[];
  answered: QuestionView[];
  resolved: QuestionView[];
}

/** Status-transition order (open → answered → resolved) — the freshness
 * rank for cross-group dedupe between two rows of the same revision. */
const TRANSITION: Record<QuestionView["status"], number> = {
  open: 0,
  answered: 1,
  resolved: 2,
};

/** Whether `row` is a fresher copy of a question than `seen`: a later
 * reopen stamp wins first (TCK-0106 — reopen is the one move backwards,
 * and it always stamps a strictly later `revised`), then the later status
 * transition (within one revision questions only move forwards). */
function isFresher(row: QuestionView, seen: QuestionView): boolean {
  const rowRevised = row.revised ?? "";
  const seenRevised = seen.revised ?? "";
  if (rowRevised !== seenRevised) return rowRevised > seenRevised;
  return TRANSITION[row.status] > TRANSITION[seen.status];
}

/** Split (and order oldest-first within each status), DEDUPING qids
 * ACROSS groups first: the tab merges three status-scoped queries that
 * refetch independently on SSE invalidation, so one frame can hold a
 * stale row (still OPEN in the not-yet-refetched group's payload)
 * beside its fresh self (ANSWERED in the refetched one) — the same qid
 * rendered twice. The fresher row ({@link isFresher}) wins. Input order
 * is otherwise preserved, so any caller-supplied id-ascending list
 * round-trips unchanged per group. */
export function groupQuestions(rows: QuestionView[]): QuestionGroups {
  const freshest = new Map<string, QuestionView>();
  for (const row of rows) {
    const seen = freshest.get(row.id);
    if (seen === undefined || isFresher(row, seen)) {
      freshest.set(row.id, row);
    }
  }
  const groups: QuestionGroups = { open: [], answered: [], resolved: [] };
  for (const row of freshest.values()) {
    if (row.status === "open") groups.open.push(row);
    else if (row.status === "answered") groups.answered.push(row);
    else groups.resolved.push(row);
  }
  const oldestFirst = (a: QuestionView, b: QuestionView) =>
    a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  groups.open.sort(oldestFirst);
  groups.answered.sort(oldestFirst);
  groups.resolved.sort(oldestFirst);
  return groups;
}

/** Whether suggestion `index` (0-based) shows an [Approve] action: never on
 * a resolved question (reopen it first — TCK-0106), never on an
 * already-approved row (it offers Undo instead — re-approving is the
 * Invalid guard), never for an out-of-range index. TCK-6cbv: on a
 * single-choice question approving another option SWITCHES the approval;
 * on a `multiple` one it adds. */
export function isApprovable(view: QuestionView, index: number): boolean {
  const suggestion = view.suggestions[index];
  return view.status !== "resolved" && suggestion !== undefined && !suggestion.approved;
}

/** TCK-6cbv: whether approved suggestion `index` offers Undo (withdraw
 * that approval) — any approved row of an unresolved question. */
export function isUndoable(view: QuestionView, index: number): boolean {
  const suggestion = view.suggestions[index];
  return view.status !== "resolved" && suggestion !== undefined && suggestion.approved;
}

/** TCK-y72z: when the question's standing decision was made — the
 * server's derived `decided`, falling back to the free answer's date for
 * an older server that does not send it; null while undecided. */
export function decisionDate(view: QuestionView): string | null {
  return view.decided ?? view.answer?.date ?? null;
}

/** TCK-y72z: what was decided — the approved options (1-based, in option
 * order) and the free answer text. `both` reads the answer as a note on
 * the choice; `none` (answered with neither, which should not happen)
 * renders nothing. */
export interface QuestionOutcomeData {
  approved: Array<{ n: number; text: string }>;
  answer: string | null;
  kind: "options" | "free" | "both" | "none";
}

export function outcomeOf(view: QuestionView): QuestionOutcomeData {
  const approved = view.suggestions
    .map((suggestion, index) => ({ n: index + 1, text: suggestion.text, approved: suggestion.approved }))
    .filter((option) => option.approved)
    .map(({ n, text }) => ({ n, text }));
  const answer = view.answer?.text ?? null;
  const kind = approved.length > 0 ? (answer !== null ? "both" : "options") : answer !== null ? "free" : "none";
  return { approved, answer, kind };
}

/** The nav badge's open count ("Q N") from the inbox's open-status rows. */
export function openQuestionCount(rows: QuestionInboxRow[]): number {
  return rows.filter((row) => row.status === "open").length;
}

/** The inbox row's question excerpt: first line, whitespace-flattened,
 * cut at `width` chars with an ellipsis (the render module's rule). */
export function inboxExcerpt(text: string, width = 96): string {
  const flat = text.split("\n")[0]!.replace(/\s+/g, " ").trim();
  return flat.length <= width ? flat : `${flat.slice(0, width)}…`;
}

/** TCK-7v8m: the inbox card's context excerpt — the first paragraph of
 * the question's context that is not a heading, fence, table, image or
 * HTML (the server's `ticket_excerpt` rule): list markers stripped and
 * items joined with ` · `, whitespace flattened. The card clamps it to
 * three lines (CSS). Null when nothing qualifies. */
export function contextExcerpt(context: string | null | undefined): string | null {
  if (!context) return null;
  let fence: string | null = null;
  let items: string[] = [];
  let skip = false;
  const flush = (): string | null => {
    const text = skip
      ? ""
      : items
          .map((item) => item.replace(/\s+/g, " ").trim())
          .filter((item) => item.length > 0)
          .join(" · ");
    items = [];
    skip = false;
    return text.length > 0 ? text : null;
  };
  for (const raw of context.split("\n")) {
    const line = raw.trim();
    if (fence !== null) {
      if (line.startsWith(fence)) fence = null;
      continue;
    }
    const opens = /^(```|~~~)/.exec(line);
    if (line === "" || opens || /^#{1,6}(\s|$)/.test(line)) {
      const text = flush();
      if (text !== null) return text;
      if (opens) fence = opens[1]!;
      continue;
    }
    if (items.length === 0 && /^(\||!\[|<)/.test(line)) skip = true;
    const unquoted = line.replace(/^>\s?/, "");
    const item = /^(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?(.*)$/.exec(unquoted);
    if (item) items.push(item[1]!);
    else if (items.length > 0) items[items.length - 1] += ` ${unquoted}`;
    else items.push(unquoted);
  }
  return flush();
}

/** An age and its form: `relative` for the m/h/d spans (the ones an
 * " ago" suffix reads right on), false for "just now", the date
 * fallback, and unparseable input. */
function age(dateIso: string, now: number): { text: string; relative: boolean } {
  const then = Date.parse(dateIso);
  if (Number.isNaN(then)) return { text: dateIso, relative: false };
  const minutes = Math.max(0, Math.floor((now - then) / 60_000));
  if (minutes < 1) return { text: "just now", relative: false };
  if (minutes < 60) return { text: `${minutes}m`, relative: true };
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return { text: `${hours}h`, relative: true };
  const days = Math.floor(hours / 24);
  if (days <= 7) return { text: `${days}d`, relative: true };
  return { text: localDay(new Date(then)), relative: false };
}

/** The inbox row's age: "just now" under a minute, then m/h/d, falling
 * back to the date once a question is older than a week. Bare form —
 * never append " ago" to it (the date form would read "2026-08-27 ago");
 * prose call sites use {@link ageAgo}. */
export function ageOf(dateIso: string, now = Date.now()): string {
  return age(dateIso, now).text;
}

/** TCK-0096: the prose form of {@link ageOf} — "3d ago" for the relative
 * spans, while "just now" and the past-a-week date stay unsuffixed. */
export function ageAgo(dateIso: string, now = Date.now()): string {
  const { text, relative } = age(dateIso, now);
  return relative ? `${text} ago` : text;
}

/** TCK-0098: the board card's age — never a bare date. The inbox rule
 * (m/h/d up to a week) continues into weeks, months, and years ("3w",
 * "5mo", "2y"), so a card always reads as an AGE; the absolute stamp
 * rides the tooltip ({@link absoluteStamp}). Under a minute: "now". */
export function compactAge(dateIso: string, now = Date.now()): string {
  const then = Date.parse(dateIso);
  if (Number.isNaN(then)) return dateIso;
  const { text, relative } = age(dateIso, now);
  if (relative) return text;
  const days = Math.floor(Math.max(0, now - then) / 86_400_000);
  if (days < 1) return "now";
  if (days < 30) return `${Math.max(1, Math.floor(days / 7))}w`;
  if (days < 365) return `${Math.floor(days / 30)}mo`;
  return `${Math.floor(days / 365)}y`;
}

const pad2 = (n: number): string => String(n).padStart(2, "0");

/** TCK-0107: the viewer's LOCAL calendar day as `YYYY-MM-DD` — never the
 * UTC day sliced off the wire string (which is the wrong date for half
 * the evening/morning in any non-UTC zone). */
function localDay(date: Date): string {
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
}

// The zone label only (`EDT`, `GMT+2`): en-US keeps the label short and
// stable across browser locales; the zone itself is the viewer's.
const ZONE_LABEL = new Intl.DateTimeFormat("en-US", { timeZoneName: "short" });

/** TCK-0098 / TCK-0107: an ISO-8601 UTC wire stamp as a tooltip-readable
 * absolute in the viewer's LOCAL zone — `2026-08-24 14:00 EDT`. Display
 * only: the wire and storage stay UTC. Unparseable input passes through. */
export function absoluteStamp(dateIso: string): string {
  const then = Date.parse(dateIso);
  if (Number.isNaN(then)) return dateIso;
  const date = new Date(then);
  const zone = ZONE_LABEL.formatToParts(date).find((part) => part.type === "timeZoneName")?.value;
  const stamp = `${localDay(date)} ${pad2(date.getHours())}:${pad2(date.getMinutes())}`;
  return zone ? `${stamp} ${zone}` : stamp;
}

/** The confirm-on-overwrite decision (v1 keeps ONE answer slot): confirm
 * only when an answer EXISTS and the draft actually changes it — a
 * byte-identical re-answer is a no-op, not an overwrite. */
export function shouldConfirmAnswerOverwrite(
  existingAnswer: string | null,
  draft: string,
): boolean {
  return existingAnswer !== null && draft !== existingAnswer;
}

/** The deep-link shape the inbox hands the detail route. */
export interface QuestionsDeepLink {
  tab: "questions" | "comments" | null;
  focus: string | null;
}

/** `?tab=questions&focus=q-000045` — unknown tabs are ignored (the editor
 * stays the landing tab). */
export function parseQuestionsParams(search: string): QuestionsDeepLink {
  const params = new URLSearchParams(search);
  const tab = params.get("tab");
  return {
    // TCK-0099: the Comments tab deep-links the same way.
    tab: tab === "questions" || tab === "comments" ? tab : null,
    focus: params.get("focus"),
  };
}

/** TCK-0131: question ids are random now; a `focus=` link written before
 * the migration names the legacy id (`q-000045`), which the question
 * payload carries as `was`. Resolve it to the live id (an unknown id — or
 * a current one — comes back unchanged). */
export function resolveFocusQid(
  focus: string | null,
  questions: ReadonlyArray<{ id: string; was?: string }>,
): string | null {
  if (focus === null) return null;
  if (questions.some((q) => q.id === focus)) return focus;
  return questions.find((q) => q.was === focus)?.id ?? focus;
}

/** The inbox row's deep link into the ticket's Questions tab with the
 * focus pulse anchor. */
export function detailFocusLink(code: string, ticket: string, qid: string): string {
  return `/${code}/t/${encodeURIComponent(ticket)}?tab=questions&focus=${encodeURIComponent(qid)}`;
}

/** TCK-7v8m: the full-page question view (`/:code/q/:qid`) — qids are
 * project-unique, so the URL names no ticket. */
export function questionPageLink(code: string, qid: string): string {
  return `/${code}/q/${encodeURIComponent(qid)}`;
}

/** TCK-7v8m: the writes a QuestionDecision surface can make. Each
 * resolves when the write landed (a ConflictError — committed, drift
 * left — is the caller's to swallow) and rejects with the house envelope
 * error, which the component shows under the section that sent it.
 * Absent `unapprove` hides Undo/Remove; absent `clarify` hides "Need more
 * context"; `done` (the page only) is the multiple-choice "Done → next". */
export interface QuestionActions {
  approve(n: number): Promise<unknown>;
  unapprove?(n: number): Promise<unknown>;
  answer(text: string): Promise<unknown>;
  clarify?(note: string): Promise<unknown>;
  unclarify?(): Promise<unknown>;
  done?(): void;
}
