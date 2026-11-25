// The activity page's rows (TCK-9trw): the server's entries as sentences,
// what one write did as one row, under the reader's own days.

import type { ActivityEntry, ActivityKind } from "../api/types.ts";
import { docHref } from "./docLinks.ts";
import { localDate, questionPageLink } from "./questions.ts";

/** Entries per "Show more". */
export const PAGE = 100;

/** The kinds as the filter names them, in its order. */
export const KINDS: readonly { value: ActivityKind; label: string }[] = [
  { value: "created", label: "New tickets" },
  { value: "moved", label: "Moves" },
  { value: "question", label: "Questions" },
  { value: "answered", label: "Answers" },
  { value: "resolved", label: "Resolved questions" },
  { value: "comment", label: "Comments" },
  { value: "comment-closed", label: "Closed comments" },
  { value: "asset", label: "Assets" },
  { value: "doc-comment", label: "Comments on documents" },
];

/** `actor=` for every agent (SPEC §7). */
export const AGENTS = "agent:";

export interface ActivityFilters {
  /** Null = every kind. */
  kind: ActivityKind | null;
  /** Null = everyone; `AGENTS`, or an actor as recorded. */
  actor: string | null;
}

export function parseActivityFilters(search: string): ActivityFilters {
  const params = new URLSearchParams(search);
  const kind = params.get("kind");
  return {
    kind: KINDS.find((known) => known.value === kind)?.value ?? null,
    actor: params.get("actor") || null,
  };
}

/** The filters as a query: `?…`, or nothing. */
export function activitySearch(filters: ActivityFilters): string {
  const params = new URLSearchParams();
  if (filters.kind !== null) params.set("kind", filters.kind);
  if (filters.actor !== null) params.set("actor", filters.actor);
  const search = params.toString();
  return search === "" ? "" : `?${search}`;
}

export interface ActivityLink {
  text: string;
  /** Null = nothing to open any more. */
  href: string | null;
}

export interface ActivityRow {
  key: string;
  kind: ActivityKind;
  at: string;
  /** Null = not recorded. */
  actor: string | null;
  /** Around the ticket or the document: `moved` … `from todo to doing`. */
  verb: string;
  rest: string;
  ticket: { id: string; title: string; href: string; deleted: boolean } | null;
  /** The document a comment is on. */
  document: ActivityLink | null;
  /** What it is about: a question, a comment, assets. */
  subject: ActivityLink[];
  /** Reasons, answers, closing notes. */
  notes: string[];
}

export interface ActivityDay {
  /** The reader's local `YYYY-MM-DD`. */
  day: string;
  rows: ActivityRow[];
}

/** Whether `next` is of the same write as `entry`: several assets, or what
 * one question was answered with. */
function sameWrite(entry: ActivityEntry, next: ActivityEntry): boolean {
  if (entry.kind !== next.kind || entry.at !== next.at) return false;
  if (entry.ticket !== next.ticket || entry.actor !== next.actor) return false;
  if (entry.kind === "asset") return entry.op === next.op;
  return entry.kind === "answered" && entry.entity === next.entity;
}

function sentence(entry: ActivityEntry, count: number): [string, string] {
  switch (entry.kind) {
    case "created":
      return ["created", ""];
    case "moved":
      return ["moved", `${entry.from === undefined ? "" : `from ${entry.from} `}to ${entry.to ?? "?"}`];
    case "question":
      return ["asked on", ""];
    case "answered":
      return ["answered a question on", ""];
    case "resolved":
      return ["resolved a question on", ""];
    case "comment":
      return ["commented on", ""];
    case "comment-closed":
      return ["closed a comment on", ""];
    case "asset": {
      const what = count === 1 ? "an asset" : `${count} assets`;
      return entry.op === "asset.replace" ? [`replaced ${what} of`, ""] : [`added ${what} to`, ""];
    }
    case "doc-comment":
      return [entry.op === "comment.close" ? "closed a comment on" : "commented on", ""];
  }
}

/** The entries of one write as one row; `entries` are newest first. */
function rowOf(entries: ActivityEntry[], code: string): ActivityRow {
  const entry = entries[0]!;
  const inOrder = [...entries].reverse();
  const page = entry.ticket === undefined ? null : `/${code}/t/${encodeURIComponent(entry.ticket)}`;
  const [verb, rest] = sentence(entry, entries.length);

  const subject = (): ActivityLink[] => {
    const { entity, kind, text } = entry;
    switch (kind) {
      case "question":
      case "answered":
      case "resolved":
        return text === undefined || entity === undefined ? [] : [{ text, href: questionPageLink(code, entity) }];
      case "comment":
      case "comment-closed": {
        if (entry.removed) return [{ text: "(removed)", href: null }];
        if (text === undefined || entity === undefined) return [];
        return [{ text, href: `${page}?tab=comments&focus=${encodeURIComponent(entity)}` }];
      }
      case "asset":
        return inOrder.map((asset) => ({
          text: `${asset.text ?? asset.entity}${asset.removed ? " (removed)" : ""}`,
          href: null,
        }));
      case "doc-comment":
        return [{ text: entry.removed ? "(removed)" : (text ?? ""), href: null }];
      default:
        return [];
    }
  };

  return {
    key: "",
    kind: entry.kind,
    at: entry.at,
    actor: entry.actor ?? null,
    verb,
    rest,
    ticket:
      page === null
        ? null
        : { id: entry.ticket!, title: entry.title ?? "", href: page, deleted: entry.deleted === true },
    document:
      entry.kind === "doc-comment" && entry.entity !== undefined
        ? { text: entry.entity, href: docHref(code, entry.entity) }
        : null,
    subject: subject(),
    notes: inOrder.flatMap((each) => (each.note === undefined ? [] : [each.note])),
  };
}

/** `entries` (newest first) as rows, grouped by the reader's day. */
export function activityDays(entries: readonly ActivityEntry[], code: string): ActivityDay[] {
  const days: ActivityDay[] = [];
  // A row keeps its key while newer ones come in above it.
  const seen = new Map<string, number>();
  for (let start = 0; start < entries.length; ) {
    const first = entries[start]!;
    let end = start + 1;
    while (end < entries.length && sameWrite(first, entries[end]!)) end += 1;
    const row = rowOf(entries.slice(start, end), code);
    start = end;
    const oldest = entries[end - 1]!;
    const facts = [row.at, row.kind, oldest.ticket, oldest.entity, oldest.op, oldest.from, oldest.to];
    row.key = facts.map((fact) => fact ?? "").join("|");
    const twice = seen.get(row.key) ?? 0;
    seen.set(row.key, twice + 1);
    if (twice > 0) row.key += `|${twice}`;
    const day = localDate(row.at);
    const group = days.at(-1);
    if (group?.day === day) group.rows.push(row);
    else days.push({ day, rows: [row] });
  }
  return days;
}

/** What a day is called: Today, Yesterday, else its date. */
export function dayLabel(day: string, now: number): string {
  const today = new Date(now);
  if (day === localDate(today.toISOString())) return "Today";
  const before = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1, 12);
  return day === localDate(before.toISOString()) ? "Yesterday" : day;
}

/** The reader's clock: `09:05`. */
export function localTime(at: string): string {
  const then = new Date(at);
  if (Number.isNaN(then.getTime())) return "";
  const two = (n: number): string => String(n).padStart(2, "0");
  return `${two(then.getHours())}:${two(then.getMinutes())}`;
}
