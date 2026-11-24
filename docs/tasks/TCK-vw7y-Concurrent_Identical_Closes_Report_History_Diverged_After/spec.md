## Problem

Both clones move a ticket to the same status. The fold (SPEC §5.2.1 step 6) keeps the earliest of the two entries. A clone whose own entry was the one dropped sees a history that misses it and holds another: "history diverged". Two shapes:

1. The merging clone: its `history.log` still has both lines; only the fold drops its own.
2. The other clone, when the merging clone committed the folded log: the line is gone from the file it pulls.

## Rule

R2 counts a database entry as missing from a file that also holds new entries only when the fold did not collapse it. A collapsed entry is:

- one whose line is still in the file (or legacy block), dropped by the fold; or
- while git `HEAD` has advanced past the reconciled fingerprint (the same test that turns R1 off): one the fold of the file's lines and the database's entries together drops. That is another clone's fold arriving with a pull.

With only collapsed entries missing the file is news and imports. Everything else is unchanged: a removed line, a line rewritten by hand (HEAD unmoved), a switch to a branch where the ticket moved differently and a strict subset keep their conflict. `regressed` stays a strict subset of the database, unfiltered.

## Tests

- Unit: the verdict matrix (own line in the file; pulled and not pulled; removed, rewritten later/earlier, other status; reopen and close after the fold).
- Two clones: `both_clones_closing_one_ticket_converge_on_one_closed_stamp` without `--keep-file`; the other direction (the earlier closer merges, the later one pulls the folded log); canceled; reopen and close after and before the fold; the import on a mutation's pre-flight; a hand rewrite still diverges.
