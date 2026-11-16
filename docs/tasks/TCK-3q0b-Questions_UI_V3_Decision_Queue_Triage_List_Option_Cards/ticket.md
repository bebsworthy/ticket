---
id: TCK-3q0b

title: 'Questions UI v3 — decision queue: triage list, option cards, ticket drawer'

status: done
closed: 2026-11-16T22:58:18Z
status_changed: 2026-11-16T22:58:18Z

theme: web-ui

release:

created: 2026-11-16T20:06:34Z

blocks: []

related: [TCK-1hys, TCK-7v8m, TCK-rcvp]

parent:

rank:
---

# Description

## Decision (human, 2026-11-16, settled)
The user reviewed the live questions UI on BRL (inbox `/BRL/q`, full page `/BRL/q/q-kzvs6r0`, ticket page `/BRL/t/BRL-rhw3`), approved a "decision queue" flow, then approved the mockup after three rounds of changes:

- **Agreed mockup:** [decision-queue-mockup.html](assets/decision-queue-mockup.html) (interactive; it renders without JS). Screenshot: ![Decision queue mockup](assets/decision-queue-mockup.png)
- **Removed at the user's request:** the "What this affects" box, and the ticket description beside the question.
- **Added at the user's request:** a ticket drawer opened from the question, and the ticket id plus title in small type above the question.

## Problems found in the v2 UI (2026-11-16 review)
1. **Missing context.** The question text is a paragraph shown as a heading. The full page shows less context than the inbox, and nothing helps with a thin question: every BRL question has `context: null` and no option details.
2. **Options are not choices.** A label sits with a separate "✓ Approve option N" button per option. The legacy "(recommended)" text never shows as a badge, one click commits, and there is no undo.
3. **Three answer paths look equally important.** The free-text box is always open.
4. **The inbox and the full page are the same component at two widths.** Expanding a row inline in the inbox repeats the ticket header for every question on that ticket.
5. **On the ticket page, questions hide behind a tab.** "1 open question" is not an action.
6. **The Answered tab hides the answer and shows the wrong date** (fixed separately in TCK-y72z). Answered questions also linger on closed tickets.
7. **Inconsistencies:** "OPEN" vs "open", and an inbox id link with no name.

## Design (per the mockup)
- **Inbox = triage list + decision panel.**
  - The list is grouped by ticket. Each row shows the question (2-line clamp), its age, a blocking marker only when `blocking`, and "→ recommended option".
  - No inline expansion: `j`/`k` move the panel. Under 900px the list and panel stack, and the full page is the narrow view of the same panel.
- **Decision panel.**
  - Top row: the question id, prev/next, and "Open ticket" (`o`).
  - A small ticket line (id plus title) sits above the question title; clicking the id opens the drawer.
  - Then "asked by", the context rendered as markdown (mermaid and images per TCK-hg07), and the option cards.
- **Option cards.**
  - Radio cards, or checkboxes when `multiple: true`, with the detail and a Recommended badge.
  - **Nothing is pre-selected.** Decide stays inactive until you pick, then reads "Decide: <option>" or "Decide: N chosen".
  - Keys: `1`–`9` choose; on a card, Enter or Space selects and the arrow keys move; Enter decides only when something is selected and focus is not on a card.
  - The default is shown as "Default if unanswered" plus a hint.
- **Secondary actions.**
  - "Answer in my own words" (`a`) replaces choosing. With an option selected the same action becomes "Add a note", sent with the choice.
  - "Ask for more context" (`c`) takes a note and sets `clarify`.
  - Text boxes open only on demand; Esc closes them.
- **Thin questions.**
  - No context gives a dashed "The agent gave no context" notice, with Ask for more context.
  - Legacy one-paragraph questions are split at the first sentence for display, with a note saying so.
  - Legacy "(recommended)" in option text is read as the flag, also with a note.
- **After Decide.**
  - An 8-second Undo toast (`u`) with a draining bar; after about 600ms the panel moves to the next question, and the row is struck through.
  - A decided question shows "✓ Decided … waiting for the agent" with Change (until resolved) and the note.
  - Clarify shows "Asked for more context" with the note and Withdraw. When the agent revises the question, it returns to To decide with "edited after you saw it".
- **Ticket drawer.**
  - "Open ticket", the ticket id or `o` opens the board's existing peek drawer over the right side, with nothing dimmed. It adds an "opened from q-…" note, and Esc returns to the question.
  - On a phone it is full screen.
- **Ticket page.**
  - A banner above the tabs ("N open questions · <first question>" plus Decide) opens the same panel as a side column with nothing dimmed. The page narrows, so the description stays readable.
  - The Questions tab stays as the history.
- **Tabs.**
  - "To decide": open and not clarify.
  - "Waiting on agent": answered, or clarify pending. A "N on a closed ticket" filter chip covers questions whose ticket is done or canceled. Rows show the outcome, the answer's own date and the waiting time.
  - "Close question…" warns that no agent will act on the answer.
- **Other states:** an empty state ("Nothing to decide"), plus the phone layout with a sticky Decide bar.
- **Small fixes:** linkify ticket ids in question, context and option text; use one status vocabulary; give every link a name.

## Out of scope and dependencies
- Agent attribution ("asked by agent · claude on behalf of …"): TCK-rcvp. Until it lands, show `asked_by` as recorded.
- The answered-tab bug: TCK-y72z, which lands first.

## Next
Split into child tickets and write the spec before implementing: the panel component, the inbox list, the ticket-page banner and drawer, the tabs and closed-ticket filter, and the legacy-question fallbacks.
