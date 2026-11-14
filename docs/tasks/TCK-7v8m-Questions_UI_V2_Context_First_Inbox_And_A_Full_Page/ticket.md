---
id: TCK-7v8m

title: 'Questions UI v2 — context-first inbox and a full-page question view'

status: backlog
closed:
status_changed: 2026-11-14T18:43:50Z

theme: web-ui

release:

created: 2026-11-14T18:43:50Z

blocks: []

related: [TCK-5kha]

parent: TCK-1hys

rank: 3031040
---

# Description

- Inbox rows/cards lead with what the question is about: ticket title + description excerpt + the question's context excerpt, `blocking` marker, age, asker.
- Options as full-width sections: title + the agent's free markdown body rendered as-is, the recommended one marked, the default shown as "will do X unless you say otherwise".
- Keep the full-page questions list. Add a **full-page single-question view** with quick **prev/next** (keyboard j/k or ←/→, position "3 of 8"), answer/approve/clarify in place, advancing to the next open question after acting.
- Detail-page Q&A panel uses the same option cards.
Design to be refined with the user before implementation.


## Layout decided 2026-11-14 (with the user)
The full-page single-question view reads like a short design doc, top to bottom, with the decision **inline** — never in a side rail (the user must not memorize options and look elsewhere):
1. Header: ← Questions · prev/next with "N of M open" (j/k). Ticket id + title, `blocking`, asker, age.
2. Question (one line, h2).
3. **Context** — full width, unlimited length: paragraphs, mermaid diagrams, images, code.
4. **Each option as a full-width section**: heading with `recommended` / `default if unanswered` badges, then the option's free markdown body rendered as-is (no special pros/cons layout — if the agent wrote a list or a table, it renders as a list or a table), and its own **Approve option N** button at the end of the section (key `1`–`9`).
5. **"None of these, or not sure"** at the bottom: free answer textarea, `Send answer`, `Need more context` (the clarify flag, TCK-6cbv; the textarea is the optional note).
After any decision, advance to the next open question. Rejected designs: side-by-side option cards with one-line pros/cons (too terse); pros/cons as columns or any structure the UI imposes on an option body; a sticky decision rail beside the document (forces memorizing options).


**Agreed mockup:** [question-page-mockup.html](assets/question-page-mockup.html) (asset a-000002) — layout only; its example content is illustrative.
