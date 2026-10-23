---
id: TCK-0106
title: 'Question revision — reopen a resolved question to change the decision'
status: done
theme:
release:
created: 2026-10-23T13:19:13Z
modified: 2026-10-23T16:50:39Z
closed: 2026-10-23T16:50:39Z
revision: 89441b5f3e87c4fa
blocks: []
related: [TCK-0091]
---

# Description

Resolved questions are terminal (`resolved_terminal_error`, store/questions.rs): `answer` and `approve` refuse, and nothing moves a question out of `resolved`. When the owner reverses a decision after the agent resolved it, the question log keeps stating the old decision as the decision of record.

Seen in the wild: AF-0132 / q-000066 was resolved with "build the account_check"; the owner then decided to skip it, and the answer could not be changed — the log now says the opposite of what was decided.

Add a `reopen` step so a decision can be revised in place.
