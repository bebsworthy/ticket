---
id: TCK-rcvp

title: Questions asked by an agent are recorded as asked by the human

status: backlog
closed:
status_changed: 2026-11-16T20:06:49Z

theme: agent-integration

release:

created: 2026-11-16T20:06:49Z

blocks: []

related: [TCK-3q0b]

parent:

rank: 6291456
---

# Description

**Seen 2026-11-16:** every BRL question shows "asked by Boyd". Agents asked all of them, and the API returns `asked_by: "Boyd"` for each. The UI cannot tell an agent's question from the human's, and the decision-queue mockup (TCK-3q0b) needs that distinction.

## Investigate
- Where `asked_by` comes from today (the actor resolution in `actor.rs`: git user name, env?), and whether an agent can already set it (`TICKET_ACTOR` or similar).
- Whether the skill or the installed agent block should set an agent identity, for example `TICKET_ACTOR=agent:claude`.

## Direction
- Record the asker as an actor with a kind: `human:<name>` or `agent:<name>`. Keep it as plain text in the event so old lines stay valid; per-line `v` rules apply if the field changes.
- The UI shows `agent · claude` with "on behalf of <human>" when both are known.
- The same applies to answers and resolutions, so the history says who decided.

This is a human decision area; file a question with the options before implementing.
