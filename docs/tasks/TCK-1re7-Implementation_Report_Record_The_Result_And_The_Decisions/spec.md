The technical spec is split over four child tickets; each holds its own.

| Order | Ticket | Delivers | Needs |
| --- | --- | --- | --- |
| A | TCK-z7vr | Storage, hashes, mirror, sync, CLI verbs, API, search | |
| B | TCK-5mw7 | Comments on the report | A |
| C | TCK-3ejs | `brief`, nudge, skill | A |
| D | TCK-071v | Web UI | A, B |

Each lands as one commit with `just check` green. B and C can run at the same time once A is in.

Agreed template: [report-template.md](assets/report-template.md).

## Docs
SPEC §2/§3 (the third document), §4.1, §4.2, §5.2 and §5.2.1, §6, §7, §9; ARCHITECTURE §1; CHANGELOG. Each with the SPEC version bump of its slice.

## Not verified
The older-binary check covered one project, not two clones sharing git.
