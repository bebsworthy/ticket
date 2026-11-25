## Result
A kept draft stores the text it was made from. When it comes back and the ticket's text is another one, or that text is not known, it is marked stale and its save is the explicit overwrite. Reproduced first for the description, spec and report. Documents follow the same rule; `keepsBase` is gone. SPEC 0.9.82.

Also fixed, each reproduced first: Save before the text had loaded overwrote it; what was typed while a save was under way was lost; Reload sources dropped the draft when the text could not be read.

## Decisions
### The text decides, not the revision
A ticket's revision also moves with the title, status and other documents. The base text is stored whole in localStorage. Undo cost: low. Source: my call

### Drafts kept before this change
Marked stale once, as the ticket says; document drafts too, whose base was a hash. Undo cost: low. Source: ticket

## Left out
The native `confirm` on Done; an emptied draft comes back as the server's text; two tabs share one draft (the last writer wins).

## Checked
`just check`, embeddings leg, e2e.
