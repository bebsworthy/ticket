## Result
The skill's etiquette (item 12) asks agents to write a ticket's id and title at its first mention in a message to the human, in plain text, and the id alone after that. SPEC 0.9.84. Projects get it with `ticket skill install`.

## Decisions
### The instruction block stays v6
ADR 0005 says skill text only. An agent that never loads the skill does not get the rule. Undo cost: low. Source: ticket

### Plain text, not in backticks
The ticket-links mod links an id followed by a title in plain text, not inside one code span. Undo cost: low. Source: my call

## Checked
`just check`, embeddings leg. Not checked: that a live agent follows it. The first `just check` run failed on an unrelated timer in `leave.test.ts` (filed), the next passed.
