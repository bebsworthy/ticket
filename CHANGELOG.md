# Changelog

Format: one line per ticket, newest first. Dates are UTC. The spec's changelog
lives in `docs/SPEC.md`; this file tracks the product.

## Unreleased — v1 complete (GATE-4 PASS, 2026-08-27; all four milestones, 31/31 tickets)

- **TCK-zshp — Open children first.** A parent's Children list shows the
  open children before the finished ones, so the fold after five shows the
  work still to do.
- **TCK-yj16 — A query language.** `ticket query 'is:ready status:todo
  modified:7d'` keeps the tickets that match every `key:value` term: fields,
  states, what a ticket has, dates, and links (`under:`, `blocks:`,
  `blocked-by:` follow them all the way; `--tree` nests the matches). A space is
  AND, a comma OR, a leading `-` NOT; `ticket query --help` has the keys. The
  find field of Board, List, Timeline and Streams takes the same; its `?` lists
  the keys. API: `GET /api/projects/<CODE>/query` and `…/tasks?query=`.
  **Upgrade:** re-run `ticket skill install` for the new skill text.
- **TCK-e97g — Ticket templates.** A file in `<task_dir>/_templates/` is what a
  new ticket starts from: its description, its spec, and its status, theme and
  release unless you give them. `task new --template bug`, a Template select in
  the composer, `New <title>` in the palette. `ticket init` writes `bug`,
  `feature` and `spike` (`--no-templates` leaves them out); an existing project
  gets them with `ticket template install`, and edits them as it likes. A spec
  of headings, HTML comments and empty list items now counts as none, also in
  tickets made without a template. Ticket pages no longer show HTML comments.
  **Upgrade:** re-run `ticket skill install` for the new skill text; with
  embeddings, the next `index build` embeds every ticket again.
- **TCK-9trw — The project's activity.** A page in the sidebar's Project group
  that says who did what, newest first and live: new tickets, moves with their
  reasons, questions and answers, comments, assets, comments on documents. It
  reads what is recorded already, so the past is there too. Filters by kind and
  by who (only agents, only me). API: `GET /api/projects/<CODE>/activity`. No CLI.
- **TCK-tgxb — A document shows the git-ignored files it links to.** Images show
  in the Docs view and links open, whatever the file's type, as long as a
  document that git sees links there; nothing else git ignores is served. Such a
  file is only read: it is not in the tree, and ignored markdown is shown as a
  file. The same people can edit documents, so whoever reaches the server can
  link to `.env` and read it (SPEC §7 "What can be read"). New dependency:
  `pulldown-cmark`.
- **TCK-abyx — No dialog's timer outlives its unit test file.** Each file waits
  30 ms at its end, so that bits-ui's reset of the body's style finds a document.
- **TCK-tgeg — `skill install` adds no second copy of the block.** When
  `CLAUDE.md` imports `AGENTS.md` (or is a symlink to it), the default for claude
  is `AGENTS.md`; a file that already has the block is refreshed. Flags and typed
  answers are followed as before.
- **TCK-rzaz — The start of a ticket id is enough to read it.** `ticket task map`
  or `ticket task TCK-map brief` is `TCK-mapk`, when no other live ticket's id
  starts so: at least 3 characters, one of them a letter. Several matches are
  listed and refused. Commands that write still need the whole id; given a part
  they write nothing and say which ticket it may mean. The HTTP API is unchanged.
- **TCK-22s1 — Agents write a ticket's id and title at first mention.** The skill
  asks for both the first time a message to the human names a ticket, and the
  id alone after that. The AGENTS.md/CLAUDE.md block is unchanged. **Upgrade:**
  re-run `ticket skill install` for the new skill text.
- **TCK-xm9z — New tickets get letters-only ids.** `TCK-mapk` instead of
  `TCK-w9zq`: easier to read, say and remember. Four letters up to 342 tickets
  in a project, then five (1,605), then six. Existing ids do not change, the two
  forms mix, and older versions of `ticket` read the new ids. Question, comment
  and asset ids stay as they were.
- **TCK-pksg — A live update leaves a comment being edited alone.** While a
  comment's edit was open, every change on its ticket or document moved the
  focus to the thread's dismiss button: what was typed next went nowhere, and
  Enter closed the thread with the edit. Also, when a pasted or dropped file
  was in while the focus was elsewhere, the caret after it became a selection
  of its reference, which the next text or asset inserted replaced.
- **TCK-cjwn — A kept draft never overwrites a newer text unasked.** An unsaved
  description, spec or report that came back after the ticket's text had changed
  looked current, and Save replaced the newer text without a word. It is now
  marked as changed elsewhere, as a document's is; a draft kept before this
  change is marked too, since what it was made from is not known. A change of
  the status or of another document does not mark it. Also: Save waits for the
  ticket's text, what is typed while a save is under way is not lost, and Reload
  sources keeps the draft when the text cannot be read.
- **TCK-js4j — Comments on wrapped lines quote what was selected.** In a
  description, spec or report, a selection in a wrapped list or quote line, in
  padded inline code, or in code inside a list or a quote was stored as other
  text. It now maps as in the project's documents. Comments already stored keep
  their text, and their mark moves to it. A code block of several lines in a
  list, in a quote or indented now shows its own lines: before, the text after
  it stood in it, and the rest of the document was one piece off.
- **TCK-xrwq — Create a document in the web UI.** "New document" on the Docs
  pages and in ⌘K: choose a folder and a name, write, save. The file is created
  by the first save, in the working tree, with the folders it needs; nothing is
  committed and nothing is replaced. A name is refused, with the reason, where
  the document would not show: what git ignores, the tickets' folder, outside
  the project, a name that is taken. **Whoever can reach `ticket serve` can now
  also create markdown files, those that agents follow included.**
- **TCK-pk5y — Edit a document in the web UI.** Edit on a document's page opens
  the ticket editor on the project's markdown file and saves it to the working
  tree: source and preview, drafts, ⌘S. Nothing is committed. A file that
  changed meanwhile is never overwritten unasked, and its line endings, BOM,
  final newline and mode stay. Comments move with their text. **Whoever can
  reach `ticket serve` (see `allowed_hosts`) can now change every markdown file
  git sees in a registered project, `AGENTS.md` and `CLAUDE.md` too, which
  agents follow**; its startup warning says so.
- **TCK-qg4r — Comment on a document in the web UI.** Select text in one of the
  project's markdown files and comment on it, as on a ticket: marks, threads,
  resolve, reopen, edit, remove. A close from the CLI shows live, with its note.
  The tree counts the open ones; those of a document that is gone are listed
  too. A document that changes while you write keeps what you wrote and asks for
  the place again when that moved.
- **TCK-2gjd — Comments on documents, for the agent.** `ticket doc comment
  list` prints the open comments on the project's markdown files, each with
  its text, where that is in the checkout you are in, and what it says;
  `close <cid> --note "…"` closes one and `reopen` undoes that. They are in a
  log that is committed (`docs/tasks/_docs/comments.jsonl`, re-run `ticket
  init` for its merge rule). `ticket changes` ends with the documents that
  have open ones, the skill says to look, and the AGENTS.md/CLAUDE.md block
  (v6, `ticket skill install`) names the command. Writing them comes with the
  web UI (TCK-qg4r).
- **TCK-k59a — Docs: the project's markdown in the web UI.** A new sidebar
  entry lists the markdown git sees in the project, as a tree with a filter.
  Relative links work: to another document, to a heading or an `<a id>`, to a
  ticket, to a folder, and to any other file git sees (shown read-only, with a
  download); a link to nothing is marked. Ticket ids are chips, images show,
  and a change on disk appears by itself. ⌘K finds documents by path and title.
  `[docs] exclude` in `.ticket/config.toml` hides what you do not want in the
  tree. Whoever can reach `ticket serve` (see `allowed_hosts`) can now read
  every git-visible file of a project, not only tickets.
- **TCK-veh6 — Drag and drop in the list.** Drag a row to sort it in its
  section or into another section to change its status; a line shows where it
  lands, folded and empty sections take a drop, and the list scrolls near its
  edges. On the board, a drop on a card of an open Done or Canceled column no
  longer fails, and Escape during a drag no longer closes the peek or clears
  the selection.
- **TCK-thtz — A selection on a ticket page survives live updates.** Every
  event in the project (another ticket's move, a comment on the spec) redrew
  the document on screen, and the text you had selected was lost. It is now
  redrawn only when it or its comments changed.
- **TCK-bkn1 — A ticket's documents are read on white in light mode.** The
  description, spec and report had the page's grey behind their text. Dark
  mode is unchanged.
- **TCK-01fd — Streams: one word for the parallel work plan.** `ticket plan`
  is now `ticket stream` (same subcommands), the web tab, sidebar and palette
  say Streams, the API is `/api/projects/<CODE>/streams` and the live event is
  `stream`. Nothing stored changes: the streams you have stay as they are, and
  `set` takes the same text. `unplanned` is now "Todo in no stream"
  (`no_stream` in JSON). Links to `/<CODE>/plan` open the Streams tab; the old
  command and API path are gone, without an alias. Markdown format 34.
  **Upgrade:** re-run `ticket skill install` for the new skill text.
- **TCK-s15v — A refused request keeps its answer.** `ticket serve` closed the
  connection when it answered before the request's body had arrived (a 403 of
  the request boundary, a 404, a 405), so the client could see a reset instead
  of the answer. It now reads such a body to its end and throws it away, at
  most 1 MiB and 1 second.
- **TCK-hr1p — A chip on a ticket page opens its ticket again.** On a ticket
  opened from the board, the list, the timeline or the plan, nothing opened
  another ticket in place: not the link chips, a reference, the palette or a
  toast. The link chips are real links now (⌘-click opens a new tab). Leaving
  unsaved text asks in a dialog of the app's own, so a browser that blocks
  prompts no longer blocks the move.
- **TCK-071v — The report in the web UI.** The ticket page has a Report tab
  between Spec and Comments: read it, edit it, comment on a selection, like the
  description and the spec; a comment on the report opens there. An empty report
  offers the `report template` command to copy, and ⌘K labels a match in a
  report and opens it there. In `brief`, assets the report references are
  `linked from report` (markdown format 33).
- **TCK-3ejs — Agents write the report, and the next one reads it.** `brief`
  shows the ticket's report and the Result and Decisions of its blockers and
  children, and asks for a report before `move done`. Moving to done without
  one prints a `hint:` (exit code and JSON unchanged). The skill says what goes
  in a report and what goes in a question. Markdown format 32. **Upgrade:**
  re-run `ticket skill install` for the new skill text.
- **TCK-vrm8 — Open the web UI from a phone.** `allowed_hosts` in
  `~/.config/ticket/serve.toml` lists host names `ticket serve` also answers
  to, so a tunnel such as Tailscale can bring a phone to it (README, "From a
  phone"). The server still listens on 127.0.0.1 only, only that file adds a
  name, and nothing changes without it. There is no login: anyone the tunnel
  lets in can read and change every registered project. Copy buttons work over
  plain http too.
- **TCK-5mw7 — Comments on the report.** `comment add --target report` anchors
  to a span of the implementation report and follows its edits, like on the
  description and spec; `task <ID>` and `brief` show them last. Storage schema
  28, markdown format 31. **Upgrade:** a clone with an older `ticket` reports a
  conflict on the `discussion.jsonl` of a ticket that has such a comment, and
  only there, until it is upgraded.
- **TCK-43rm — A debug build does not migrate the live tracker by accident.**
  Opening the database of the checkout it was built in fails while migrations
  are pending, unless `TICKET_DEV_MIGRATE=1`. Release builds and other projects
  are not affected.
- **TCK-z7vr — Implementation report.** A third document per ticket beside the
  description and the spec: `task <ID> report get|set|append|patch`, with
  `report template` printing its sections (result, decisions, left out,
  checked). It travels through git as `report.md`, which exists once a report
  is written, and is searched (`--scope report`). Storage schema 27, markdown
  format 30; tickets without a report keep every byte and revision. A
  `report.md` someone put into a ticket's directory by hand becomes its report
  at the next `ticket sync`.
- **TCK-1qaa — Similarity search from a typed query in the web UI.** ⌘K lists
  the tickets closest to a phrase under "By meaning", after everything else.
  Without the model or the index it lists ranked word matches and says why, as
  the similar panel now does too; one button downloads the model and builds
  the index, with progress. `ticket serve` then keeps the index of every
  project fresh (ADR 0006; `TICKET_AUTO_INDEX=off` opts out). The server never
  downloads without the click. Needs the `embeddings` feature (`just install`
  has it); other builds get the word matches.
- **TCK-9hkw — ⌘K finds tickets and questions by id.** Whole or partial, with
  or without the code (`TCK-jva`, `jvaf`, `q-ca1`), in any project, from `/q`
  too, and in pasted text: backticks, brackets, a URL, several ids at once. New
  read-only route `GET /api/lookup`. Word searches keep their results first;
  ids they happen to be the start of come last, under "By id".
- **TCK-0acv — Edit part of a description or spec.** `task <ID> desc patch` and
  `spec patch` read search/replace blocks on stdin: each SEARCH must match
  exactly one place, byte for byte, and all blocks apply or none. A unified diff
  works too, by its text (line numbers are ignored). Markdown format 29.
- **TCK-tdvj — Agreed artifacts: the rule is in the skill only.** The
  AGENTS.md/CLAUDE.md block (v5) no longer carries the "attach agreed
  artifacts" sentence. The skill's "Agreed artifacts" section, the assets in
  `brief` and the `hint:` stay. **Upgrade:** re-run `ticket skill install` to
  replace the block in place.
- **TCK-a077 — Load remote content in an HTML or SVG preview.** The asset
  viewer still loads nothing remote by itself; a `Load remote content` button
  reloads the preview with the `https:` stylesheets, fonts and images it links.
  Scripts never run, before or after. The choice is for that file's content and
  that page session: a replaced file, or a reload, asks again.
- **TCK-sscm — What changed since a point.** `ticket changes --since` lists
  what happened to the tickets since a commit, a date or your own last mark
  (`--mark`): created, closed and moved with their reasons, retitled, deleted,
  new and answered questions, new comments. The web UI has the same list as a
  `Changes` button on Board, List, Timeline and Plan: what others did since you
  last pressed `Mark as seen`. Storage schema 26, markdown format 28.
- **TCK-ag4w — Ticket ids in text are links, and can be linked.** An id in a
  description, spec, comment, question or answer shows the ticket's status and,
  on hover, its title; a click opens it. The small menu beside it relates the
  ticket you are reading to it, or makes it a blocker, blocked or the parent.
  Copying and commenting across an id work as before.
- **TCK-p3gf — Ready filter and what holds a card back.** A `Ready` toggle in
  the filter row of Board, List, Timeline and Plan (`?ready=1`) keeps the
  tickets that can start now, by the rule `ticket ready` uses. The `blocked`
  badge names its blockers and knows those of a parent; a card with an open
  blocking question says `waiting on you`; a ticket's page says above its links
  what holds it back.
- **TCK-qy1r — The project menu keeps the first key.** An arrow key pressed
  as the menu opened was undone a frame later, and the menu lost the focus when
  the sidebar folded under it. An asset viewer closed the instant it opened no
  longer closes the next one.
- **TCK-6whs — Claims can expire.** `claim --ttl 4h` (also `next --claim` and
  the API) puts a claim under a lease; `claim_ttl = "4h"` in
  `.ticket/config.toml` does it for agents' claims, off by default. The holder
  renews it with `ticket task <ID> heartbeat`; once it ran out anyone takes the
  ticket over with `ticket task <ID> reclaim`, and one of several wins. Human
  claims never expire unless asked to. `next` and `ready` name expired leases;
  cards show since when, until when, and how long a lease has been over.
  Leases are in the database only: a heartbeat touches no file, and other
  clones see the assignee alone. Storage schema 25.
- **TCK-s19b — Say why a status changed.** `--reason` on `task <ID> move`,
  `update` and `claim` (and `reason` on the API) leaves a one-line note on the
  change; on the current status it goes on the latest one. A warned change
  (no spec, open blockers, open children) ends with that command, and its
  toast has Add reason. The ticket shows the reasons of its current status,
  the Timeline those of every one. A note is a `status.note` line in
  `discussion.jsonl` (version 3): older builds report a conflict on a ticket
  that has one, and read every other ticket as before. Storage schema 24.
- **TCK-218a — A retried create makes one ticket.** `ticket task new --key K`
  (and `key` on the create API) returns the ticket already created with that
  key instead of a second one: same id on line 1, a `nothing created` line,
  exit 0, `created: false` in `--json`. Keys are per project database, not in
  the mirror; a soft-deleted ticket keeps its key, a purge frees it. Storage
  schema 23.
- **TCK-8aa8 — Starting a blocked ticket says so.** Moving a ticket to doing,
  or claiming it, while something open blocks it (or a parent of it) still
  works, and warns: `warning: PRJ-x has 2 open blockers: …` on the CLI, an
  `open_blockers` object in `data.warnings`, a toast line with Open blocker in
  the web UI.
- **TCK-hhx3 — Asset help cites the right SPEC section.** `ticket task <ID>
  --help` and the `asset` page say SPEC §4.6, not §5.3 (the project registry).
- **TCK-ma7j — New tickets start in backlog; todo wants a spec.** `task new`,
  `POST /api/…/tasks` and the composer create in `backlog` unless you name a
  status (scripts that rely on todo pass `--status todo`). Moving a ticket
  into todo without a spec still works, and says so: a CLI warning with both
  ways out, a toast with Write spec and Move to backlog, a "no spec" badge on
  the card, a flag in `next`, `ready` and `plan`. In `--json` that warning is
  an object, `{kind, message, data}`, in `data.warnings`.
- **TCK-sc5p — `ticket ready`.** Lists every ticket that can start, in
  order; `--explain` says why the others cannot. `next`, the plan and `ready`
  now share one rule, so an open blocking question takes its ticket out of
  all three until you decide, and a ticket waits for what blocks its parent
  (unless that is part of the same family). Other questions never hold a
  ticket back.
- **TCK-vw7y — Both clones close one ticket.** Two clones that move the same
  ticket to the same status and then merge no longer stop at "history diverged":
  the earliest move stays and `ticket sync` imports it on both sides, also when
  the ticket reopens around it.
- **TCK-kzns — Claude Code mod.** `mods/ticket-links` links the ticket and
  question ids in Claude's replies to the local app and lists them above the
  prompt. Install it from a clone (its README); `just mod-check` tests it.
- **TCK-svpd — Plan folds finished work.** A stream still in progress shows its
  open tickets first and folds the finished ones into one line (`14 done · 1
  canceled`). The Done block lists one line per stream, its tickets on a click.
  A stream names its owner once; a ticket names only a different assignee.
- **TCK-f5at — Sidebar.** A sidebar replaces the top bar and the views get its
  height. The mark and the project's code open a project menu with open tickets
  and questions to decide per project, and All questions. The sidebar folds to
  icons (its button or `[`; remembered, folded on narrower windows until you
  choose) and slides in on a phone. The mark no longer opens the project picker.
- **TCK-rxzg — Filters and the peek drawer on Plan.** The plan has the shared
  filter row: tickets that don't match are hidden, a stream says how many it
  hides and whether the next one is among them, and progress and order still
  describe the whole plan. A click opens the ticket beside the plan instead of
  leaving it. `ticket plan --json` rows carry theme, release, parent and the
  old id.
- **TCK-jg75 — View URLs and one shared filter row.** Board, List, Timeline
  (formerly History) and Plan each have their own URL and tab, and the bare
  project URL opens the last one used. Find, theme, release and parent filters
  follow you from view to view, each view keeps its own options, and the
  timeline's less-used options sit in a Display menu. A ticket's Esc and
  breadcrumb go back to where it was opened from, switching project keeps the
  page, and the old `/history` links still work.
- **TCK-czk2 — Question answers and notes render as markdown.** An answer in
  your own words, a note on a choice and a note asking for more context show
  their images, diagrams and asset cards on the ticket, the question page, the
  inbox and `/q`, instead of the markdown source. A plain answer looks as
  before, line breaks included.
- **TCK-xfx1 — Assets in markdown.** A link to an asset on a line of its own
  shows the asset: a diagram, an image, or a card that opens the viewer; one
  inside a sentence gets a small kind chip. This holds in descriptions, specs,
  comments and questions, on the question page and `/q` too. Every editor has
  an Asset button that lists the ticket's assets and inserts the right
  reference, and a file pasted into or dropped on the text is attached and
  linked in place.
- **TCK-sf0w — A new assets panel.** A ticket's assets are a list with a
  tile per kind, captions and versions. Add files by the button, a drop or a
  paste: each shows its progress and can be cancelled, a failed one stays with
  the server's message and Retry, and a name that is taken asks whether to
  replace or keep both. Captions and names are edited in place, a file can be
  replaced, its versions listed, and a text file edited in the page with a
  live preview; a save over someone else's version asks first. Remove takes
  one click with eight seconds to undo it. The list is fully usable from the
  keyboard, and on a phone its menus are bottom sheets.
- **TCK-8n07 — Asset files can be moved, and merged.** Renaming a file in
  a ticket's `assets/` by hand (or an interrupted `asset update --name`) is a
  rename now: id, caption and references stay, and the report says
  `renamed:`. Deleting one by hand stays a conflict, and `ticket sync
  --keep-file` accepts it. Two branches that added one name each are a
  conflict on that file instead of on the whole log, with both resolutions;
  keeping both files settles it without one. A git-lfs pointer and a text
  file with conflict markers are never taken for an asset's bytes. A
  `--keep-db` that refuses writes nothing, and the conflict count is the
  number of conflicts listed.
  **Upgrade:** re-run `ticket init` in each project for the new
  `.gitattributes` line (`assets/** -merge`), and `ticket skill install` to
  refresh the skill.
- **TCK-33rh — Assets can be edited.** `asset replace` puts new bytes under
  the same id and name, `asset update` renames an asset or changes its
  caption, and `asset versions` lists what it was. A reference to an old name
  keeps working after a rename, and a replaced image reloads in an open page.
  A replace first copies the old bytes to `.ticket/lost+found/` and says
  where; `--if-sha` (`If-Match` over the API) refuses one that would overwrite
  bytes the caller has not seen. The API gains `PUT` and a wider `PATCH` on an
  asset, its versions and a by-name route.
  **Upgrade:** re-run `ticket skill install` to refresh the skill.
- **TCK-5yyv — Asset ids and captions travel with the ticket.** An asset's
  id, caption and history are recorded in a per-ticket `assets.jsonl` and
  arrive with a clone or a pull. Before, a fresh clone renumbered the assets
  and lost every caption. Ids are hash ids now (`a-7k2m9xq`); an old
  `a-000012` still resolves in the clone that numbered it. Two clones that
  find the same committed file give it the same id.
  **Upgrade:** the database moves to schema 22, which older binaries cannot
  open: install, then restart `ticket serve`. Re-run `ticket init` in each
  project for the new `.gitattributes` line, then `ticket sync` and commit
  the `assets.jsonl` files it writes. Re-run `ticket skill install` to
  refresh the skill.
- **TCK-rcvp — Agents are recorded as agents.** A write made by an agent
  (a question, an answer, a claim, a status move) is recorded as
  `agent:claude for Ada` instead of `Ada`, and the web UI shows
  "agent · claude, on behalf of Ada". Claude Code is detected
  (`CLAUDECODE=1`); `TICKET_AGENT=<name>` names any other agent, or one of
  several, and `TICKET_AGENT=` opts out. `TICKET_ACTOR` still wins, verbatim.
  `ticket serve` never detects an agent: a click in the web UI is the human.
  **Upgrade:** what is already recorded stays. A ticket or plan stream an
  agent holds as `Ada` is now somebody else's to that agent, so it cannot
  `unclaim` or `release` it: do that as `TICKET_ACTOR=Ada`, or yourself.
  Re-run `ticket skill install` to refresh the skill and the instruction
  block (v4).
- **TCK-59dk — A flaky checkout test, fixed.** Git's detached maintenance
  could repack a test's repository while the test cloned it. Every git below
  a test world now runs without it, through the world's git config. Tests
  only.
- **TCK-590a — Project counts leave out closed tickets.** The project
  switcher and the project picker show how many tickets are open, and the
  number follows a ticket that closes or reopens. `ticket project list --json`
  and `/api/projects` gain `open_tickets`; the CLI table is unchanged.
- **TCK-r08t — The ticket icon.** `Ticket.app` has an icon (a white ticket on
  the accent blue), and the website a favicon, the mark beside "ticket" on the
  project picker and at the start of the header. The header's mark opens the
  picker, also when the server was started inside a project.
- **TCK-7msp — A flaky mirror-lock test, fixed.** The test killed a lock
  holder while it was starting `git config user.name`, whose child has a copy
  of the lock for a few milliseconds. It now waits for the holder to be
  parked, and a new test shows that a running git child never keeps a dead
  holder's lock. Tests only.
- **TCK-s5yr — A macOS menubar app.** `just install-menubar` builds
  `Ticket.app` from `macos/` (native Swift, nothing but the Command Line
  Tools needed) into `~/Applications`. It starts, stops and restarts `ticket
  serve` as a launchd agent that comes back after a crash, shows in the menu
  bar whether the server is up and how many questions wait for you, lists
  them by project with a click to each, opens any project's board, and offers
  a restart when a newer `ticket` was installed. A server you started in a
  terminal is used and never stopped. Settings, all off by default: start the
  server at login, open the app at login, stop the server when quitting.
  `just uninstall-menubar` takes it all away again. No CLI change.
- **TCK-st5d — Every project's questions in one place.** `/q` is the
  questions inbox over every project: same list, panel and keys, a chip per
  project to filter, live, and each answer goes to its own project (so does
  an undo, wherever you press it). Reach it from the project picker ("N to
  decide across all projects"), the project switcher and the palette. `ticket
  project questions` lists the same from any directory, and `ticket serve`
  gains `GET /api/questions` (questions and ticket counts of every project in
  one answer) and `GET /api/events` (one live feed saying which project
  changed). A project that is gone, broken or slow shows as an error and
  never hides the others. Also: an answer that lands after you moved to
  another question no longer shows up on that one.
- **TCK-ecm6 — Plan page: only the blockers that matter.** A long
  "blocked by" list no longer hides the ticket's title or makes the page
  scroll sideways. Blockers the plan order already implies are gone, so
  the rest stand out: they name their stream and say "not in plan order".
  A ticket being worked on keeps showing every open blocker.
- **TCK-ej25 — `ticket serve` starts outside a project.** It used to exit
  1 with "no Ticket project found" although a running server reaches every
  registered project. Started anywhere else it now serves them all:
  `/` shows the project picker (with the `ticket init` hint when nothing is
  registered, or the error when the registry cannot be read), the startup
  line reads `ticket serve · all · <url>`, and `/api/health` answers
  `served: null`. Inside a project nothing changes, and an unknown
  `--project` or a project that cannot be opened is still an error.
- **TCK-s46e — `ticket serve` refuses cross-site requests.** The server
  has no auth, so a web page open in your browser could create tickets
  through a cross-site POST, or read and change everything through DNS
  rebinding. Every request must now name the server by a loopback name
  (`127.0.0.1`, `localhost` or `[::1]`, any port), and a write that
  carries an `Origin` must carry the server's own; anything else is a 403
  that writes nothing. The web UI, SSH port forwards, curl and scripts
  work as before. **Behavior change:** a reverse proxy or tunnel that
  forwards its own hostname (Tailscale serve, caddy) now gets 403 until
  TCK-vrm8 brings an allowlist.
- **TCK-6bqf — Plan page reads top to bottom.** The Plan tab no longer
  scrolls sideways: "Ready now" lists every stream that can start (or is
  in progress), then "Then" steps for the waiting ones, with streams
  wrapping in a grid; finished streams fold into one closed "Done" block.
  Each stream shows one "after" list (finished deps ticked), what it
  unblocks, and "Next" only where work can start; waiting streams show
  compact rows, and the assignee is labelled.
- **TCK-d8az — Images with alt text no longer show a red warning.**
  Markdown with `![alt](…)` rendered a "image alt text is not mappable"
  warning on every surface (descriptions, specs, comments, questions, the
  asset viewer). Alt text still cannot carry a comment anchor, but that is
  expected, not a rendering problem; real warnings (mermaid errors, a
  renderer that failed to load, unresolved assets) still show.
- **TCK-97s7 — Asset viewer: preview any asset in the browser.** Every
  row of the assets panel opens a viewer over the ticket page: images fit
  the window (click for full size), SVG shows as an image, an HTML mockup
  renders in a sandboxed frame (no scripts, forms or popups), markdown
  and mermaid render (following light/dark live) with a Rendered / Source
  switch, JSON is pretty-printed, text and logs show as code (the first
  1 MiB of a big file), PDFs open in the browser's viewer, and anything
  else offers Download. ←/→ step through the ticket's assets, Esc closes,
  and `?asset=<id>` links straight to one.
- **TCK-5kha — Agreed artifacts go on the ticket.** The skill gains an
  "Agreed artifacts" rule: when the human agrees a mockup, diagram,
  schema or sample output, attach it as an asset in the same turn (source
  over pictures, a caption saying what was agreed and when) and link it
  from the description or spec. The managed AGENTS.md/CLAUDE.md block
  (v3) carries the same nudge in one sentence — re-run
  `ticket skill install` to pick both up. `ticket task <ID> brief` lists
  the ticket's assets (newest first, with captions and which document
  links each one), and a description or spec that mentions a mockup,
  wireframe, diagram or screenshot on a ticket with no assets prints a
  `hint:` to attach it.
- **TCK-srfk — Decide from the ticket page; peek at the ticket from a
  question.** A ticket with questions to decide shows a banner above its
  tabs; Decide opens the decision panel in a column beside the page,
  which narrows, so the description stays readable. After a decision the
  column moves to the ticket's next question and closes after the last;
  Esc or Back closes it. On the inbox and the question page, "Open
  ticket", the ticket id or `o` opens the ticket in the board's drawer
  next to the question instead of leaving it, and Esc comes back to the
  question (full screen on a phone).
- **TCK-t8a2 — Questions inbox v3: a triage list beside one decision
  panel.** The inbox lists questions grouped by ticket (a ticket with a
  blocking question first), one line each with its age, a blocking marker
  and the recommended option; `j`/`k` or a click shows a question in the
  decision panel beside the list. After you decide, the row is struck
  through, Undo shows for 8 seconds, and the panel moves on to the next
  question; the last one shows "Nothing to decide". The tabs are now To
  decide and Waiting on agent (answered or asked for more context, with the
  outcome, its date and how long the agent has had it); a chip picks out
  questions on done or canceled tickets, and "Close question…" resolves
  one after a warning. The question page walks the same order and is the
  phone layout. The nav badge counts the questions to decide.
- **TCK-paa6 — Decision panel: option cards, Decide, undo.** Questions
  are decided in one panel on the inbox card, the question page and the
  ticket's Questions tab: the options are cards with nothing pre-selected,
  and Decide (or `1`–`9` then Enter) commits the choice, with an optional
  note. "Answer in my own words" and "Ask for more context" open their
  text box only when asked for. Every decision can be undone for 8 seconds
  (`u`). A decided question shows the choice with Change; a clarify
  request shows the note with Withdraw. Questions with no context get a
  notice, old one-paragraph questions are split at their first sentence,
  an old "(recommended)" in an option shows as the badge, ticket ids are
  links, and a question the agent edited since you last saw it is marked.
- **TCK-y72z — Answered questions show their answer and its date.** An
  answered card in the Questions inbox now shows what was decided without
  expanding — the approved option(s), or the free answer quoted (a note
  when both) — with `answered <age>` and who answered. The age counts from
  the decision, not from when the question was asked. The ticket's
  Questions tab and the question page show the same outcome, so an
  approval is dated too. Every question JSON view (API and `--json`)
  gains `decided`: when the standing decision was last changed, derived
  from the discussion log (null while open). No migration.
- **TCK-4wqq — Asset media types: detect, store, serve and reference by kind.**
  Assets now get their real type: SVG, HTML, markdown, mermaid (`.mmd`),
  JSON and text are detected from the file name and bytes (binary
  signatures still win), so `.html` no longer lands as
  `application/octet-stream`. Every asset says what kind it is (`kind`:
  image, svg, html, markdown, mermaid, json, pdf, text or other) and
  carries its markdown `reference` — a link for non-images, with spaces
  and parentheses in the file name encoded. `asset add`, the `## Assets`
  section and the `asset list` table show the kind. The byte route serves
  each kind with its own headers: HTML, SVG and text display in the
  browser inside a CSP sandbox (no scripts, no remote loads), PDF inline,
  anything else as a download; `?download=1` always downloads. **Run
  `ticket sync` once after upgrading** to correct the types of existing
  assets (no `modified_at` change). SPEC 0.9.27.
- **TCK-payc — Asset sync no longer deletes a live file when a removed asset shares its name.**
  Adding a file, removing it and adding a file with the same name again
  used to make the next `ticket sync` delete the new file (the removed
  asset's cleanup claimed its path) and then report it missing. Files now
  pair to assets by name, live first: a removed asset owns its filename
  only when no live asset holds it, and `--keep-file` / `--keep-db` act on
  the live asset too. A failing `--keep-db` on a live asset's conflict now
  writes nothing. SPEC 0.9.26.
- **TCK-7v8m — Questions UI v2: context-first inbox and a full-page question view.**
  Each question has its own page, `/:code/q/<qid>`, that reads like a
  short design doc: the ticket and asker, the question, its context
  (diagrams, images, tables), one section per option with its own
  `Approve option N`, and "None of these, or not sure" (free answer or
  `Need more context`). A decision moves straight to the next question
  waiting on you (blocking first, then oldest) until **All caught up**;
  `j`/`k`, `1`–`9` + `Enter`, `o` and `Esc` work on the page, and live
  updates never move you (a banner says what changed elsewhere). The
  inbox shows collapsed cards with the ticket's own words (the new
  `ticket_excerpt` field), a context excerpt and the option titles;
  `Enter` opens the page. The inbox and the ticket's Questions tab share
  the same decision layout. SPEC 0.9.25.
- **TCK-1fxx — Skill and template nudges for rich questions.**
  `ticket task <ID> question template` prints a ready-to-paste
  `question add` heredoc for the ticket (front matter keys commented, a
  context paragraph, two options; `--json`: `{ticket, template}`), and a
  `question add` that draws an input-quality warning (no context, no
  option detail, …) adds one `hint:` pointing at it. The skill gains an
  **Asking the human** section — the question-writing standard, a bad
  and a good worked example, when to set `blocking` and `multiple`,
  editing and answering a clarify flag — and leads with the markdown
  heredoc (JSONL is still accepted). The managed AGENTS.md/CLAUDE.md
  block moves to v2 and the `brief` footer names the markdown form
  instead of JSONL. **Re-run `ticket skill install`** to pick up the new
  skill and block (this repo's own AGENTS.md block updates the same
  way). SPEC 0.9.24, markdown format 15.
- **TCK-6cbv — Clarify flag and changing a decision before resolve.**
  The human can hand an open question back to the agent:
  `ticket task <ID> question clarify <qid> [--note TEXT]` flags it
  ("need more context") without answering it — `question list`, the
  question block, `ticket task <ID>`, `brief` and `ticket next` (a
  `clarify requested` note per flagged question, `data.clarify`) show it,
  and the agent answers with `question edit`, which clears the flag (as
  do `answer`, `approve` and `question unclarify`). Until the agent
  resolves, the human can change their decision in place: **`approve`
  now replaces the earlier approval on single-choice questions** (every
  existing question — mark a question `multiple` to keep multi-select,
  where `approve` still adds), `question unapprove <qid> [N]` withdraws
  one or every approval and `question unanswer <qid>` clears the free
  answer (the question is open again when nothing remains; a resolve
  that missed the change is stale). The JSON view gains `clarify`; new
  log ops `question.clarify`/`unclarify`/`unapprove`/`unanswer` and the
  `replace` key on `question.approve`; API routes `POST|DELETE
  …/questions/{qid}/clarify`, `DELETE …/approve[/{n}]`, `DELETE
  …/answer`; SSE kinds `clarified`, `unclarified`, `unapproved`,
  `unanswered`. The web UI's Q&A panel and inbox get "Need more
  context", a "waiting on agent" marker, switch/undo of an approval and
  clearing the answer. SPEC 0.9.23, storage schema 21, markdown format
  14.
- **TCK-sydn — Question editing: reword a question in place.**
  `ticket task <ID> question edit <qid>` takes one question on stdin in
  the `question add` formats (markdown or JSONL, local images included)
  and replaces the whole body of an open or answered question — same id,
  one discussion. Changed options (or a `multiple` flip) clear the
  human's approvals with a `note:` advisory; the free answer is kept.
  Resolved questions, unchanged bodies and invalid input refuse with
  nothing written. Edited questions show ` · edited <date>` and carry
  `edited`/`edited_by` in JSON; the edit travels as a `question.edit`
  event (an edit that meets a resolve on another clone is ignored with a
  sync note). `PATCH /api/projects/{CODE}/tasks/{id}/questions/{qid}` and
  the SSE `edited` kind; the suggestion rows now shrink with the option
  list. SPEC 0.9.22, storage schema 20, markdown format 13.
- **TCK-vhsa — Markdown question input.** `question add` takes markdown
  on stdin as a quoted heredoc — `#` question, context below it, `##`
  options with free-markdown detail, ` (recommended)`, front matter for
  `default`/`blocking`/`multiple` — so agents write rich questions with no
  JSON escaping; JSONL (a leading `{`) still works. Errors name the
  physical line and write nothing; questions without context or options
  without detail warn (both formats). Local images (`![s](./s.png)`)
  upload as ticket assets in the same transaction and the link becomes
  `assets/s.png`; a retry reuses the attached file. The API never reads
  server-local files. SPEC 0.9.21, markdown format 12.
- **TCK-hg07 — Mermaid diagrams and images in every markdown surface
  (SPA).** ```` ```mermaid ```` fences render as diagrams in descriptions,
  specs, the editor preview, comments and questions (the full mermaid
  package as lazy chunks, loaded only on a page with a fence; the source
  stays one click away and keeps its comment anchors; invalid diagrams show
  their source plus a warning; diagrams follow light/dark live). Images fit
  the column, open a lightbox, never send a Referer, and `assets/<name>`
  references resolve on every surface including the Questions inbox.
  Remote images are click-to-load: nothing is fetched until the viewer
  clicks the placeholder. The bundle gate now budgets only the initial JS
  (entry + static imports) and fails if mermaid becomes eager; chunk names
  are hex at generation (rollup `hashCharacters: "hex"`), so lazy imports
  resolve. Release binaries grow by about 5 MB. SPEC 0.9.20.
- **TCK-97av — Rich questions: context, option detail, recommended,
  default, blocking, multiple choice (CLI, API, storage).** A question can
  now say why it is asked (`context`, markdown), what each option means
  (`suggestions[].detail`), which option is `recommended` (at most one),
  what the agent does if nobody answers (`default`, 1-based), whether it
  is `blocking` (informational) and whether several options may be
  approved (`multiple`). New JSONL keys on `question add` (validated with
  `line N:` errors, nothing written on a bad batch), always-present JSON
  view keys, and additive markdown: ` · blocking` / ` · multiple choice`
  on the block heading, the context paragraph, ` *(recommended)*` /
  ` *(default if unanswered)*` option markers with indented detail, a
  `**blocking** · ` prefix and ` · multiple` / ` · default N` hints in
  `question list`, `q-… blocking` in `ticket task <ID>`. Questions without
  the new fields render exactly as before. `ticket search --scope
  questions` now also matches the context and every option's text and
  detail (existing databases re-index those tickets on upgrade). Storage
  schema 19, markdown format 11, SPEC 0.9.19. **Upgrade note:**
  `discussion.jsonl` moves to event format v2 — every new comment or
  question event is written as v2 (existing v1 lines are never rewritten
  and keep their eids). After upgrading, any ticket that gets a new comment
  or question event becomes unreadable to older `ticket` binaries (a
  conflict "written by a newer ticket — upgrade ticket"): upgrade every
  clone, agent and CI image together, and never resolve that conflict with
  `--keep-db` on an old binary (it archives the newer events and that
  clone loses them).

- **TCK-n1kg — The SPA build is no longer committed (build, web UI).**
  `crates/ticket/spa/dist/` is now a gitignored build artifact: `just spa`
  builds it, `just check`/`just install`/`just e2e*` and CI build it first,
  and a release build with `TICKET_REQUIRE_SPA=1` refuses to embed anything
  but a real build. A pure-cargo build without it still compiles and serves
  a small "web UI not built" placeholder page (the API works; `serve` warns
  on stderr). **Existing clones lose the dist files on pull: run `just spa`
  (or `just dev`, which does it once) to get the UI back.** SPEC 0.9.18,
  ADR 0004.

- **TCK-se8t — `ticket serve` no longer misses a `git pull` that lands
  mid-tick (server).** The SSE watcher recorded a fresh probe after its
  pre-flight instead of the one the pre-flight acted on, so a HEAD move
  landing during a tick was marked seen and never checked: the board stayed
  stale (a pulled ticket never appeared) until an unrelated change. It now
  records what it acted on and re-checks on the next tick.

- **TCK-5cra — Failing commands write nothing (CLI, API).** A refused
  `theme add`/`rename`/`delete` no longer exports the seeded theme registry
  to `_themes/` first, a `sync --keep-file`/`--keep-db` naming no conflict
  no longer runs the repair, import, export or reindex phases, and a
  failing mutation no longer records the pre-flight's bookkeeping (the
  bootstrap marker, the git fingerprint, the task-dir mtime) — it lands
  with the next successful write. Pending imports a command depends on
  still land (q-wtwk15p, decided). SPEC 0.9.17.

- **TCK-c04z — Deleted ticket's detail page: banner, Restore, read-only
  panes (web UI).** A deep link (or board peek) to a soft-deleted ticket
  shows a deleted banner with when it was deleted, a Restore button and the
  `ticket task <ID> restore` line; every pane is read-only until it is
  restored, the page flips live on `deleted`/`restored` events, and the ⌘K
  palette offers `Restore this ticket`. The brief and similar panels are no
  longer fetched for a tombstone (they 404ed). SPEC 0.9.16.

- **TCK-7eqw — `just dev-env` shell keeps the toolchain working (dev
  tooling).** `scripts/dev-world.sh env` now also exports the real
  `RUSTUP_HOME`, `CARGO_HOME`, `NVM_DIR`, `PLAYWRIGHT_BROWSERS_PATH` and
  `npm_config_cache` before moving HOME, so cargo, `just spa` and `just e2e`
  run inside the dev world; a re-eval inside the shell keeps the pinned values.

- **TCK-q9f7 — Integration tests consolidated into six targets
  (internal test overhaul).** The 79 top-level `tests/*.rs` suites and
  the `api/` binary are now `engine`, `cli`, `server`, `contract`, `crash` and
  `perf` (each `tests/<target>/main.rs` with a module per area; filter
  with `cargo test --test engine sync::core::`). `cargo test` builds 8
  executables instead of 83 and runs ~46 s instead of ~66 s with the same
  1156 passed / 11 ignored. `clippy.toml` now disallows
  `std::env::{set_var, remove_var, set_current_dir}`; golden re-pins are
  `BLESS=1 cargo test`.

- **TCK-dfx0 — Release-build e2e leg serving the embedded SPA (internal
  test overhaul).** A new `spa-release` CI job builds `--release` over a
  fresh `npm run build`, moves the dist away, and runs the smoke, the
  journey and `spa/e2e/embedded.spec.ts` (dist absent, no
  `TICKET_SPA_DIR`, index / deep-link / hashed-asset headers from the
  embed) against it; `just e2e-release` runs the same leg locally.

- **TCK-wjqn — Playwright golden-path journey + resilience smokes
  (internal test overhaul) — and the restart-resume fix it found.**
  `spa/e2e/journey.spec.ts` walks one ticket through composer, peek, ⌘S
  edit, anchored comment, a CLI-asked question answered in the UI, a
  board drag, the ⌘K jump and a live CLI move, then reads it all back
  through `--json`. `spa/e2e/resilience.spec.ts` covers server restart,
  failed write then recovery, a live project switch, the unknown-id deep
  link and bulk theme/release. Fix: an SSE client that had seen every
  event and resumed after a server restart got no `gap`, so a write made
  while the server was down never reached its view; a nonzero
  `Last-Event-ID` at or below the new hub's boot seq now answers the
  reset `gap` (refetch).

- **TCK-thyp — Playwright shared fixture, hermetic env, no fixed waits
  (internal test overhaul).** The 14 fixture specs drop their copy-pasted
  spawn/health/teardown blocks for `useProject` (`spa/e2e/fixture.ts`):
  `ticket serve --port 0` with the bound port read from the startup line,
  every inherited `TICKET_*` variable dropped and HOME / registry / models
  in a temp world — so `just e2e` from a `just dev-env` shell no longer
  registers fixture projects in the dev registry. The shared server uses
  the same scrubbed env. All `waitForTimeout` calls are gone (`page.clock`
  for the picker debounce, write counters plus a sync point for "nothing
  happened"), CSS hooks become test ids (`md-render`,
  `question-suggestion-text`, `board-columns`, `project-switcher-label`,
  `data-drag-ghost`, `data-picked`), and CI fails on flaky tests.

- **TCK-w7ea — fuzz harness: one parallel property per parser, round
  trips, two new cargo-fuzz targets (internal test overhaul) — and two
  mirror round-trip fixes it found.** A title or assignee holding
  U+2028/U+2029 lost the space next to it on every import (the YAML 1.1
  parser folds those as line breaks inside the single-quoted form); such
  values now render double-quoted with `\uXXXX` escapes. A rank-only
  conflict hunk quoted inside a description was resolved like a
  frontmatter one (its marker lines vanished on import); the TCK-0133
  resolution now rewrites the frontmatter only. `fuzz/` gains
  `parse_patch` and `parse_plan`. No CLI or golden change.

- **TCK-pcmt — CLI usage errors exit 1 and emit a `usage` envelope
  under `--json`.** Unknown commands or flags, conflicting flags and
  missing arguments exited 2 — the needs-attention code — with clap's
  text on stderr and nothing on stdout even under `--json`. They now exit
  1; with `--json` anywhere in argv (stage-two `task <ID> …` included)
  stdout carries `{"ok":false,"error":{"code":"usage",…}}`. Exit 2 means
  only needs-attention. `--help`/`--version` unchanged (SPEC 0.9.15 §6).

- **TCK-5akk — every `--help` page and the mirror file bytes are
  golden-pinned (internal test overhaul).** `tests/golden/help-tree.txt`
  pins all 75 help pages below the root, stage-two `task <ID> …`
  included, and a binary smoke test checks the real binary prints the
  same bytes. The `ticket.md`/`history.log`/`questions.md` byte pins move
  from inline literals to `tests/golden/mirror/`, so the mirror format
  now moves `MD_FMT_VERSION` like the CLI markdown (SPEC 0.9.14 §5.2).
  `scripts/check-goldens.sh` also counts untracked new goldens. No
  output change; `MD_FMT_VERSION` stays 10.

- **TCK-zx2w — a schema-1 database with comments or questions upgrades
  again (internal test overhaul).** The v2 FTS backfill read the
  creation-order columns that only exist from v13, so upgrading a genuine
  v1 database holding discussion rows failed; the new in-source prefix
  migration matrix (`store/schema.rs`) caught it and the backfill now reads
  only v1 columns. Every upgrade test starts from a genuine old database
  (`store::testing::create_at_version`) instead of `DROP`s over a current
  one, and a database from a newer build is tested to be refused before
  any DDL. No schema, CLI or format change.

- **TCK-mkp8 — the cargo-fuzz targets build and run in CI again
  (internal).** A one-character syntax error had kept `frontmatter_yaml`
  from compiling, unnoticed because nothing built `fuzz/`. The new
  `fuzz.yml` workflow (pinned nightly) builds all targets on relevant PRs
  and pushes and runs each for 60 s weekly; `just fuzz-build` / `just fuzz
  <target> [secs]` do the same locally. The redundant `parse_spec_md`
  target is gone (the stable harness covers it), `fuzz/Cargo.lock` and
  seed corpora under `fuzz/seeds/` are committed, and minimized crashes
  committed under `fuzz/regressions/` replay in `cargo test`. No product
  change.

- **TCK-47ms — removed `ticket migrate ids`.** Every project is on hash
  ids, so the one-shot converter (TCK-0128) and its in-flight
  `MIGRATING-IDS` marker are gone; `ticket migrate …` is now an unknown
  command (exit 2). Legacy ids keep resolving everywhere (aliases, `was:`,
  discussion aliases are permanent). A pre-migration directory from an old
  branch is still refused, with a hint to copy its edits into the migrated
  ticket and delete it. The root `--help` is now golden-pinned, so the
  visible command tree is enforced; markdown format 10 (no render change).

- **TCK-nmah — the project is in the API path; assets open in the right
  project.** Every project-scoped route moved under
  `/api/projects/{CODE}/…` (tasks, assets, questions, themes, history,
  plan, search, sync and the SSE feed `events`); `GET /api/projects` and
  `GET /api/health` stay global, and the project identity and counts that
  health used to report are `GET /api/projects/{CODE}`. The
  `X-Ticket-Project` header and the silent fallback to the project
  `ticket serve` started in are gone, so an asset thumbnail, "Open in new
  tab", a download link or a markdown embed in a second project no longer
  answers `not found in project <boot project>`. Ids must belong to the
  path's project (404 otherwise); old unprefixed routes answer a routing
  404 that points at the new prefix. Markdown links to `assets/<name>`
  (not just images) now open the asset. **Breaking** for anyone scripting
  the JSON API with `curl`: prefix project paths with
  `/api/projects/<CODE>`. SPEC 0.9.12.
- **TCK-h33c — `questions.md` no longer conflicts in git.** The generated
  question view is now local to each clone: `ticket init` (fresh and
  re-run) maintains a managed block in `<task_dir>/.gitignore` listing
  `questions.md`, and each clone renders its own view from the
  union-merged `discussion.jsonl` — two branches that both touch a ticket's
  questions merge with zero git conflicts. An absent view (fresh clone,
  worktree, local delete) is never `missing`: the next mutating pass writes
  it quietly. The TCK-0131 pulled-view special cases (render-equal views,
  regenerate-and-archive on pull, the audit's "pulled view" record) are
  gone. A directory git emptied around the local view (a pulled rename
  or purge) is a leftover the next regeneration sweeps, never a duplicate
  id. New `task-dir gitignore:` init line and `--json`
  `task_dir_gitignore` field. **Upgrade:** re-run `ticket init`, then
  untrack the committed views once — init prints the command when any are
  tracked: `git rm --cached -r --quiet -- '<task_dir>/**/questions.md'`,
  and commit. Merging a branch that still tracks and edits a
  `questions.md` after that commit gives a one-time modify/delete conflict;
  resolve it with `git rm`. SPEC 0.9.11.
- **TCK-fgq3 — the SSE watcher no longer gaps on the tail of a write.**
  A tick landing inside a mirror-regenerating mutation (the domain commit,
  then each regenerated file's bookkeeping commits) attributed the domain
  row, and the next tick saw the bookkeeping tail as an unattributable
  commit: a spurious refetch-everything `gap` frame after an ordinary
  write (the `sse` single-event flakes under load). The watcher and the
  reconnect sweep now scan only while the mirror lock is free, leaving a
  bump pending while a batch holds it, and reconcile anyway after 8 busy
  ticks (~2 s). No contract change.
- **TCK-j36d — a pulled close keeps the mover's `closed:` stamp.**
  Importing a move into `done`/`canceled` (a `git pull` of another clone's
  close, a merge-driver result, a resolved `ticket.md`, a replaced
  `history.log`) set `closed_at` to the import time, so the pulling clone
  regenerated a different `closed:` line, its revision disagreed with the
  mover's, and the line churned on every push/pull. `closed_at` now takes
  the entering stamp (`status_changed_at`) on every path; `closed:` stays
  non-importable. Existing rows are not rewritten. SPEC 0.9.10.
- **TCK-stcf — fresh-database adoption is linear in the number of
  tickets.** `ticket sync` over an empty database (a fresh clone, a
  `TICKET_WORKTREE=local` worktree) adopts 10,000 tickets in 9.2 s
  (release, warm cache), was 95 s. The `mirror_state` prefix queries
  range-search the primary key, one adoption pass lists the task dir once
  (`DirIndex`) and reads `_purged.log` once, `locate_tickets` looks each id
  up directly, and a ticket's search-index rows are deleted by rowid through
  the new `fts_rows` map (storage schema 18) instead of a scan of the whole
  index. Adoption no longer rewrites a file that already holds the
  canonical bytes, and a written file's bookkeeping rows commit together.
  New perf budget `perf_adopt_all_under_budget` (10 s). SPEC 0.9.9.
- **TCK-gchx — writes refuse while a fresh clone's backlog is unadopted.**
  A database never reconciled with its task dir (a fresh clone, a
  `TICKET_WORKTREE=local` worktree) now refuses every CLI and API mutation
  — exit 2 / HTTP 409 `ok:false` `conflict`, nothing written, the message
  naming `ticket sync` — until `ticket sync` adopts the committed ticket
  directories. A new `mirror_meta` marker (`bootstrap.adopted`) replaces
  "the DB has no ticket row" as the bootstrap test, so a first write can
  no longer silence the stderr hint and hide the backlog; brand-new and
  already-complete projects bootstrap on their first write. SPEC 0.9.8.
- **TCK-7ev9 — `ticket init` git-ignores the database.** Init (fresh and
  re-run) now maintains a managed allowlist block in `.ticket/.gitignore`
  (`*`, `!.gitignore`, `!config.toml`), so `git status` after a fresh init
  shows only committable files: the database, WAL/SHM, mirror lock,
  `migrate ids` backups and `lost+found/` stay out. New `gitignore:` init
  line and `--json` `gitignore` field; a database already tracked by git
  gets a `git rm --cached` hint. The managed-block code is shared with
  `.gitattributes` (`project/managed_block.rs`). SPEC 0.9.7.
- **TCK-c327 — docs describe the app as it is today.** README,
  `docs/ARCHITECTURE.md`, `docs/CONVENTIONS.md` and `docs/build.md`
  rewritten for the current app (hash ids, the git integration, the plan,
  the dev world); new `docs/DEVELOPMENT.md`; SPEC 0.9.6 brings §1/§2/§5.1/
  §6/§8/§11 in line with the code (docs only — no CLI, help, golden or
  behavior change). `docs/QUESTIONS.md` retired (human decisions live in
  ticket questions); the early UX review moved to `docs/history/`.
- **TCK-mrnc — hermetic dev world.** `just dev` serves a throwaway world
  (`target/dev-world/`: its own HOME and registry, a seeded fake project
  KITE) on :7878; `just dev-env` / `just dev-reset` shell into or wipe
  it. Playwright's shared server now seeds and serves its own temp world
  from the same script instead of the repo checkout and the real
  registry, and never reuses a server already on its port. `just e2e`
  runs the suite. CI drops its register-and-sync seeding step.

- **TCK-0139 — ADR 0003: per-worktree database for agent worktrees
  (no-go).** We tested whether agent worktrees should default to their own
  database (`TICKET_WORKTREE=local`) instead of the main checkout's. The
  decision is no: the TCK-0104 redirect stays the default and `local`
  stays the opt-out. No behavior change. With a database per worktree,
  claims no longer block each other across worktrees (two claims of one
  ticket both succeed and collide only at merge), the work plan is
  missing in the worktree, the human loses the live board, and a fresh
  worktree must adopt the whole backlog (95 s at 10,000 tickets). The
  merge-back itself was clean (0 conflicts for disjoint work). The ADR
  also records four merge defects that affect separate clones today:
  quadratic adoption, `closed:` re-stamped on import, `questions.md` git
  conflicts, and a mutation on an empty database hiding the backlog.

- **TCK-0138 — a parallel work plan (streams) for orchestrating
  implementers.** A main agent can now split the todo backlog into
  streams for N implementers: `ticket plan set` reads a short markdown
  plan (`## A`, `## B after A`, `## D after B, C`, one `- <ID>` per line)
  and `ticket plan` prints it back with each stream's state (done, active,
  ready, waiting), progress, current ticket and claimant — in the same
  format, so the plan can be edited and re-set at any time. `ticket plan
  ready` lists the streams that can start; `ticket plan claim|release
  <stream>` give a stream an owner (strict, one winner); `ticket next
  --stream <S> --claim` hands an implementer its stream's current ticket
  and never skips ahead (exit 0 with nothing to do while the stream waits,
  is blocked, or is done). The plan is advisory: it lives in the database
  only (not in git), never moves a ticket and never adds a `blocks` link;
  `plan set` warns about plans that contradict a dependency and about
  todo tickets left out. The web UI gains a read-only Plan tab (streams in
  waves, unplanned tickets on the side); the API gains `/api/plan` routes
  and an SSE `plan` event. The agent skill gets a "parallelize the
  backlog" recipe. Storage schema 17; markdown format 9 (new surfaces
  only).

- **TCK-0137 — actors, stale-write checks, assignee and atomic claim.**
  Several agents (or a human in the browser next to an agent on the CLI)
  used to overwrite each other silently. Now every status move, ticket
  creation, comment and question event records *who* did it
  (`TICKET_ACTOR`, else `git config user.name`, suffixed with the worktree
  name inside a linked worktree), mirrored into `history.log` and
  `discussion.jsonl` and shown as `· by <name>` in comment and question
  blocks. Tickets gain an `assignee` (a `ticket.md` line of its own when
  set): `ticket task <ID> claim` takes a ticket and moves it to doing in
  one atomic step — exit 1 if anyone already holds it —, `unclaim`
  releases it, and `ticket next --claim` claims the next ready ticket,
  moving on to the following one when another agent wins the race; plain
  `next` skips assigned tickets. `update` accepts
  `"expect_revision": "<revision>"` and refuses (exit 1, conflict) when
  the ticket changed since it was read; the web UI always sends it, keeps
  your draft when a save is refused, and saves again on request to
  overwrite. Storage schema 16; markdown format 8 (new `assignee:` /
  `by` segments only — nothing changes for tickets without them).

- **TCK-0135 — a field-level merge driver for `ticket.md`.** Two clones
  editing the same ticket used to need a hand merge whenever git's text
  merge met two edits to one line: both adding a `blocks`/`related` link,
  both re-ranking a card, both moving the status. `ticket init` (also
  re-run in an existing project or a fresh clone) now adds
  `docs/tasks/**/ticket.md merge=ticket` to `.gitattributes` and registers
  a merge driver in the clone's `.git/config`: git then merges `ticket.md`
  field by field — one-sided changes apply, link lists merge as sets
  (additions and removals from both sides), the lower rank wins, the
  description goes through git's own line merge — and leaves conflict
  markers only around a field both sides changed differently. A file it
  cannot read (a newer format, a hand edit with an unknown key) falls back
  to git's line merge. The driver is optional: a clone without it merges
  as before. Run `ticket init <CODE>` once per clone to install it.

- **TCK-0134 — branch checkouts and pulls.** Checking out an older branch
  (or `git stash`, `reset --hard`) used to make its older files look like
  hand edits, and the next command imported them over newer database
  state. Now a file that is an earlier generation of ours, or whose status
  history lost entries, is *regressed*: never imported, never overwritten,
  reported as a conflict (`ticket sync --keep-file <path>` rolls back on
  purpose). When git `HEAD` switched branches with changed files (or a
  pull touched more than 25 tickets), mutations stop auto-importing and
  exit 2 with one warning until `ticket sync` (or a checkout back); read
  commands stay silent. A smaller pull's edits and new ticket directories
  now import and adopt on the next mutation — no `ticket sync` needed —
  and `ticket serve` notices pulls on its own. HEAD is read from `.git`
  files (worktrees, packed refs), never a git subprocess. Upgrading
  migrates the database on first use (schema 15).

- **TCK-0132 — links, themes and tombstones travel through git.** Three
  things used to stay behind in one clone's database. `blocks:` and
  `related:` in `ticket.md` now import like `parent:` — edit them by hand
  or pull them, and the links follow (a bad id is a conflict; a blocks
  cycle is applied and named). Custom themes are mirrored as one file per
  theme, `docs/tasks/_themes/<slug>.toml` (name, description, color), so a
  fresh clone knows them and two clones adding different themes never
  conflict; deleting a theme on one clone deletes it on the others. A
  `deleted:` line is honored: tombstoned tickets no longer come back on a
  fresh clone, and a restore propagates too. A purge is recorded in
  `docs/tasks/_purged.log` (union-merged), so other clones purge the
  ticket on their next `ticket sync` (`purged:` line) instead of
  reporting it `missing` — unless they still hold local files for it,
  which is a conflict (`--keep-db` purges, `--keep-file` restores).
  Upgrading migrates the database on first use; then per project run
  `ticket init <CODE>` (adds the `.gitattributes` line), `ticket sync`
  (writes `_themes/`), and commit.

- **TCK-0131 — comments and questions travel through git.** They used to
  live only in each clone's database, so an agent's question asked on one
  machine never reached the human on another. Each ticket now carries a
  `discussion.jsonl` beside `ticket.md` — an append-only log, one event
  per line, merged by git's `merge=union` — and every comment/question op
  appends one line to it; `ticket sync` (and every mutating command)
  replays the events another clone pushed. Two clones answering and
  commenting at once merge cleanly; a resolve that missed a newer answer
  is ignored with a `note:` line. Comment and question ids are now random
  (`c-7k2m9xq`, `q-7k2m9xq`) — take them from the output (`comment add`
  prints the id first); old `c-000123`/`q-000045` ids keep working.
  Upgrading migrates the database on first use; then per project run
  `ticket init <CODE>` (adds the `.gitattributes` line), `ticket sync`
  (writes the logs, re-renders `questions.md` with the new ids), and
  commit. `ticket migrate ids` no longer rewrites comment/question text.

- **TCK-0133 — board drags no longer conflict on merge.** The column
  order moves from the shared `docs/tasks/_board.md` (rewritten by every
  drag, so nearly every merge conflicted there and one side's order was
  dropped) into each ticket's `ticket.md` as a `rank:` line. Drags of
  different cards on two clones merge clean; when both sides move the
  same card, `ticket sync` settles the conflicted `rank:` line by
  keeping the lower (higher-up) position — no human decision. A fresh
  clone restores every column's order from the files. `_board.md` is
  gone: run `ticket sync` once with the OLD binary first (so a pending
  hand edit of it imports), then with this one — it adds the `rank:`
  lines (`reformatted: N`) and deletes `_board.md` — and commit both.
  `ticket sync --json` loses its `board` object.

- **TCK-0130 — status moves on two clones no longer conflict in git.**
  The status history leaves the `history:` block of `ticket.md` for a
  `history.log` beside it (one `status@timestamp` line per move), which
  git merges with its built-in `merge=union`: `ticket init` now writes a
  managed `# >>> ticket` … `# <<< ticket` block into the project's
  `.gitattributes` (your own lines are left alone; re-running is
  harmless). `ticket sync` sorts and dedupes whatever the merge produced;
  if the latest entry disagrees with `status:`, it reports a conflict
  that says which to fix. Old files still import. Per project: run
  `ticket init <CODE>`, then `ticket sync`, and commit both.

- **TCK-0129 — ticket.md no longer changes on every write.** The
  `modified:` and `revision:` lines are gone from the file (they stay in
  the database; `task <ID>` still shows both), so comments, questions,
  attachments and board drags leave `ticket.md` untouched, and the
  frontmatter fields sit in blank-line separated groups so two clones
  editing different fields (say title and status) merge with plain git.
  Old files still import; run `ticket sync` once per project to rewrite
  them in the new layout (`reformatted: N`) and commit the result.
- **TCK-0128 — ticket ids are short hashes; old ids keep working.**
  New tickets get ids like `TCK-k3v9` (random, longer as a project
  grows) instead of `TCK-0042`, so two clones or branches no longer hand
  out the same id. `ticket migrate ids` converts every registered project
  once: it backs up each database, refuses a dirty tree, renames the
  ticket directories, rewrites id mentions in tickets, comments and
  questions (across projects), records `was: TCK-0042`, and makes one
  commit per repo (`--dry-run` previews). Old ids still resolve on every
  command and API route, and `task <ID>` shows `· was TCK-0042`.
  `list --sort num` is now `--sort created`; creation order is by
  creation time. Stop `ticket serve` before migrating.
- **TCK-0136 — concurrent agents no longer trip over each other.**
  Ticket commands that change the markdown files now take turns through
  a lock file (`.ticket/ticket.db-mirror.lock`): a second agent waits —
  printing who holds the lock every 5 s — instead of reporting a bogus
  "both sides changed" conflict, and the web UI answers a retryable 409
  after 10 s. Renaming a ticket's directory after a title change is now
  a plain rename: nothing is staged into git's index any more, and git
  still records it as a rename when you commit.
- **TCK-0126 — dependency security fixes and audit gates.** The bundled
  SQLite moves past a known CVE (rusqlite 0.42), the embeddings model
  download picks up patched rustls/webpki, and tokio/rustix are past
  unsound releases; the SPA's shipped bundle has no known advisories.
  CI now audits both dependency trees (weekly too) and fails if the
  committed web UI doesn't match a fresh build.
- **TCK-0123 — the History forecast ignores pauses.** The forecast's
  pace now comes from the project's last 30 active days (days with any
  status change, reaching back up to a year) rather than the last 30
  calendar days, so a break no longer stretches the projected dates.
- **TCK-0124 — the agent skill matches the CLI.** The installed skill now
  lists the statuses and the theme registry rule, shows a working
  `question add` line, sends agents to `question list` for answers and to
  `comment list` for review comments, says open questions never change the
  exit code, and covers `next`, `brief`, `search`, soft delete (never
  `--purge`) and never `edit`. `task <ID> update --help` and its
  unknown-field error now name the accepted fields; patching `card_rank`
  points at `position` and `ticket order`. Two architecture-doc errors and
  a SPEC example (`"Doing"`) are fixed.
- **TCK-0122 — the CLI shows and sets the board order.** `ticket list`
  now sorts like the board — doing, todo, backlog, idea, each top to
  bottom, then the closed tickets newest first — with a `#` column giving
  each ticket's position in its column (`--sort num` for creation order).
  `ticket order todo` prints a column; `ticket order todo set` reorders it
  in one call from a list of IDs on stdin (listed first, the rest keep
  their order). `ticket task <ID> move <status> --top|--bottom` places a
  single ticket, and `ticket next` names the first unblocked todo ticket
  (`--brief` for its briefing). Board order is the priority order — the
  agent skill says so. The list table's shape changes (markdown format 4).
- **TCK-0120 — the History page forecasts when the todo queue clears.**
  A Forecast row (shown by default; the toolbar toggle hides it) pins
  under the timeline's axis: from now, a solid bar to the date the open todo + doing tickets are 50% likely done
  and a faded one to 85%, projected from how many tickets the project
  actually finished per day over the last 30 days (idle days included),
  not from summed doing time. The queue follows the find/theme/release/
  parent filters; the pace is the whole project's.
- **TCK-0119 follow-ups — History page polish; aligned select chevrons.**
  The History page sorts by most recent close by default, runs about a
  screen past today and opens with today two-thirds across (the latest
  bars no longer hug the right edge), gains an Hour zoom, and filters by
  current status through a checkbox menu (replacing the "Show idea and
  backlog" toggle — idea/backlog time before todo is always drawn,
  faded). Clicking a row opens the ticket in the side peek, as on the
  board. App-wide, dropdowns draw their own chevron, inset like their
  text, instead of the browser's arrow pressed against the right border.

- **TCK-0119 — a History page shows how each ticket moved through its statuses.**
  A new History tab draws every ticket as a row of colored bars on a
  timeline, one bar per status, from the time it entered todo until it
  closed. The final close is a marker rather than a bar; a done that was
  reopened keeps its bar; idea and backlog time is behind a toggle. Filter
  by text, theme, release, parent and time range (active or closed in the
  range), sort, group by theme or parent, and zoom by day, week or month;
  a summary gives the median and p85 cycle time. Served by a new
  `GET /api/history`.

- **TCK-0118 — tickets remember every status they went through.**
  Each status change is now recorded, and the list lives in the mirror as
  a `history:` block in `ticket.md`, so a database rebuilt from the
  markdown (a fresh clone) keeps it. Pulled or hand-edited histories
  import on `ticket sync`; a broken list is a conflict, never dropped.
  Tickets moved before this change start recording on their next move;
  `scripts/seed-history-from-git.py` rebuilds their past from the
  mirror's git log — it skips tickets git only saw in one status, and
  importing a seeded history leaves each ticket's `modified` date alone. Storage schema 11 — a binary older than this one
  refuses the migrated database, so reinstall after upgrading.

- **TCK-0117 — the board shows every open ticket.**
  Open tickets were capped at 50 behind a "show more" link, with the
  newest ones cut first. The board and list now load them all; only the
  closed group keeps its window. `GET /api/tasks?limit=0` now means
  unlimited, as `ticket list --limit 0` does.

- **TCK-0116 — parent tickets group a feature's implementation tickets.**
  `ticket task <ID> link add parent <FEATURE>` (or `task new --parent
  <FEATURE> <title>`) files a ticket under its feature; one parent per
  ticket, cycles refused, `list --parent <ID>` lists the children. The
  parent's status stays manual: moving children prints a note suggesting
  the parent's status (the most advanced open child; done when all are
  closed), and closing a parent with open children warns — exit code
  unchanged. Show, links and brief output gain the parent and children;
  the mirror gains a `parent:` frontmatter line. The board shows a
  parent chip on children and a progress line plus a mismatch badge on
  parents; toasts offer a one-click fix for the parent; the detail panel
  lists the parent and children with a "New child" action, and the board
  filters to one feature's children. Storage schema 10, markdown
  format 3.

- **TCK-0115 — inbox keyboard focus moves to the next question after an approve.**
  Approving a question further down the questions inbox sent the
  focus back to the top row instead of the one below it.

- **TCK-0114 — many open tabs no longer stall the web UI.**
  Each tab's live-update stream held one of the browser's 6 connections
  to the server, so about 6 open tabs stalled every page load. A hidden
  tab now lets go of its stream and catches up on the missed events when
  you come back to it. Switching projects no longer briefly flags
  "live updates paused" or opens a second, leaked stream.

- **TCK-0113 — the board filter finds tickets by number.**
  The find field (board and list) now matches a partial ticket number as
  well as title text: `91`, `#0091` and `TCK-009` all find TCK-0091
  (a bare `TCK` does not match every ticket). Same rule on the server's
  `GET /api/tasks?q=` for 3+ characters.

- **TCK-0112 — list view grouped by status, with a split-view peek.**
  A `Board | List` switch on the board page (remembered per project)
  shows the same tickets, filters and grouping as dense one-line rows
  under collapsible status headers, most active first (doing → idea), with
  done and canceled last and folded by default.
  `j`/`k` walk the rows, digits change status, and the peek opens beside
  the list instead of over it on wide screens. No drag in the list. UI
  only.

- **TCK-0109 / TCK-0110 / TCK-0111 — easier-to-read board: wider lanes,
  folding lanes, and a peek drawer.**
  Lanes cap at ~420px instead of 320px, so a wide screen no longer leaves
  a band empty when Closed is collapsed. The card kebab floats in the top-right corner
  (shown on hover, focus, the cursor card, and always on touch), so
  titles and footers use the card's full width. Long single-token titles
  now wrap and clamp with an ellipsis, and the full title shows as a tooltip. Any open
  lane folds into a rail from its header; the rail is still a drop target
  and the setting is remembered per project. A plain card click (or
  `Space`) opens the ticket in a right-hand peek drawer (`?peek=<ID>`)
  that follows `j`/`k`/`h`/`l` and closes on `Esc` or Back; `Open full
  page`, `Enter`, and ⌘/ctrl-click still reach the detail page. UI only.

- **TCK-0108 — board cards show time in status.**
  A card's age counted from creation, which says little about a `doing`
  card that has waited for weeks or a `done` card that closed yesterday.
  Tickets now record `status_changed_at`, set by every status change
  (creation, move, closed→closed, reopen) and by nothing else, and the
  card's age counts from it (tooltip: `Doing since … · created … ·
  updated …`). Mirrored as the `status_changed:` frontmatter line and
  covered by the revision, so a move pulled from another clone keeps the
  time it happened. Existing tickets are backfilled from `closed_at`, else
  `modified_at`. Storage schema 8; additive JSON; markdown output
  unchanged.

- **TCK-0107 — web UI timestamps in the viewer's local time.**
  Absolute stamps rendered as UTC: `absoluteStamp` sliced the wire string
  and appended `UTC` without parsing it, and several tooltips showed the
  raw ISO value. Every absolute stamp (card age, ticket created/modified,
  question date/answer/`revised`, comment thread ages) now renders as
  `YYYY-MM-DD HH:MM <zone>` in the browser's zone, and the inbox's
  past-a-week date is the local day. Display only: wire, storage, mirror
  and CLI stay UTC.

- **TCK-0106 — reopen a resolved question to change its decision.**
  Resolved questions were final: when the owner reversed a decision the
  agent had already acted on, the question log kept the old answer as the
  decision of record (seen on AF-0132 / q-000066). New
  `ticket task <ID> question reopen <qid>` (and the API's `…/reopen`, and a
  `Reopen` action on resolved chips in the Q&A panel) moves it back to
  `answered`, clears approvals, keeps the answer text until overwritten,
  and stamps `revised`, shown in the question heading, JSON, and UI. Then
  answer/approve again and resolve. Storage schema 7; additive JSON and
  markdown; new SSE kind `reopened`.

- **TCK-0104 — git worktrees resolve to the main checkout's project.**
  A linked worktree used to become its own project: walk-up found the
  committed `.ticket/config.toml` and opened an empty, gitignored
  per-worktree DB, so comments, questions and assets diverged, the web
  UI never saw them, and parallel worktrees collided on ids. Now the
  walk-up detects a linked worktree (reading `.git` + `commondir`, no
  `git` subprocess) and resolves to the main checkout's project — one
  database, one counter, mirror files written in the main checkout's
  working tree. A worktree config with a different shortcode stays its
  own project; submodules are unaffected; the walk never climbs past a
  worktree root. `TICKET_WORKTREE=local` restores per-worktree DBs;
  `project show --json` reports `resolved_from_worktree`, and a bypassed
  worktree DB that holds tickets gets a one-line stderr note.

- **TCK-0103 — a merged duplicate id is a conflict, never a silent pick.**
  Two branches can allocate the same id; git merges `KITE-0004-FromA/`
  and `KITE-0004-FromB/` cleanly, and `ticket sync` used to adopt one,
  print a stderr warning, and report exit 0 — the other ticket simply
  vanished. Now sync exits 2 with a conflict naming both directories and
  touches neither; mutations on that id warn (exit 2) without renaming or
  overwriting either; asset ops, purge and `--keep-file`/`--keep-db` on
  them refuse. The report prints the fix: `mv` one directory to the next
  free id, set its `id:` line, re-run `ticket sync`.

- **TCK-0102 — a fresh database no longer hijacks committed tickets.**
  The DB is gitignored, so a new git worktree (or fresh clone) started
  with an empty one beside the full `docs/tasks/`: the first `task new`
  got `KITE-0001` again and `git mv`ed `KITE-0001-Alpha/` to
  `KITE-0001-Delta/`. Now `task new` numbers above the highest ticket
  directory on disk and refuses (Conflict) rather than take over an
  existing `<ID>-*` directory, and while the DB is empty every command
  but `sync` prints a one-line stderr warning pointing at `ticket sync`
  to adopt them (nothing is adopted automatically).

- **TCK-0100 — shell & navigation UX pass.** The header mixed pill
  buttons with text links, said `Questions Q 2`, hid search behind ⌘K on
  desktop, and wrapped to three rows (~145px) on a phone; the theme
  button showed the current mode instead of what a click does; and a
  project served from outside the registry left the switcher blank. Now:
  Board · Themes · Questions are one tab style (links, one active view),
  the badge is just the count, `Search ⌘K` and `?` sit in the header,
  the theme is a System / Light / Dark choice (System follows the OS
  live), the phone header is one row with a menu, and the switcher
  always shows the served project. `/TCK/TCK-0091` now opens the ticket
  (the URL becomes `/TCK/t/TCK-0091`), and a 404 keeps the nav with a
  link back. The Questions inbox opens every open question expanded with
  a one-click Approve per suggestion, the ticket's status and theme on
  each row, and keys — `j`/`k`, `1`–`9` to pick, Enter to approve or
  open, `o` to open. The themes page puts the form beside the table,
  folds three color inputs into swatches + `Custom…`, gives a new theme
  the least-used color when none is picked, offers `Assign colors` for
  uncolored themes, and links each In use count to the filtered board.

- **TCK-0099 — detail page UX pass.** Edit and Copy brief sat below the
  document (forty lines down on a long spec), there was no way back up
  the hierarchy, and the comment surface spoke in coordinates. The page
  now leads with a `KITE / doing / KITE-0003` breadcrumb (Board stays
  highlighted), and the doc pane has one sticky toolbar at its top —
  Edit · Copy brief · threads, or Save · Revert · Done while editing —
  with `e` to edit. Gone: the "N lines" counter, the empty state's second
  Edit, the always-visible `Sync <hash>` (now a quiet Details disclosure).
  The sidebar is sticky, `similar` says "No similar tickets", and the
  chain line appears only for transitive chains. The source editor soft-
  wraps. Comments: selections snap to whole words, the 💬 marker no
  longer overlaps the next glyph and its tooltip is the comment's first
  line, the composer no longer prints the `L3-C6→L3-C21` range, the Comment button follows the theme, the popover says Resolve,
  one filter (open → + resolved → + removed) replaces "Show removed", and
  a Comments (n) tab lists every thread. Questions render `code` and
  **bold**, and each suggestion approves in one click. Comments stay
  author-blind (SPEC §4.2) — no author shown. Scroll sync: not built.

- **TCK-0098 — board UX pass.** At 1440px an empty `doing 0` lane took
  as much room as a full one, the closed tickets sat below the fold, ids
  wrapped (`TCK-` / `0067`) beside long theme chips, cards were buttons
  (no ⌘-click, no URL on hover), and `+ New` pushed the whole board
  down. Lanes now cap at ~320px and empty ones shrink to a narrow drop
  lane; done/canceled sit on the right behind a collapsible Closed rail
  (drop a card on the collapsed rail to close it). Cards are real links —
  plain click routes, ⌘/ctrl/middle-click open a tab, drags never
  navigate; bulk toggle moved to alt/⌥-click. The theme chip joined the
  badges in the footer (hidden when grouped by theme) and the age is
  always relative ("3w") with the stamps in the tooltip. The card menu
  gained Move to top/bottom, Set theme, Copy brief, and Delete (confirm +
  Undo). Filters are one toolbar row with an "N filters" count + Clear.
  Each open lane has a `+`, `c` opens the composer (in the cursor's
  lane), the composer is a popover that inherits the theme filter, and
  `h`/`l` move the cursor between columns. Theme swimlanes: deferred.

- **TCK-0101 — one visual system for the web UI.** Buttons came in four
  ad-hoc skins and copy mixed `metadata`/`close` with `Copy brief`/
  `Cancel`. `tokens.css` now defines the shared vocabulary once —
  `.tk-btn` + `primary`/`secondary`/`ghost`/`danger` (+ `sm`), three
  heading levels (`.tk-page-title` on a new `--tk-font-size-xl`,
  `.tk-section-label`, `.tk-field-label`) — and every screen uses it;
  destructive actions (theme delete, asset remove, comment remove) read
  red. All UI copy is sentence case (status names and slugs stay data).
  The doing amber no longer reads brown: a golden fill for dots/bands
  plus an AA text ink (`--tk-status-doing-ink`, 5.96:1 on the light
  surface). The dead `--tk-priority-*` tokens are gone.

- **TCK-0096 — no more "2026-08-27 ago".** The anchored-comment popover
  header (and the questions inbox's answer quote) appended " ago" to an
  age that switches to a bare date past a week (and to "just now" under a
  minute). A suffixed helper, `ageAgo`, now owns the suffix — "3d ago"
  for relative ages, the date and "just now" unsuffixed — and both call
  sites use it.

- **TCK-0094 — the command palette jumps by ticket id.** The palette
  advertised "a ticket ID" but `KITE-0003`, `kite-3`, `0003`, and `3` all
  matched nothing (FTS doesn't index ids). An id-shaped query now
  resolves the current project's ticket exactly via `GET /api/tasks/{id}`
  — even a one-digit number, below the search threshold — and shows it
  as the first row (title + status badge, closed tickets included);
  Enter jumps. An unknown id just adds no row.

- **TCK-0095 — search snippets highlight instead of printing «».** The
  command palette's jump rows (and the similar panel's FTS rows) printed
  the FTS5 snippet markers literally — `Exponential backoff for «sync»
  retries`. A shared splitter (`lib/snippet.ts` + `SnippetText`) now
  renders each hit as an accent-tinted `<mark>` from plain text nodes (no
  `{@html}`); the server's marker format, which the CLI's markdown output
  prints, is unchanged.

- **TCK-0093 — the blocked badge respects blocker status.** Board cards
  showed `⛓ blocked` for any blocked-by link, even when every blocker was
  done (TCK-0079, blocked by the closed TCK-0078, read as blocked). The
  badge now renders only while an Open blocker remains (the list row's
  `open_blockers`), its tooltip counting them; the detail sidebar dims
  and strikes satisfied (closed or deleted) blocker chips and dims the
  chain line once nothing open blocks.

- **TCK-0097 — board badges ride the list rows (no N+1).** Every board
  card used to fetch its full ticket (`GET /api/tasks/{id}`, description
  and spec included) just to read two badge inputs — 78 requests on a
  78-card board, with badges popping in late and SSE refetch storms
  scaling with card count. `GET /api/tasks` rows (and `ticket list
  --json`) now carry `open_questions`, `total_blockers`, and
  `open_blockers`, computed in the list query by two pre-grouped joins
  (perf `list` 19 ms on the 10k fixture, whose generator now also seeds
  blocked-by links); a board load is the two group fetches. Question,
  link, and task SSE events refetch the list windows.

- **TCK-0092 — the board shows the newest closed tickets.** The board's
  closed group used to show the 50 OLDEST closed tickets (the API list
  window was cut in `num` order, then sorted by `closed_at` client-side),
  so recent work vanished once a project passed 50 closes.
  `GET /api/tasks` now orders Closed-only status scopes by `closed_at`
  DESC (`num` DESC on ties) before the window is cut; open scopes and
  `ticket list` keep `num` order. The truncation hint's "narrow the
  filters" becomes a working `show K more` (widens the group's `limit`
  by 50, without blanking the columns while it loads), on both groups.

- **TCK-0090 — stacked detail page leads with content.** On narrow
  viewports (≤ 60rem) the detail page renders the ticket header and the
  description/spec BEFORE the sidebar (metadata, links, assets, similar,
  sync) — inverting TCK-0078's metadata-first stacked order, which
  buried the title/description below the fold. Desktop's two-column
  layout and the ≤ 45rem sticky Save bar are unchanged.

- **TCK-0088 — asset attachments, phase 3 (web).** The detail sidebar's
  assets panel: thumbnails (byte route) with a hand-rolled lightbox,
  upload via button / drag-and-drop / clipboard paste (the screenshot
  path), per-asset copy-markdown emitting the canonical relative
  reference, inline caption editing, and two-step removal. The markdown
  renderer rewrites `assets/<name>` image refs to the byte route —
  descriptions and specs now show their screenshots inline; dangling
  references warn instead of rendering broken images. SSE `asset` events
  converge CLI writes into open views. No new dependency; initial JS
  134.7 KB gzip against the 300 KB budget.

- **TCK-0087 — asset attachments, phase 2 (API, SSE, parity).**
  The REST twin: `GET/POST /api/tasks/{id}/assets` and
  `GET/PATCH/DELETE /api/tasks/{id}/assets/{aid}` — uploads are raw bytes
  (the 16 MiB body cap is the file cap; `?filename=`/`?caption=`), the
  byte route streams the mirror file after verifying it against the row's
  sha256, with `ETag` + 304 revalidation, `nosniff`, and the sniffed-mime
  inline allowlist (SVG always downloads). SSE grows the `asset` event:
  in-process ops announce `created|updated|deleted`, and a new per-ticket
  asset fingerprint (count + FNV mass) surfaces external CLI writes as
  id-less `changed` synthetics within one watcher tick. Parity harness
  extended: twin worlds carry identical asset tables, state rows, and
  byte-equal downloads. Parity caught a real phase-1 bug en route: every
  mirror regeneration swept asset `mirror_state` rows (the stale-dir
  derivation was depth-blind to `assets/` children) — fixed and pinned.

- **TCK-0086 — asset attachments, phase 1 (schema v6, CLI, sync).**
  `ticket task <ID> asset add|list|get|remove`: media files attach to
  tickets and live as committed mirror files under
  `<task_dir>/<ID>-<slug>/assets/` — file-authoritative: the DB row is
  metadata (magic-byte mime sniff, sanitized name, full sha256 anchor,
  caption), so a fresh clone + `ticket sync` rebuilds every row by hashing
  the files. The reconcile joins the sync engine: orphan files adopt
  (healing `asset add`'s file-before-row kill window — kill-point row 7),
  hand-replaced bytes import with filename/caption preserved (the file
  wins), a missing file is a conflict with restore-from-git hints — never
  fabricated. `task show` gains an additive `## Assets` section
  (asset-free output is byte-identical; `MD_FMT_VERSION` stays 2),
  `asset get -o` verifies bytes against the row sha before writing, and
  `search --scope assets` indexes filename + caption. Per-file cap 16 MiB
  (equals the server body cap); SVG is stored octet-stream (never
  inline-eligible).

- **TCK-0084 — similar panel: one-click `+ related`, visible cosine.**
  The two descoped details from the TCK-0082 follow-up: an unlinked
  suggestion now carries a `+ related` button — one click POSTs the link
  and the refetch flips the row into its `already related` marked state
  (server errors surface inline; marked rows carry no button) — and
  embeddings rows show the numeric cosine (`0.81`) beside the score bar,
  which alone read too much like task progress. UI-only.

- **TCK-0083 — sidebar metadata: release snap-back, honest empty states.**
  The release input stops gaslighting: typing an unparseable value
  ("abc") used to PATCH nothing while the field kept showing the typo as
  if saved — now the field snaps back to the wire value, and the
  placeholder matches the theme select (`— none —`). The relations lists
  drop their zero-information `none` lines (the TCK-0052 zero-chip
  precedent): empty groups render nothing, an all-empty panel invites
  ("no links yet — + add to link this ticket…"), and the blocked-by
  transitive chain line still renders even when no direct chips exist.
  UI-only.

- **TCK-0082 — similar panel: already-linked marking, row count.** The
  similar panel now knows what you've linked: a suggestion that already
  sits in any link list dims and carries an `already related` /
  `already blocks` / `already blocked-by` marker instead of silently
  duplicating the relations lists (the reviewed ticket's 5/5 duplicate
  suggestions were the motivating screenshot). Marked rows stay
  navigable — the marker adds information, it doesn't take the row away.
  The heading counts the visible rows (`similar · N`, the relations
  heading idiom). UI-only.

- **TCK-0081 — detail sidebar relations: navigable chips, folded lists,
  hardened remove.** Relation chips are real buttons now — one click opens
  the target ticket (the similar-row contract; the full `id · title` rides
  the tooltip) — wearing a status-colored dot from the panel's lazily
  resolved tickets. Lists longer than five chips fold behind a
  `show all N` / `show less` toggle (default collapsed on every mount, so
  a 17-chip related wall no longer pushes the rest of the sidebar — and,
  on phones, the whole ticket body — off-screen; the heading count keeps
  reporting the full length). The remove `×` grows to a ~24px touch target
  with a per-id accessible name, and `+ add` flips to `close` with
  `aria-expanded` while the picker is open. UI-only.

- **TCK-0080 — per-status board ordering; priority and version-sort
  features removed (q-000017…q-000021).** Ordering becomes a property of
  the COLUMN, not the ticket: each open status carries its own order
  (`card_rank`, a fixed-width lexicographic key the SPA drags against —
  schema v5, backfilled from `num` so existing boards keep their order),
  moving a ticket appends it to the target column's bottom, a positioned
  drop takes a midpoint between cards, and closed columns carry no rank
  at all (they order by `closed_at` desc). The board's drop position is
  now meaningful — drag between cards to place one; the kebab/touch move
  still appends; the CLI gets no rank surface (board-only, q-000020).
  Ordering is mirrored in a new project-level `docs/tasks/_board.md`
  (hand-editable, imported when the DB order has not moved; regenerates
  otherwise — a pure projection, so it can never fail a concurrent
  mutation), which means restoring a project from markdown alone
  restores column order. Rank writes bump `modified_at` but never the
  revision (no mirror churn, no re-embeds); the SSE watcher announces
  rank-only drags through a new board-order `gap` frame. REMOVED: the
  `priority` field end to end (CLI `task <ID> priority`, `--priority`,
  `list --sort priority`, the API field + `?priority=`, the mirror
  frontmatter line, the board sort toggle, the card chip, the composer/
  detail selects — set values are discarded; the schema column is
  orphaned at `none` because append-only rules forbid destructive DDL)
  and the board's release grouping lens (theme stays). The board's
  `created|priority` sort toggle is gone with the thing it sorted.
  MD_FMT_VERSION → 2 (render segment removed, revisions re-pinned).


- **TCK-0078 — mobile-friendly web UI (touch, viewport, responsive pass).**
  The board is touch-navigable again: cards no longer claim touch
  gestures (`touch-action` released; the drag arms only for mouse
  pointers — the kebab Move-to… is the sanctioned touch move path),
  lanes scroll-snap with a right-edge fade on coarse pointers, and the
  board drops its fixed `100vh` workspace under a phone-width viewport.
  The shell wraps at 360px so nav and the theme toggle never clip; the
  command palette and `?` help gain header buttons on coarse-pointer
  devices only (q-000016 — desktop chrome unchanged); tap targets get a
  ~36px coarse-pointer floor; `dvh` and safe-area insets replace lying
  `vh` and bare-edge math on the fixed layers; the stacked detail page
  leads with metadata and pins the editor's action bar in view; the
  questions inbox wraps its row title; the themes table gains an
  overflow guard. Verified by a new Playwright mobile project (iPhone
  emulation against a hermetic fixture) added to the existing desktop
  suite. SPA-only by ruling q-000013 — real-device serve access is
  TCK-0079.

- **TCK-0077 — rename a ticket from the web UI.** The detail page's
  title gains a pencil button (and click-the-title): a single-line
  editor with the composer's keyboard contract — Enter saves, Escape
  cancels, blur saves — PATCHing `title` through the shared merge-patch
  path, so validation, the revision bump, the mirror regen, and the
  SSE-driven board-card refresh are all the existing CLI semantics. No
  inline editing on board cards (selection/DnD/keyboard own that
  surface); the ruling (q-000011/12) scoped it to the detail page.
  SPA-only; SPEC §7 + changelog updated.

- **TCK-0076 — copy a ticket's identity for an agent prompt in one
  click.** The detail page's ticket id (inert text since the D1 header
  landed) is now a click-to-copy control: the clipboard gets the
  one-line `<ID> — <title>` agent-prompt header, and a denied clipboard
  falls back to a toast carrying the same bytes (Board's copyId
  contract). Copy brief stays the whole-briefing option — the ruling
  (q-000009/10) deliberately kept the surface to the id line. SPA-only;
  no wire change; SPEC §7 + changelog updated.

- **TCK-0073 — the board no longer misses a CLI move that rides on the
  heels of a drag.** The SSE watcher detects cross-process writes by
  diffing `id → revision`, and the revision is a content hash — so a
  status round trip completed inside one 250 ms watcher window (a board
  drag todo→backlog, then a CLI `task <ID> move` back before the next
  tick) returned the row to its byte-identical baselined revision: the
  reconcile ran, saw "no change", and never announced. Connected boards
  kept showing the card in the dragged-to column until the next
  unrelated write — the exact shape of the TCK-0059 board e2e's flaky
  move-back tail. The watcher now treats a `data_version` bump with no
  nameable delta (ticket, child, theme, or link) as an unattributed
  commit and announces the existing `gap` frame (with a `reason`), whose
  client remedy — refetch everything visible — was already wired. No
  schema, CLI-tree, or SPA changes; SPEC §7 wording + changelog updated.

- **TCK-0074 — `similar` de-saturated: template-heading chunks flushed from
  the index, weak scores floored.** `ticket similar` (and the detail panel)
  tied nearly everything at cosine 1.0 because the chunker emitted template
  headings (`## Goal`, `## Tests`, `## Scope`, `## Acceptance` …) as
  standalone chunks — byte-identical text across dozens of tickets means
  byte-identical vectors and mutual cosine 1.0, so max-over-chunk-pairs
  scoring ranked by ticket NUMBER, not meaning. Three fixes, one upgrade
  step: (1) the chunker now glues each ATX heading to its section's first
  body paragraph and drops heading-only sections — bare headings never embed
  alone again; (2) index staleness now keys on a pipeline identity (model
  sha + chunk-rules version), so existing indexes re-embed themselves on the
  next plain build — **run `ticket index build` once per project after
  upgrading** (no `--force` needed; no schema change); (3) candidates
  scoring below a 0.35 cosine floor are dropped before ranking (CLI + API,
  one shared constant; `total` counts post-floor rows; the scoreless FTS
  fallback is unchanged). Floor calibrated on the TCK corpus (real neighbors
  0.50–0.58, unrelated pairs well below 0.3); it is one constant — revisit
  if another project's panel over-filters.

- **TCK-0069 — Bits UI adopted as the SPA primitive layer.** The
  interaction primitives (modals, menus, popovers) were hand-rolled and
  their weakest surfaces had no focus management at all. `bits-ui`
  (headless, Svelte 5 runes — the measured winner of
  `research/reports/svelte-ui-fit.md`; no Tailwind, tokens.css stays
  canonical) enters pinned at 2.18.1 with a four-primitive subset:
  ShortcutHelp and the Themes edit modal are `Dialog`s, the Themes
  delete confirmation an `AlertDialog` — all three gain real focus
  trap/restore and Escape handling they never had; the card kebab menu
  is a `DropdownMenu` (portal/fixed placement keeps the TCK-0045
  anti-clipping guarantee, while scroll-close, focus-follows and the
  synchronous horizontal flip stay hand-rolled — bits' open-autofocus
  races the board re-render and its flip is async); the comment
  composer and thread panels are `Popover`s over a customAnchor virtual
  element, preserving the F4 non-modal contract (source pane stays
  editable, outside presses can't eat a draft). Escape from any swapped
  surface preventDefaults at the document level, so the TCK-0048
  detail-Esc ladder still routes home. Every `data-testid` and the
  `{#if open}` render shape survived — vitest 320/320 and Playwright
  green with zero loosened assertions. Initial JS: 130.6 KB gzip,
  +37.4 KB over the hand-rolled build, 43% of the 300 KB gate
  (research projected +72.8 KB for the full primitive set). Deferred as
  only-when-touched: native selects, title tooltips, remaining
  `confirm()` guards, RelationsPanel Combobox; toasts stay the
  hand-rolled aria-live stack.

- **TCK-0064 — per-task agent briefing: `ticket task <ID> brief`.** Handing
  an agent context on a ticket meant stitching together `show`, `desc get`,
  `spec get`, `question list`, `links`, and `comment list` by hand. One
  read-only command now compiles the whole picture into one paste-ready
  markdown prompt: header + meta (theme/release/status, created/modified,
  revision, and the ticket's mirror dir via the sync engine's `<ID>-<slug>`
  logic), full description (`(no description)` when empty), full spec, open
  questions and answered questions (each a `question_block` verbatim — the
  `> **Answer**` quote rides inside), resolved questions collapsed to an
  id line, the three link kinds inline (empty kinds omitted), OPEN comments
  (`comment_block` verbatim — unaddressed feedback is context, closed
  feedback is noise), and the fixed four-line report-back footer
  (`move doing` / `question add` + `question resolve` / `spec append` /
  `move done`). Every optional section is omitted entirely when empty; no
  acceptance-criteria reference (that is TCK-0065's field). The renderer is
  a pure function over injected data — no clock, no env, no absolute paths
  — and the format is a NEW frozen surface: goldens brief-full.md /
  brief-minimal.md pin it byte-for-byte with MD_FMT_VERSION staying `1`
  (the additive-marker pattern). Deleted tickets refuse with the shared
  NotFound envelope (`require_live`). `GET /api/tasks/{id}/brief` serves
  the identical bytes through the same core (`data = {id, revision,
  brief}`), and the SPA detail page grows a Copy brief button (disabled
  until the brief lands) that puts the exact markdown on the clipboard
  with a `briefing copied` toast. Contract surfaces moved in the same
  diff: both help doc-comment command lists, the SKILL.md fence, SPEC §6
  tree line + §7 sentence, CHANGELOG (SPEC 0.4.3).

- **TCK-0060 — a similar-tickets panel on the detail page.** Related work
  was undiscoverable before creating a duplicate: nothing on the detail
  page pointed at it, and the `/api/tasks/{id}/similar` route answered 501
  in every default build (the deliberate TCK-0029 contract). The route now
  serves the panel in EVERY build: embeddings builds answer the cosine
  core (`data.engine: "embeddings"` — rows gain the CLI's `Shares` cell so
  the panel never issues per-row `task show` calls), and the no-index /
  no-model / no-chunks error class falls back to a new
  `search::similar_fts_with` core (`data.engine: "fts"`) that ranks other
  live tickets by title-word overlap with the target's own title
  (title-boosted bm25, self excluded, 5-row default window, `?limit=`
  honored, deliberately scoreless — bm25 magnitudes never render beside
  cosines). 404 (unknown/deleted id) never falls back; the stale-index 409
  `ok:true` shape is unchanged, and the panel renders its rows with a
  `⚠ ticket index build` hint instead of hiding. The SPA grows
  `SimilarPanel` in the detail sidebar (between links and the sync
  disclosure) on the shared query cache under
  `/api/tasks/<id>/similar` — every existing invalidation sweep refreshes
  it for free — with rows as `id · title` plus a score bar (embeddings) or
  the title snippet (FTS), palette-style click navigation, the TCK-0052
  invitation on empty, and no panel at all on errors. Contract change
  human-approved via q-000005: the byte-pinned 501 test is rewritten
  (default builds answer 200 + `engine:"fts"`); the CLI `similar` command
  stays embeddings-gated and hidden from default help, unchanged. SPEC §7
  line rides in the same diff (0.4.2).
- **TCK-0058 — the board multi-selects, and bulk actions ride one bar.**
  The board's only selection was the single j/k cursor (audit F12;
  SYNTHESIS J7): triage past a screenful meant repeating j + digit per
  card, and moving a handful of tickets meant walking each one. `x` now
  toggles the cursor card into a bulk selection set (adding advances the
  cursor — x x x sweeps a column), shift-j/k extend the set across the
  walk (an anchor pins the run's start; a plain j/k ends the run),
  shift-click selects a range and ctrl/⌘-click toggles from the pointer
  (modifier clicks never open the card; plain clicks still do), and
  Escape clears the set before the cursor. The set prunes through the
  cursor-prune effect, so filter changes AND group collapses (TCK-0059)
  drop buried members and the anchor alike. With members picked, the
  digits 1..6 apply a status to EVERY selected card, and a fixed
  bottom-left bulk bar (above one pick only, `role="toolbar"`, count
  aria-live) exposes one-shot selects for status, priority, theme
  (clearable), and release (clearable) plus a clear button — all plain
  per-card merge-patch PATCHes through a new silent `patchTicket` core
  that `moveTicket` now wraps (same seq guard, optimistic override,
  authoritative merge, 409 conflict panel). The bulk loop walks the
  selection in render order (groups included), stops at the first
  rejection keeping the unprocessed tail selected, counts a 409 as
  updated, and finishes with one summary toast ("moved 12 → doing")
  whose single batched Undo replays the captured from-values in order;
  while running the bar shows "N / M…" with controls disabled. Card
  members wear a `.picked` tint distinct from the cursor's `.selected`
  ring; the help sheet documents the new keys. No new endpoint, no
  delete. vitest: the pure selection state machine (toggle/range/prune),
  PATCH ordering, stop-on-first-error with the tail kept, batched Undo
  replay, summary toasts, 409-doesn't-stop, x/shift/Escape/digit
  interactions, filter and group-collapse pruning, modifier clicks;
  e2e: x-sweep bulk move to doing with count updates, the Escape
  contract, and the help-sheet rows.
- **TCK-0055 — the ⌘K palette acts, not just navigates.** The palette's
  five hardcoded nav rows were the whole story; the SPA never called
  /api/search beyond titles, and every board view change meant walking
  to the board first. A command registry (`paletteCommands.svelte.ts`)
  now feeds the palette one typed list — the legacy nav rows re-homed
  verbatim, plus "switch project → <code>" per registry project,
  "toggle dark mode" (theme state lifted out of ThemeToggle so the
  header button and the command drive one switch), "copy link to this
  ticket" on detail, and board-scoped "clear filters", "sort
  priority|created", and one "theme filter: <slug>" per cached theme
  row (the switcher's and board's own query cache entries, so no extra
  fetches and no dead commands; board rows list only on the board).
  Board commands ride a new queue channel (`boardCommands.svelte.ts`,
  the new-ticket singleton generalized) that the board drains through
  the same functions its controls call — URL sync, localStorage, and
  fetch keys can't drift from the pointer path — with a `selectedId`
  mirror banked for v1.5's selection commands. A title miss at the
  server's 3-char threshold now falls back to a full-text
  `scope=all` pass (closes the title-only-search gap, audit J9): body
  hits jump too, labelled "body match". The input is a proper ARIA
  combobox (`aria-controls`/`aria-activedescendant` onto keyed option
  rows). vitest: registry contents + scope gating + theme-row
  generation, channel drain semantics and unmounted-issue consumption,
  set-filter/sort/clear URL contracts, fallback search-call matrix;
  e2e: ⌘K/ctrl+k open, palette-applied clear/sort against a seeded
  ?theme= URL, help sheet, and a body-only word jumping to its ticket.
- **TCK-0059 — the board groups by theme or release, and cards wear their
  age.** The kanban's only lens was the six status columns — reading a
  theme's spread or a release's slippage meant eyeballing card chips
  column by column — and nothing on a card face said how stale a ticket
  was. A grouping toggle now sits beside sort (`?group=theme|release`,
  absence IS the default — a per-session, URL-only lens, deliberately no
  localStorage, and like sort it never touches the fetch keys) and
  partitions each column's body IN PLACE: Linear's in-column sections,
  not a swimlane matrix, so the drag idiom, column counts, truncation
  hints, and the closed group all keep working untouched. Sections render
  non-empty groups only, under a small header — theme groups as a color
  dot plus the registry display name (rename-safe), release groups as
  `R#`, the ungrouped tail always last as "no theme"/"no release" — each
  with a count and a chevron; collapsing a group is keyed by group across
  ALL columns at once, and the j/k cursor walks the groups in render
  order, pruning when its card hides. The model pins the invariant
  flat list === concat(groups) with the per-column sort preserved inside
  each group. Every card also gains a muted relative age ("3d" — the
  questions inbox's m/h/d rule, date-only past a week) with the absolute
  timestamp on the tooltip (house rule). vitest: partition ordering
  (alphabetical / descending / ungrouped-last), flat===concat, override
  carry-through, URL round-trip/leniency/omission, leak-free cache keys,
  collapse + cursor prune, age wiring; e2e: deep-link grouping with
  header counts, the URL contract across reload, and a drag that lands
  in the right section under grouping.
- **TCK-0061 — anchored comments gain reading-view presence.** The app's
  most differentiated feature rendered as a faint inline highlight plus a
  ~10px superscript bubble and appeared in no list surface (audit F8) —
  threads were effectively undiscoverable at body sizes. Every block
  hosting an anchored comment now carries a soft persistent gutter band
  (an inset 3px box-shadow — zero layout shift, unlike a border-left),
  drawn in a new `--tk-comment` token that aliases `--tk-status-doing` in
  both theme blocks so a future retheme is a one-line change; drifted rows
  never band (ADR 0001 §4: marker only), removed rows never band (struck),
  and the band suspends with every other overlay while the editor pane is
  locked. The comment bubble keeps its visual size but grows a ~24px
  pointer target via an `::after` hit area (no line-box shift). The read
  view's footer gains a per-pane chipbtn — "2 threads" — counting the
  active pane's open threads by the same rules the header fact uses
  (drifted open rows count, removed excluded, show-removed respected,
  closed excluded) and jumping on click through CommentableDoc's new
  exported `openThreadFor`: scroll the anchor to center, open that
  thread's popover, and lift its band + marks to full-strength while the
  popover is up (explicit class toggling — no `:has()`, which jsdom lacks).
  Closing every open thread removes the chip (the TCK-0052 not-rendered
  rule); the band persists for closed threads, dimmed only. Scope note:
  the edit-session footer is excluded — its preview is locked while the
  pane is dirty, so its chip is a follow-up. vitest: threadOrder/
  firstThread ordering and open/drifted/removed counting, band
  dedupe/drifted/removed/locked pins, openThreadFor + emphasis, chip
  zero/one/two-thread rendering and the jump; e2e: band + inset-shadow
  assertion, chip count → jump → close-both → chip-gone, and the drifted
  host counting without banding.
- **TCK-0051 — the board's sort joins the URL.** The audit report behind
  this ticket was half stale — theme/release/find URL sync shipped with
  TCK-0024 — so the residual gap was `sort`: column ordering lived only in
  localStorage, invisible to reloads and shares. The sort select now
  serializes as `?sort=created` (the priority default stays absent —
  absence IS the default, so a bare `/<code>` remains canonical), the seed
  order is URL > localStorage > default, and "clear filters" deliberately
  keeps the sort (a view preference with its own control, not a filter).
  Parsing stays lenient with no rewrite on mount (`?sort=bogus` mounts on
  the default; `?release=abc` on all releases), and updates keep riding
  direct `history.replaceState` — the router stays path-only on purpose,
  since a `router.replace()` round-trip would remount the board per
  keystroke via App's `{#key route}`. Sort never touches the fetch key
  (`boardListQuery` picks its wire fields explicitly). vitest: sort
  round-trip/leniency/omission pins, deep-link first-fetch ordering,
  select↔URL sync with localStorage, clear-preserves-sort, invalid-param
  mount; e2e: filter-survives-reload, a `?theme=web-ui` deep link
  filtering on first paint, and URL assertions in the sort flow.
- **TCK-0054 — Web UI nit sweep: questions rows, relative times, release
  labels, find placeholder.** Four audit items, one pass. The questions
  inbox row toggles from anywhere on its header (the ~14px arrow was the
  only hit target) — links and buttons keep their own semantics, the arrow
  gains an `aria-label`, and keyboard a11y stays with the button. The Detail
  Questions tab's three absolute timestamps (`2026-08-27 10:49`) become
  relative ages with the absolute riding the tooltip, the house rule; the
  now-unused `shortDateTime` helper is gone. Releases read the way humans
  say them — "R3" on the board's filter options and filtered-empty chip,
  and the Detail sidebar / composer inputs take `3` or `R3` alike via a new
  shared `formatRelease`/`parseRelease` twin (wire format untouched; empty
  clears the release, a parse miss leaves it unchanged). The board's find
  placeholder is
  human again — "Filter titles…" with a `kbd` `/` hint while the field is
  empty (the shortcut was always real); the 3+-chars-server-side rule
  moved into the tooltip. vitest: new release twin pins, board
  option/placeholder/hint/shortcut tests, inbox row-toggle matrix, and a
  Questions-tab relative-age test with clock-relative fixtures.
- **TCK-0053 — the project switcher's counts go live.** Creating a ticket
  left the switcher stale ("KITE · 15" over a board showing 16, audit F9):
  the SSE invalidation map covered every project-scoped query but not the
  registry/server-wide ones feeding ProjectSwitcher. `created`/`deleted`/
  `restored` task events now also invalidate `/api/projects` and
  `/api/health` (both carry the per-project ticket totals), while `updated`
  stays out — `/api/projects` opens every registered project's DB to count,
  so drags and status moves, which never change a total, don't pay for it.
  vitest: three feed invalidation tests (created sweeps + health, updated
  doesn't, deleted/restored sweep); e2e: the board composer test asserts
  the switcher bumps 5 → 6 with no reload inside the SSE budget.
- **TCK-0052 — empty-state invitations for fresh tickets.** A brand-new
  ticket's detail page was three dead ends at once (audit F5): an empty
  bordered box reading "0 lines", a facts line counting zeros ("0 open
  comments 0 open questions"), and a Questions (0) tab. The empty pane now
  invites — "no description yet — what does done look like?" with an Edit
  button and the CLI twin carrying the real id (`ticket task <ID> desc set`;
  the spec pane swaps both the noun and the subcommand) — the Board/Questions
  empty-state idiom, taught where the work lands. Zero-count meta chips don't
  render at all (the Board zero-column precedent — never display:none), and
  the Questions tab softens to a bare label, the ` (N)` suffix riding only
  when there are open questions (deep links still land on the activatable
  tab). Whitespace-only canonical content counts as empty, and restored
  crash-guard drafts are unaffected (a dirty pane forces the editor open
  before an invitation could hide it). vitest: four detail empty-state tests;
  e2e: the comment lifecycle asserts chip absence at zero, a fresh EDT-0003
  detail test round-trips out of the invitation, and the board composer test
  checks the title-only ticket's invitation.
- **TCK-0041 follow-up — the embeddings leg compiles and runs again.** The
  `priority` field (TCK-0041) never reached the embeddings-gated tests
  (`similar.rs`, `embed.rs`, `embed/similar.rs` fixtures) because those
  files don't compile in the default suite; `cargo test --features
  embeddings` has been red since. Fixtures now build with
  `Priority::None_`, and the only clippy offense on that leg
  (`manual_is_multiple_of` in `decode_vec`, a newer lint) is applied.
- **TCK-0048 — esc (detail) actually goes back to the board.** The `?`
  sheet advertised "esc (detail) — back to the board", but Detail's only
  window-level handler was ⌘S and Escape merely blurred the editor
  textarea (audit F1) — keyboard users had to reach for the pointer or
  browser back. The Escape leg now rides the existing `onWindowKeydown`:
  clean Esc routes `router.go("/<code>")` (the nav buttons' path, so the
  dirty leave guard — confirm to leave, draft kept — applies unchanged),
  Esc in the source textarea still blurs first with the second Esc
  navigating, and Esc defers when a save is in flight, when the palette or
  help sheet is open (they close themselves), when focus sits in a typing
  target, or when a detail-local floating surface (relations picker,
  comment thread, comment composer) is open — v1 keeps those surfaces' own
  Esc ownership, and the whole feature stays inside the one function so
  TCK-0069 (Bits UI) can rewrap it wholesale. vitest: five new detail
  tests (clean/dirty-dismiss/dirty-accept/overlay-deferral/blur-then-nav);
  e2e: two editor tests (the dirty-guarded route home; picker deferral).
- **TCK-0050 — priority chip tooltip + test coverage.** The board's
  token-colored priority word chip itself shipped with TCK-0041 — audit F3's
  "the card face carries no priority signal" was stale on that point — so the
  residual scope was discoverability and coverage, not a new marker: the chip
  now carries the house native `title` tooltip naming the level
  (`priority: urgent`, same pattern as the question/blocked badges and
  ThemeChip; the visible word stays the accessible name), vitest gains its
  first priority-chip coverage (a set priority renders the titled chip,
  `none` renders nothing), and the two TCK-0041 board e2e chip assertions
  extend with the tooltip. No styling or markup changes beyond the attribute.
- **TCK-0049 — the new-ticket composer submits on Enter.** The placeholder
  promised "Enter to create", but submission rode only on implicit form
  submission via the `type=submit` button — a path real keyboard flows (and
  the automated ones, audit F2) never reliably trigger, so Enter in the
  focused, filled title field did nothing. The title input now handles its
  own keydown: Enter preventDefaults (suppressing the implicit submission,
  so the server sees exactly one POST) and calls `submit()` — the existing
  busy guard collapses a double-Enter into one creation and a failed POST
  still surfaces `composer-error` with a working retry — while Escape keeps
  cancelling. IME confirm-Enter is ignored (`isComposing`/keyCode 229, the
  same guard RelationsPanel's picker uses). vitest: a new composer suite
  (6 tests: submit/trim/empty/busy/fail-retry/Escape/IME); e2e: 3 board
  composer tests on the hermetic server (Enter creates one card, Escape
  creates nothing, empty Enter stays open).
- **TCK-0045 — card ⋮ menu escapes the column scroller.** The menu was
  `position: absolute` anchored to the kebab's wrap, which as a flex child
  stretches to the card's height — so the menu dropped just below the card
  into TWO clipping scroll containers (`.open-grid .body`'s `overflow-y:
  auto` and the lane grid's `overflow-x: auto`, which clips vertically by
  computed side-effect). On the last card of a column the "Move to…" page
  showed only ~3 of 7 rows (measured live: 76px of 164px visible), and
  focusing the first item auto-scrolled the column (scrollTop 0→79 — the
  whole column jumped). Fixed the TCK-0039 way, no portal/dependency: the
  menu anchors INLINE-fixed from the kebab's viewport rect (verified: no
  transform/filter ancestor exists), flips above when below would overflow
  the viewport, focuses its first item with `preventScroll`, and closes on
  any scroll (capture listener) so it never floats over the wrong card.
  1 e2e regression with both legs (fully-visible/no-jump/scroll-close at
  1280×720 + flip-above at 1280×400).
- **TCK-0042 — approving a suggestion is select…submit.** Both answering
  surfaces (the Questions inbox and Detail's Questions tab) committed an
  approve on a single click — the only question action without a guard
  (Answer is typed + button, overwrite and Resolve carry confirms), and
  the one whose mis-click silently steers the agent. Suggestion rows are
  now radios (`role="radiogroup"`/`aria-checked`, arrows move the
  selection), one Approve button per question disabled until a selection;
  picking is reversible and commits nothing. The submit keeps the
  `question-approve`/`inbox-approve` testids; multi-approve on answered
  questions and the re-approve guard behave as before. vitest: both
  surfaces' flows updated + a bare-pick-never-POSTs regression each; e2e:
  THE LOOP and guard tests moved to select+submit + a new inbox mis-click
  test (pick alone leaves the question open server-side).
- **TCK-0046 — toolchain floor is current stable.** The 1.85 MSRV floor
  is retired: `rust-version` now tracks the dev toolchain (1.95) — no
  back-compat promise below it, and dependency pins no longer respect
  1.85. The CI "MSRV 1.85" job and the embeddings msrv-check leg are
  gone; cargo-dist's `rust-toolchain-version` follows the floor.
  fastembed stays `=5.7.0` as the re-probed known-good — the ort 1.88
  blocker is gone, so the bump is unblocked (ADR-0002 amended; still
  gated on re-running the determinism probes).
- **TCK-0043 — dark-mode control readability.** Form controls don't
  inherit the page `color` (UA default is a fixed black), so every
  component rule that set a background without a `color:` read as
  dark-on-dark in dark mode — the edit footer (Revert/Save/Done, the
  report), card ⋮ menu items, board filters, the command-palette input,
  the Questions composer, the relations picker, and more; light mode was
  unaffected, which is why it slipped through. Fixed at the token layer
  per the "components never branch on theme" contract: a base rule
  (`button, input, select, textarea { color: inherit }`) closes the whole
  class for both themes (scoped rules keep winning by specificity — the
  same pattern `.toast button`/`.cycle button` already used per-site),
  `color-scheme: light`/`dark` makes UA-drawn internals (native select
  dropdowns, scrollbars) follow the theme, and a new `--tk-on-accent`
  pair (#fff light / inverted #12161c dark) replaces the hardcoded
  `color: #fff` on accent buttons, which read ~2.9:1 (below AA) on the
  darkened dark-theme accent. ProjectSwitcher's select also gains a
  surface background (it had neither color nor background — a light UA
  island in dark mode). 4 new vitest tokens-contract tests + 1 e2e
  (computed styles in dark mode); the ⋮ menu clipping inside cards is
  TCK-0045 and stays out of scope.
- **TCK-0040 — mirror EOF whitespace.** An empty description made
  `ticket.md` end on the `# Description` heading's separator blank line,
  so staging a fresh mirror tripped `git diff --check` ("new blank line
  at EOF") — first seen in Brawler, then in this repo's own TCK-0045.
  The renderer now ends such files at the heading plus the single
  terminating newline (`spec.md` was already clean: an empty spec is the
  0-byte form; `questions.md`'s trailing block newline was already
  single). Values-only churn, no schema/hash/revision change; pre-fix
  files import unchanged (both shapes parse to the same stored
  description) and affected mirrors heal on their next regeneration.
  New `mirror_eof` integration suite (4 tests) runs the
  `git diff --check` equivalent — one terminating newline, no blank line
  at EOF, no trailing whitespace — across representative ticket, spec
  and questions mirrors, including the legacy-form round-trip.
- **TCK-0041 — task priority.** One importance axis on every ticket:
  `urgent|high|medium|low|none` (schema v4, one appended column with a
  CHECK), flowing the whole existing field path — store (create/patch/
  list filter + `--sort priority` with urgent-first/none-last/num-ties
  SQL), CLI (`task new --priority`, a dedicated `task <ID> priority
  <level>` symmetric with `move`, the `update` patch field), mirror
  frontmatter (`priority:` after `release:`, always the word; files
  predating the field import as `none`, never a conflict), API (POST/
  PATCH via the shared parser, `?priority=` list filter) and SPA (card
  word-chip in four new priority tokens, detail sidebar select, board
  sort created↔priority toggle defaulting to priority and persisted per
  project, composer select). The revision hash's metadata stream gained
  the priority slot — an importable field must be revision-covered — so
  stored revisions change once on each ticket's next write (self-heal,
  TCK-0005 pattern); render goldens re-pinned for the new values
  (MD_FMT_VERSION stays 1: additive shape, values-only churn). 701 Rust
  tests (11 new priority integration tests), 207 SPA units (4 new sort
  tests), 43 e2e (2 new: board ordering/toggle/persist + detail
  PATCH/chip), clippy clean, bundle 88.5 KB gzip / 300 KB budget.
- **TCK-0031 — v1 hardening.** The closing pass: crash-recovery proofs
  (six kill-point rows — DB-commit/mirror-write, mirror-write/state,
  counter/insert, txn begin/commit with a real foreign-process crasher,
  temp-write/rename, lost+found ordering — every one heals to a clean
  `ticket sync` with zero data loss), a POSIX e2e walk of the whole
  concept (CLI + spawned-server human side + pty conflict-picker leg),
  a deterministic 2×10⁶-iteration parser fuzz harness (plus ready
  cargo-fuzz targets), and CI-enforced perf budgets on a generated
  10k-ticket fixture — which flushed out and fixed three real defects:
  an O(n²) mirror_state locator, an O(hits²) search grouping loop, and a
  missing `tickets.num` index (append-only schema v3); clean-audit sync
  went 229 s → ~4.5 s. Folded the banked list: atomic config write on
  init, server-side reconcile fingerprints so external theme/link writes
  now reach connected views (the GATE-3 staleness finding — zero SPA
  changes), the W1 early-signal race verified closed, and corrupt
  NaN/Inf vectors can no longer win `similar`. Docs: build.md
  (choreography + the stale-index redeploy seam), README v1 status, and
  a plan-only `cargo dist` CI leg (no publishing, Q-031). 690 Rust
  (default) + 720 (feature-on) + 203 vitest + 39 Playwright + 6 perf
  tests. **All 31 tickets done — v1 feature-complete.**
- **TCK-0030 — `ticket similar`.** The similarity query over TCK-0029's
  index (optional `embeddings` feature): `ticket similar <ID> [--limit]`
  scores every other live ticket as the max cosine between chunk vectors
  (the target's indexed vectors, defensive norms at query time — no
  schema change) and prints a ranked table with a unicode score bar and
  shared-theme/release markers; `--json` returns
  `{rows, stale, shown, total}` rows; a stale index warns (verbatim line,
  exit 2) but still returns results. Guardrails: self-exclusion, deleted
  candidates structurally filtered at query time (chunks of tickets
  deleted after the last build cannot score), actionable
  `ticket index build` remedy when the index is empty/model missing.
  API twin `GET /api/tasks/:id/similar?limit=` (501 + hint when built
  without the feature). Hidden from default help (exactly one stub line
  removed; the ticket's acceptance mandates it). 675 Rust (default) + 704
  (feature-on) + 203 vitest + 39 Playwright tests.
- **TCK-0029 — Embedding runner (optional feature).** The optional
  local-embedding infrastructure behind `ticket similar`: a cargo feature
  `embeddings` (default OFF — default builds gain zero dependencies and
  byte-identical help), a pinned model (Xenova all-MiniLM-L6-v2 ONNX
  quantized, apache-2.0, five sha256-verified files, ~24 MB) downloaded on
  first `ticket index build` with TTY progress and provenance, cached under
  `~/.cache/ticket/models/` (override: `TICKET_EMBED_MODELS_DIR`); markdown
  chunking (title / headings / paragraphs, 1500-char cap), f32 vectors in
  lazily-created SQLite tables, incremental rebuilds keyed on ticket
  revisions (changed ticket → exactly its chunks replaced; deleted →
  cascaded), and `ticket index status|build [--force]` — hidden with a
  helpful exit-1 pointer when built without the feature. Deterministic by
  construction (batch size 1, pre-quantized weights, mean pooling). Tests
  run fully offline against a committed 0.5 MB tiny-Bert fixture through
  the identical code path. ADR 0002 records the model/pin rationale
  (fastembed =5.7.0 is the last MSRV-1.85-clean release). 670 Rust
  (default) + 692 (feature-on) + 203 vitest + 39 Playwright tests.
- **GATE-3 — M3 milestone review.** All gates re-run green (665 Rust ·
  clippy/fmt/goldens/MSRV clean · 203 vitest · 39 Playwright · budget
  77.5 KB gz); whole-product probes passed (the full CLI↔web loop,
  cross-surface SSE invariants, back/forward cache behavior, two-project
  cold-load). In-gate hardening: SPA query-cache keys are now
  project-scoped (`projectKey(code, path)`) — a warm project switch can
  no longer render another project's cached rows (reproduced live first:
  full board bleed; regression-covered). On record → TCK-0031: connected
  views can stay stale after external CLI theme/link writes (no SSE event
  and the fallback poll only runs while paused — SPEC §7 documents it).
  README gained the Web UI section; M3 status shipped.
- **TCK-0028 — Themes and links UI.** Management surfaces for the two
  registries, live: a theme manager at `/:code/themes` (table with live
  usage counts, create with a client-side slug preview that mirrors the
  Rust derivation — parity-tested over adversarial unicode — edit modal
  with the slug immutable and explained, delete surfacing the
  referencing-ticket list on 409 with guidance, no client-side guard
  duplication) and link-management polish — the shared picker gains
  200 ms debounced search (network-counted in tests), keyboard
  navigation, self/per-kind-duplicate exclusion, tombstoned dimming, and
  suggestions-first ordering; the cycle warning renders inline byte-verbatim
  from the new `data.warning` envelope field; the detail sidebar gains a
  transitive blocked-chain line from the new `GET /api/tasks/:id/chain`.
  Folded TCK-0027's forward note: `Cache-Control: no-store` on all `/api`
  JSON responses (SSE keeps `no-cache`, assets keep immutable caching).
  Fix cycle made the chain and cycle DFS traversals iterative — deep
  chains (3200-deep proven) and deep cycle-closing adds no longer
  overflow the stack and abort the server. 665 Rust + 201 vitest + 39
  Playwright tests.
- **TCK-0027 — Q&A panel.** The human's answering surface — the concept's
  centerpiece loop, live: agents ask via `question add`; questions land in
  the ticket's Questions tab and the project-wide inbox (`/:code/q`,
  oldest-first with ages, excerpts, and a nav badge) via a new
  project-join API route; humans approve suggestions (multi-approve =
  different suggestions) or write free answers (confirm-on-overwrite); the
  CLI reflects web actions immediately and the web collapses resolved
  questions via SSE — e2e-proven as one continuous CLI↔web loop, both
  directions. Guards mirror the CLI byte-for-byte (same-suggestion
  re-approve, resolved-final, resolve-on-open guidance); resolve is marked
  as an agent action behind a confirm. Fix cycle hardened the SSE watcher
  for rapid same-ticket mutations (every mutation now announces exactly
  once at any cadence), fixed a cold-load project-context race, and added
  a deleted-ticket chip to inbox rows. 657 Rust + 183 vitest + 31
  Playwright tests.
- **TCK-0026 — Anchored commenting UI.** The human's comment surface:
  select text on the rendered description/spec → floating action →
  composer quoting the selection with its `L-C` range → comment stored
  with its source anchor; browser selections produce byte-identical
  anchors to the CLI's extraction (e2e-proven across code fences, tables,
  CJK, ZWJ emoji, combining marks, RTL, entities, mid-surrogate starts).
  One `CommentableDoc` component serves the read view and the editor's
  preview pane: overlapping highlights nest, threads popover with
  close/reopen/edit/remove, drifted comments show visible notices (never
  hidden), highlights survive document edits via re-anchoring (CLI edit →
  highlight moves; deleted text → drifted), and everything is SSE-live
  across tabs. Advisory cycle fixed an entity-handling drift in the
  anchor engine (with a >1400-window fidelity battery), below-fold
  composer placement, and lock enforcement. 652 Rust + 160 vitest + 21
  Playwright tests.
- **TCK-0025 — Ticket editor.** The detail/edit surface: source textarea +
  live preview split rendering the **canonicalized** draft (CRLF/BOM/
  trailing-newline rules visible before saving), metadata sidebar with
  immediate optimistic PATCHes, and a shared relations panel (picker with
  search, kind select, verbatim cycle warnings) that TCK-0028 embeds.
  Explicit saves round-trip byte-exact, surface the re-anchor/drifted
  comment counts from the mutation summary, and never lose keystrokes
  (localStorage crash guard per ticket+tab; errors keep the draft). SSE
  etiquette: clean panes refetch silently, dirty panes get a sticky
  "changed externally" banner with reload-sources — never auto-merge.
  Advisory cycle fixed a real pre-existing SSE defect (first child-event
  flip after an insert batch from empty was swallowed by baseline lag —
  plus its phantom-echo twin). 652 Rust + 133 vitest + 15 Playwright
  tests.
- **TCK-0024 — Kanban board.** The default view: four open columns (idea /
  backlog / todo / doing) plus a collapsed-by-default Closed group with
  counts (localStorage toggle), cards carrying theme chip, open-question
  count, and blocked indicator. Pointer-based drag-and-drop (no library)
  with optimistic status moves, rollback + toast on error, conflict-command
  rendering on 409, and a fully keyboard-accessible Move-to menu;
  `closed_at` handling stays entirely server-side. Live updates ride SSE
  (two tabs + a CLI move converge in ~115 ms; server restart falls back to
  the polling banner); filters (theme/release/text with server-`q` ≥3
  chars) sync to the URL. Fixed two real latent SPA bugs surfaced by the
  real-browser acceptance: detached `fetch` (SSE never connected outside
  jsdom) and double-encoded string bodies (PATCH would 422). 649 Rust +
  99 vitest + 10 Playwright tests.
- **TCK-0023 — SPA foundation.** The web app skeleton on Svelte 5 (per the
  ADR pair decision): typed API client with envelope unwrapping and
  `ConflictError` carrying the byte-pinned resolve commands (rendered
  verbatim as copyable lines), project switcher, client-side routing
  (board / ticket detail / themes / questions inbox) with history-fallback
  deep links, SSE wiring with gap-aware refetch and a 10 s polling
  fallback banner, and a MarkdownView ported from the ADR spike that
  builds DOM by construction — no `innerHTML`/`{@html}` anywhere,
  test-enforced. Production assets embed via rust-embed (committed dist
  keeps `cargo build` node-free; hex asset names earn immutable caching;
  rebuilds are byte-deterministic); dev uses the vite proxy. SPA checks
  (tsc + 65 vitest + build + 54.6/300 KB gzip budget + Playwright on real
  chromium) joined `just check` and CI. 649 Rust tests total.
- **TCK-0022 — ADR: anchored-comment editor spike.** R&D pass for the
  commented-on-rendered-markdown problem: five candidates desk-scored
  against the anchor requirements, two prototyped with a byte-equal
  cross-check harness against the real CLI extraction (surrogate pairs,
  ZWJ, combining marks, CJK, code fences, tables; 60/60 + 59/59 golden/fuzz
  plus 77/77 fresh adversarial probes in review). Decision (ADR 0001):
  CodeMirror 6 + remark-position preview on **Svelte 5** — markdown stays
  the byte-canonical truth, no serialize-back, deterministic
  rendered-selection → source-span mapping; React 19 fallback pair;
  block-level anchoring designed as the untriggered fallback. Notable
  finding: browser selections are UTF-16 code units — the prototypes
  convert to the CLI's char-based `L-C` anchors on the canonicalized doc.
- **TCK-0021 — SSE change feed.** `GET /api/events` streams live change
  events so the SPA reflects CLI activity without refresh: in-process
  writes broadcast from the mutation cores' post-commit (non-blocking;
  no-op headless), external writes detected by a 250 ms
  `PRAGMA data_version` poller on a dedicated read connection reconciling
  revision maps plus per-ticket comment/question fingerprints — external
  edits, closes, answers, approvals, and resolves all surface ≤1 s with
  op-matching kinds. `Last-Event-ID` resume replays from a persistent-seq
  1000-entry ring with honest `gap` frames (ahead/reset/lagged/underflow)
  and reconcile nudges; 15 s heartbeats; per-project isolation; slow
  clients get gap+refetch instead of unbounded buffering; shutdown drops
  streams cleanly. 631 tests total.
- **TCK-0020 — JSON API.** The REST surface mirroring the CLI 1:1: projects,
  tasks CRUD + content, comments, questions (lifecycle), links, themes,
  search, and sync — every handler calls the same command cores the CLI
  dispatch runs (per-project cached `ResolvedProject` on `spawn_blocking`),
  so mirror sync, FTS, re-anchoring, and the drift guard are identical by
  construction; a twin-DB parity harness (CLI vs API on identical temp
  projects) pins equal dumps, byte-equal mirror trees, and byte-equal
  errors. House envelope everywhere with HTTP mapping (404/409/422/501/500);
  needs-attention surfaces as 409 `ok:true` carrying TCK-0018's byte-pinned
  resolve commands. `GET /api/sync` is provably pure (never imports);
  `POST /api/sync` runs the import/adopt/resolve passes with all path
  forms. `X-Ticket-Project` header reaches other registry projects;
  strict bodies and query strings; purge requires a typed confirmation
  body. 608 tests total.
- **TCK-0019 — `serve` command and embedded assets.** `ticket serve
  [--port N] [--no-open]`: axum 0.8 server binding 127.0.0.1 only, hosting
  the `/api/*` surface (health live; other routes 501 until TCK-0020) and
  the SPA from rust-embed with history fallback (`TICKET_SPA_DIR` serves
  from disk for dev, traversal-guarded). Graceful shutdown drains in-flight
  requests with a 2s deadline counted from signal arrival; Ctrl-C/SIGTERM
  clean exit; port conflicts name the port and suggest `--port`/`lsof`;
  browser open injectable via `TICKET_BROWSER` and never fatal. Fixed a
  critical early-termination bug found by verification (deadline clocked
  from server start). Node-free `cargo build` via a checked-in placeholder.
  592 tests total.
- **GATE-2 — M2 milestone review.** End-to-end SPEC §6 lifecycle re-verified
  on the built binary through the full M2 surface (anchored comments with
  exact/fuzzy/drifted re-anchoring in one write, JSONL question batches with
  all-or-nothing atomicity, FTS search across all sources, auto-import on
  both the sync and mutating-command paths, and the complete conflict matrix
  — both-sides, unparsable, deleted-with-recorded-hash, questions.md —
  resolved via `--keep-file`/`--keep-db` with lost+found capture). Hardening:
  the `imported:` note's re-anchor segment now reports all three counts
  (` · comments: N re-anchored (M fuzzy), K drifted`), matching the frozen
  content-summary shape (it previously hid drift). SKILL.md and README teach
  the live sync/conflict-resolution loop instead of the M1 warn-only flow.
  562 tests total.
- **TCK-0018 — Conflict resolution and full `ticket sync`.** Both-sides-changed
  is never auto-resolved: `ticket sync` recomputes conflicts on demand and
  resolves them with `--keep-file <path|ID:basename|ID:*>` (force-import, full
  pipeline, hard error on unparsable with nothing applied) or `--keep-db`
  (guarded discard: hand-edit archived to `.ticket/lost+found/` BEFORE the
  canonical rewrite). TTY gets a per-conflict picker with a colorized
  file-vs-database diff (`similar`) and `less -R` paging; non-TTY gets exit 2
  with byte-pinned copy-paste commands (identical in `--json`). The full flow
  (audit → repair missing → import drifted → resolve → summary) exits 0 only
  when consistent; deleted-with-recorded-hash resolves via `--keep-db`. New
  deps: dialoguer, similar. 561 tests total.
- **TCK-0017 — Mirror auto-import.** The files→DB half of sync: a hand-edited
  `ticket.md`/`spec.md` whose ticket hasn't changed since the file was generated is
  parsed (strict known-keys frontmatter, line/col errors) and imported through the
  normal mutation pipeline — hashes, revision, FTS, and comment re-anchoring all
  run; both-sides-changed and unparsable files become byte-preserved conflicts
  (exit 2) awaiting TCK-0018. `ticket sync` also ADOPTS hand-authored no-row
  directories (parse → validate → create preserving id/timestamps, counter
  floored, FTS indexed) — the dogfood-cutover path. Mutating commands import
  drifted files before proceeding (`note: imported:`); control-character titles
  are rejected at every write boundary. 534 tests total.
- **TCK-0016 — Full-text search (FTS5).** `ticket search <query>` over SQLite
  FTS5 (storage schema v2; existing projects migrate + backfill on open):
  title/desc/spec/comments/questions searchable, bm25 ranking with a title
  boost, `«»` snippets, `--scope` filters composing with FTS5 column filters,
  hyphenated tokens (`PRJ-0042`, `kebab-case`, `snake_case`) quoted
  automatically, bare `-term` as NOT, and a measured 32-term complexity cap.
  Every write keeps the index in sync inside its transaction (deleted never
  match; restore reindexes); `ticket sync --reindex` is the full-rebuild
  repair hammer. 492 tests total.
- **TCK-0015 — Questions: full lifecycle.** The agent↔human dialogue core is
  live: `question add` (JSONL batch, all-or-nothing, `line N:` errors),
  `list` (default open; id/question/suggestion-count table), `answer --text`,
  `approve --suggestion N`, `resolve` — spec guards with explanatory errors
  (resolve only from answered). `questions.md` becomes a real generated view
  (open → answered sections, resolved collapsed; checkbox suggestions, answer
  blockquote) riding the drift guard: hand edits warn + skip + exit 2 with
  the DB committed. Question ops bump `modified_at` only — hashes, revision,
  and other mirror files untouched. 456 tests total.
- **TCK-0014 — Anchor re-anchoring engine.** Every desc/spec write now
  re-anchors that document's comments inside the content-write transaction:
  exact `src_text` match (nearest to old position, ties → lower), then fuzzy
  char-windows (same line count, normalized Levenshtein ≥ 0.8, original quote
  kept), else `drifted` retaining the old target until the text reappears.
  Mutation summaries grow ` · comments: N re-anchored (M fuzzy), K drifted`
  (JSON `reanchor` object only when comments were considered; zero-comment and
  no-op writes stay byte-identical to TCK-0006). Quote-longer-than-document no
  longer panics — deterministic drift. 433 tests total.
- **TCK-0013 — Comments: model and CLI.** Anchored comments live: `comment
  add/list/close/reopen/edit/remove` with char-based `L-C` anchors validated
  against the stored document (extraction-is-truth, `--src-text` cross-check),
  open/closed lifecycle, soft delete, `c-000123` ids. `task show` grows
  `## Comments on …` sections (quotes + `@hash`, drifted state, closed
  collapsed). Comment ops never touch hashes/revision/mirror. 400 tests total.
## Unreleased — M1 complete (GATE-1 PASS, 2026-08-25)

- **GATE-1 — M1 milestone review.** End-to-end SPEC §6 lifecycle verified on
  the built binary (init → skill → CRUD → links/themes → mirror drift →
  sync/repair → clean). Hardening: `ticket skill install` run from the home
  directory (outside any project) now refuses to manage `~/AGENTS.md` /
  `~/CLAUDE.md` (exit 1 with the `--instructions none` escape hatch),
  mirroring `init`'s home-dir guard; CI golden-governance diff base made
  real (fetch the PR base / previous push head — was inert under the
  default shallow checkout); README quickstart expanded. 358 tests total.
- **TCK-0012 — Skill install (local).** `ticket skill install` / `uninstall`:
  agent-facing SKILL.md embedded in the binary and installed for zcode
  (`~/.agents/skills/`), claude (`.claude/skills/`), or cursor (`.cursor/skills/`);
  spec-verbatim delimited usage block managed inside `AGENTS.md`/`CLAUDE.md`
  (idempotent, byte-preserving outside the block); TTY-gated prompts with `--yes`,
  non-TTY heuristic defaults, `--json` report; `ticket init` hints when the skill
  is absent; sync test keeps SKILL.md's command list honest against the CLI.
  356 tests total. **M1 complete.**
- **TCK-0011 — Drift detection and sync audit (warn-only).** Hand-edited mirror
  files are never overwritten: every mutation compares on-disk hashes against
  `mirror_state`, skips drifted files with a spec-exact warning, commits the DB
  change, and exits 2 (JSON: `ok:true` + `warnings`). `ticket sync` is a
  read-only audit (clean / drifted / missing / extra, `--all` for tombstones,
  `--json`, exit 2 while anything needs attention) plus `--repair`, which creates
  only missing files/dirs and never touches drifted content. 326 tests total.
- **TCK-0010 — Mirror generation (one-way).** Every ticket mutation now projects
  to `<task_dir>/<ID>-<Title_Slug>/` as three files: `ticket.md` (SPEC §5.2
  frontmatter, byte-authoritative), `spec.md` (verbatim), `questions.md`
  (generated view). Atomic writes (0644), full-sha256 `mirror_state` bookkeeping,
  auto-rename on title change (`git mv` in repos, plain rename otherwise,
  collision disambiguation), purge removes the dir AND refreshes linked
  survivors' mirrors. YAML-safe scalar quoting (parser-pinned round-trips).
  301 tests total.
- **TCK-0009 — Markdown output contract and list.** The agent-facing markdown
  contract is frozen at `MD_FMT_VERSION` 1: `task show` renders the spec layout
  (status-bracket header, date-only headers, 40-char truncated inline titles,
  empty relations omitted, spec summary), `ticket list` goes live (five-column
  table, filters `--status/--theme/--release/--open/--closed/--all/--limit`,
  default open+ascending+50 with truncation hint). Fixture-based golden regime +
  co-bump governance script (`just check-goldens`); `ticket version --json` now
  reports `md_fmt`. Pipe-safe error output. 276 tests total.
- **TCK-0008 — Theme registry.** `theme list|add|rename|delete` live (final CLI
  surface): spec-exact slug derivation with collision suggestions, immutable
  slugs (rename touches display fields only — reference-safe by construction),
  delete guard listing referrer IDs (tombstoned tickets block), `#rrggbb` color
  validation, and the mandated stable-identity help sentence. 257 tests total.
- **TCK-0007 — Links between tickets.** `task <ID> link add|remove
  blocks|blocked-by|related <OTHER-ID>` and the `links` view (titles inline,
  JSON arrays): blocks stored once with `blocked-by` as sugar, related normalized
  under the lower ID, full validation (self/duplicate/cross-project/tombstoned),
  DFS cycle detection with a spec-exact warning line (never an error), purge
  cascades, and byte-stable mutation feedback. Link ops never touch the ticket
  row. 219 tests total.
- **TCK-0006 — Description and spec commands.** `task <ID> desc|spec get/set/append`
  live: stdin-driven markdown bodies (byte-exact get round-trips after
  canonicalization), `--allow-empty`, append with blank-line separation (fences
  safe), spec-exact one-line write summaries (`spec: 12 → 31 lines · hash
  4f2a→9c11 · rev …`), JSON envelopes, soft-delete write refusal. Spec §6 tree
  updated (0.3.2). 182 tests total.
- **TCK-0005 — Document hashes and revisions.** Single-source canonicalization
  (CRLF/CR → LF, BOM strip, one trailing newline) and hashing: `doc_hash`
  (sha256, 16-hex) per document, composite `revision` over doc hashes + identity
  metadata (comments/questions/links deliberately outside revision scope);
  wired into every write path; documents stored canonicalized. Spec §4.1 wording
  aligned (0.3.1). 154 tests total.
- **TCK-0004 — Ticket CRUD, IDs and lifecycle.** `task new/show/update/move/edit/
  delete/restore` live: per-project monotonic IDs (`TCK-0043`, single-transaction
  allocation, never reused), merge-patch `update` on stdin (whitelist, null-clears,
  unknown-key errors), free-form status moves with automatic `closed_at`,
  strictly-monotonic `modified_at`, soft delete + typed-confirmation purge with
  cascades, TTY-gated `$EDITOR` edit (exit 2 + `desc set` hint otherwise), mutation
  feedback (`changed: field: old -> new`) and bare-ID first line for agents.
  Pipe-safe output (no EPIPE panics). 142 tests total.
- **TCK-0003 — Init, project registry and resolution.** `ticket init <shortcode>`
  with the full idempotency rules (home-dir refusal, create-only config, mismatch
  conflicts, fresh-machine re-register); global registry at
  `~/.config/ticket/projects.toml` (flock-serialized, concurrent-init safe);
  project resolution (`--project`/`TICKET_PROJECT` → registry → CWD walk-up) with
  candidate-listing errors; `project list|show|register|unregister` live.
  Concurrent first-open store race fixed (immediate migrations + WAL-switch retry).
  91 tests total.
- **TCK-0002 — SQLite storage layer and schema v1.** rusqlite (bundled SQLite with
  FTS5, test-verified); `Store::open` with WAL + foreign_keys + 5s busy_timeout;
  schema v1 DDL per SPEC §4 with forward-only `user_version` migrations; seeds
  (counters + 9 default themes); typed row structs; `now_utc()` clock helper;
  race-free ID allocation primitive. `ticket version` now reports storage schema 1.
  53 tests total.
- **TCK-0001 — Rust workspace and CLI scaffold.** Cargo workspace (`crates/ticket`,
  edition 2021, MSRV 1.85); complete SPEC §6 command tree as stubs with frozen help
  text (`not-implemented` errors name each landing ticket); global `--json` /
  `--project` (+ `TICKET_PROJECT`) flags; JSON envelope + 6-kind error model +
  0/1/2 exit codes; `ticket version` (semver, storage schema 0, markdown format 0);
  CI workflow + `justfile` gate runner; README with MSRV policy. 39 tests.
