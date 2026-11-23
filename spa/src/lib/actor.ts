// Actors as the server records them (SPEC §4.1, TCK-rcvp): an agent is
// `agent:<agent>` with an optional ` for <principal>`, any other text is a
// human. Plain text everywhere — parsed here, for display only.

export interface Actor {
  kind: "agent" | "human" | "unknown";
  /** The agent's or the human's name; empty when unknown. */
  name: string;
  /** Who the agent acts for, when recorded. */
  principal: string | null;
}

const AGENT = /^agent:([a-z0-9][a-z0-9._-]{0,31})(?: for (.+))?$/;

export function parseActor(text: string | null | undefined): Actor {
  if (text === null || text === undefined || text === "") return { kind: "unknown", name: "", principal: null };
  const match = AGENT.exec(text);
  if (match === null) return { kind: "human", name: text, principal: null };
  return { kind: "agent", name: match[1]!, principal: match[2] ?? null };
}

/** What the UI prints: `agent · claude, on behalf of Ada` — without the
 * principal when there is none or `short` — or the name as recorded. */
export function actorText(text: string | null | undefined, short = false): string {
  const actor = parseActor(text);
  if (actor.kind !== "agent") return actor.name;
  const agent = `agent · ${actor.name}`;
  return actor.principal === null || short ? agent : `${agent}, on behalf of ${actor.principal}`;
}
