## Result
The web UI has Docs: browse, comment on, edit and create the project's markdown. Files on disk are authoritative. Comments are in one committed log, `_docs/comments.jsonl`; agents read and close them with `ticket doc comment list|close|reopen`. Children: TCK-k59a, TCK-2gjd, TCK-qg4r, TCK-pk5y, TCK-xrwq, each with its own report. TCK-07hr was canceled.

## Decisions
### Order
Browse, comments, edit, create, as in the description. Undo cost: low. Source: ticket

## Left out
Renaming and deleting a document. Git commits: no command that changes the repository is run.

## Checked
All gates on the finished tree: `just check`, embeddings leg, e2e, e2e-release, e2e loop, perf. Not checked: a real phone, Safari, Firefox.
