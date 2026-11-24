// The "Since your last visit" panel's content (TCK-sscm): the server's groups
// as lines, without what the reader did.

import type { ChangedQuestion, ChangedStatus, ChangesData } from "../api/types.ts";

/** Lines of one group on screen; the rest is counted. */
export const GROUP_CAP = 50;

export interface ChangeLine {
  key: string;
  ticket: string;
  /** The ticket's title, a question's text or a comment's. */
  text: string;
  /** Beside the id: the status, or the way it took. */
  note: string;
  /** Under it: reasons, an answer, the ticket a question is about. */
  detail: string[];
  /** Null = nothing to open (a purged ticket). */
  href: string | null;
  /** Null = not recorded. */
  at: string | null;
  by: string | null;
}

export interface ChangeGroup {
  key: string;
  heading: string;
  lines: ChangeLine[];
}

export interface ShownChanges {
  groups: ChangeGroup[];
  /** The lines of all groups. */
  count: number;
  /** What the reader did, left out. */
  own: number;
}

/** `todo → doing → done`. */
export function statusPath(row: ChangedStatus): string {
  const path = [...(row.from === undefined ? [] : [row.from]), ...row.steps.map((step) => step.status)];
  // An entry that was merged in from before the current one.
  if (path.at(-1) !== row.to) path.push(row.to);
  return path.join(" → ");
}

export function shownChanges(data: ChangesData, code: string): ShownChanges {
  const { actor } = data;
  // An unrecorded actor may be anyone.
  const mine = (by: string | undefined): boolean => by !== undefined && by === actor;
  const ticketHref = (id: string): string => `/${code}/t/${encodeURIComponent(id)}`;

  const ticketLine = (id: string, text: string, rest: Partial<ChangeLine>): ChangeLine => ({
    key: id,
    ticket: id,
    text,
    note: "",
    detail: [],
    href: ticketHref(id),
    at: null,
    by: null,
    ...rest,
  });
  const statusLine = (row: ChangedStatus): ChangeLine =>
    ticketLine(row.id, row.title, {
      note: statusPath(row),
      detail: row.steps.flatMap((step) => step.reasons ?? []),
      at: row.at,
      by: row.by ?? null,
    });
  const questionLine = (row: ChangedQuestion, answer: string[]): ChangeLine =>
    ticketLine(row.ticket, row.question, {
      key: row.id,
      detail: [...answer, row.title],
      href: `/${code}/q/${encodeURIComponent(row.id)}`,
      at: row.at,
      by: row.by ?? null,
    });
  const statusMine = (row: ChangedStatus): boolean => row.steps.every((step) => mine(step.by));

  let own = 0;
  const others = <T>(rows: T[], isMine: (row: T) => boolean): T[] => {
    const kept = rows.filter((row) => !isMine(row));
    own += rows.length - kept.length;
    return kept;
  };
  const byMine = (row: { by?: string }): boolean => mine(row.by);

  const groups: ChangeGroup[] = [
    {
      key: "created",
      heading: "Created",
      lines: others(data.created, byMine).map((row) =>
        ticketLine(row.id, row.title, { note: row.status, at: row.at, by: row.by ?? null }),
      ),
    },
    { key: "closed", heading: "Closed", lines: others(data.closed, statusMine).map(statusLine) },
    { key: "moved", heading: "Moved", lines: others(data.moved, statusMine).map(statusLine) },
    {
      key: "retitled",
      heading: "Retitled",
      lines: data.retitled.map((row) => ticketLine(row.id, row.to, { detail: [`was: ${row.from}`] })),
    },
    {
      key: "deleted",
      heading: "Deleted",
      lines: data.deleted.map((row) =>
        ticketLine(row.id, row.title ?? "", {
          note: row.purged ? "purged" : "",
          href: row.purged ? null : ticketHref(row.id),
          at: row.at ?? null,
        }),
      ),
    },
    {
      key: "restored",
      heading: "Restored",
      lines: data.restored.map((row) => ticketLine(row.id, row.title, { note: row.status })),
    },
    {
      key: "questions",
      heading: "New questions",
      lines: others(data.questions, byMine).map((row) => questionLine(row, [])),
    },
    {
      key: "answered",
      heading: "Answered questions",
      lines: others(data.answered, byMine).map((row) =>
        questionLine(
          row,
          [...(row.approved ?? []), ...(row.answer === undefined ? [] : [row.answer])].map((text) => `answer: ${text}`),
        ),
      ),
    },
    {
      key: "comments",
      heading: "New comments",
      lines: others(data.comments, byMine).map((row) =>
        ticketLine(row.ticket, row.text, {
          key: row.id,
          detail: [row.title],
          href: `${ticketHref(row.ticket)}?tab=comments&focus=${encodeURIComponent(row.id)}`,
          at: row.at,
          by: row.by ?? null,
        }),
      ),
    },
  ].filter((group) => group.lines.length > 0);
  return { groups, own, count: groups.reduce((sum, group) => sum + group.lines.length, 0) };
}
