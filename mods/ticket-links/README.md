# ticket-links

A Claude Code mod that links the ticket and question ids in Claude's replies to
the local Ticket app, so an id no longer has to be copied into its search.

- **In a reply:** a whole ticket id of a registered project (`TCK-k3v9`) or a
  whole question id (`q-7k2m9xq`) becomes a link. Code blocks, commands, paths
  and existing links are left alone.
- **Above the prompt:** a box lists the last reply's ids, with each ticket's
  title and status. Hide clears it until the next reply.
- **Right-click a ticket link** (desktop app): "Open in built-in browser".

A click on a link follows your own link setting.

## Requirements

`ticket serve` on its default address, `http://127.0.0.1:7878` (fixed in
`hooks/links.ts`). With the server down nothing new is linked. The mod reads
`/api/projects`, `/api/questions` and the tickets a reply names, and sends
nothing anywhere else. Nothing is drawn on mobile: a phone cannot reach the
server.

## Install

From a clone of this repository:

    claude plugin marketplace add <path-to-the-clone>
    claude plugin install ticket-links@ticket

It is read from the clone, so an edit reaches each session started after it.

## Develop

    just mod-check     # validate, then hooks/register.test.tsx

`mod-check` needs a Claude Code that knows the `ContextMenu` component (2.1.330
does, 2.1.319 does not); `CLAUDE=<path>` picks the binary.
