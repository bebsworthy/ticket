// A claim's hold on a ticket (TCK-6whs): since when, until when, and whether
// its lease ran out. Only a ticket in doing has one to show.

import type { Ticket } from "../api/types.ts";
import { formatDay } from "./history.ts";
import { absoluteStamp, ageAgo } from "./questions.ts";

export interface Hold {
  /** The lease ran out. */
  expired: boolean;
  /** `since 14:02`, or once expired `expired 2h ago`. */
  text: string;
  /** `until 18:02`, while a lease runs. */
  until: string | null;
  /** Both stamps in full. */
  title: string;
}

const DAY_MS = 86_400_000;

/** The clock time when it is near enough to say it all, else the day. */
function moment(at: number, now: number): string {
  const clock = `${String(new Date(at).getHours()).padStart(2, "0")}:${String(new Date(at).getMinutes()).padStart(2, "0")}`;
  const sameDay = formatDay(at, now) === formatDay(now, now);
  // A lease that ends after midnight still ends at a time of day.
  return sameDay || (at > now && at - now < DAY_MS) ? clock : formatDay(at, now);
}

/** Null when nobody works on it, or an older server does not say. */
export function holdOf(
  ticket: Pick<Ticket, "status" | "assignee" | "claimed_at" | "lease">,
  now: number,
): Hold | null {
  if (ticket.status !== "doing" || !ticket.assignee || !ticket.claimed_at) return null;
  const since = `since ${moment(Date.parse(ticket.claimed_at), now)}`;
  let title = `claimed by ${ticket.assignee} on ${absoluteStamp(ticket.claimed_at)}`;
  if (!ticket.lease) return { expired: false, text: since, until: null, title };
  const ends = Date.parse(ticket.lease.expires_at);
  const expired = ends <= now;
  title += `\nlease ${expired ? "expired" : "until"} ${absoluteStamp(ticket.lease.expires_at)}`;
  return expired
    ? { expired, text: `expired ${ageAgo(ticket.lease.expires_at, now)}`, until: null, title }
    : { expired, text: since, until: `until ${moment(ends, now)}`, title };
}
