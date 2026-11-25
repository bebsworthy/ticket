// The `?` sheet's rows (TCK-4mks) — data, not markup, so the sheet
// (components/ShortcutHelp.svelte) renders from here and
// tests/shortcuts.test.ts drives every row against the real handlers
// (Board.svelte, QuestionsInbox.svelte via lib/inboxKeys.ts,
// QuestionPage.svelte, DecisionPanel.svelte via lib/decisionKeys.ts,
// Detail.svelte, ProjectDocsFile.svelte, App.svelte's shell keys). A new row without a driver fails that test.
//
// `id` is stable test identity; `keys` and `description` are the sheet's
// visible text, verbatim.

export type ShortcutScope = "board" | "questions" | "question" | "global";

export interface Shortcut {
  id: string;
  scope: ShortcutScope;
  keys: string;
  description: string;
}

export const shortcuts: readonly Shortcut[] = [
  // TCK-0098: h/l and the real new-ticket key `c` (the sheet used to
  // list "+ New" — a button — as if it were a key); the bulk toggle moved
  // to alt/⌥-click because ⌘/ctrl-click now opens a card in a new tab.
  { id: "board-cursor", scope: "board", keys: "j / k", description: "Move the card cursor down / up" },
  { id: "board-column", scope: "board", keys: "h / l", description: "Move the card cursor to the previous / next column" },
  { id: "board-new", scope: "board", keys: "c", description: "New ticket — in the cursor's column, with the active theme filter" },
  { id: "board-pick", scope: "board", keys: "x", description: "Toggle the cursor card in the bulk selection" },
  { id: "board-extend", scope: "board", keys: "shift j / k", description: "Extend the bulk selection while walking the cursor" },
  { id: "board-alt-click", scope: "board", keys: "⌥/alt-click", description: "Toggle a card in the bulk selection; shift-click selects a range" },
  { id: "board-mod-click", scope: "board", keys: "⌘/ctrl-click", description: "Open a card in a new tab (middle-click too)" },
  { id: "board-status", scope: "board", keys: "1 … 6", description: "Move the bulk selection — or the cursor ticket: idea backlog todo doing done canceled" },
  { id: "board-open", scope: "board", keys: "↵", description: "Open the selected ticket" },
  { id: "board-escape", scope: "board", keys: "esc", description: "Clear the bulk selection, then the cursor" },
  { id: "board-find", scope: "board", keys: "/", description: "Jump to the Find field" },
  // TCK-t8a2: the Questions inbox (lib/inboxKeys.ts) — the triage list
  // moves the one decision panel, which owns choosing and deciding
  // (lib/decisionKeys.ts).
  { id: "questions-move", scope: "questions", keys: "j / k", description: "Move the panel to the next / previous question" },
  { id: "questions-pick", scope: "questions", keys: "1 … 9", description: "Choose an option" },
  { id: "questions-enter", scope: "questions", keys: "↵", description: "Decide the chosen option — the panel then moves on" },
  { id: "questions-answer", scope: "questions", keys: "a", description: "Answer in your own words — or add a note to your choice" },
  { id: "questions-clarify", scope: "questions", keys: "c", description: "Ask the agent for more context" },
  { id: "questions-open", scope: "questions", keys: "o", description: "Open the question's ticket" },
  { id: "questions-undo", scope: "questions", keys: "u", description: "Undo the last decision (for 8 seconds)" },
  // TCK-7v8m: the full-page question view; TCK-paa6: its decision panel.
  { id: "question-walk", scope: "question", keys: "j / k  → / ←", description: "Next / previous question to decide" },
  { id: "question-pick", scope: "question", keys: "1 … 9", description: "Choose an option" },
  { id: "question-enter", scope: "question", keys: "↵", description: "Decide" },
  { id: "question-answer", scope: "question", keys: "a", description: "Answer in your own words — or add a note to your choice" },
  { id: "question-clarify", scope: "question", keys: "c", description: "Ask the agent for more context" },
  { id: "question-open", scope: "question", keys: "o", description: "Open the question's ticket" },
  { id: "question-undo", scope: "question", keys: "u", description: "Undo the last decision (for 8 seconds)" },
  { id: "question-escape", scope: "question", keys: "esc", description: "Close the open text box, then back to the inbox" },
  { id: "global-palette", scope: "global", keys: "⌘K / ctrl K", description: "Command palette — jump or run" },
  { id: "global-help", scope: "global", keys: "?", description: "This sheet" },
  { id: "global-sidebar", scope: "global", keys: "[", description: "Fold or unfold the sidebar" },
  // TCK-0099: the detail page's edit key.
  { id: "detail-edit", scope: "global", keys: "e (detail)", description: "Edit the open description, spec or report" },
  { id: "detail-save", scope: "global", keys: "⌘S (detail)", description: "Save the open editor pane" },
  // TCK-pk5y: the same two on a project document.
  { id: "docs-edit", scope: "global", keys: "e (document)", description: "Edit the open document" },
  { id: "docs-save", scope: "global", keys: "⌘S (document)", description: "Save the open document" },
  { id: "detail-escape", scope: "global", keys: "esc (detail)", description: "Back to where the ticket was opened" },
];

/** The rows of one sheet section, in sheet order. */
export function shortcutsIn(scope: ShortcutScope): Shortcut[] {
  return shortcuts.filter((row) => row.scope === scope);
}
