## What

Comments and help that cite SPEC §5.3 (project registry) for assets cite the asset sections instead.

## Contract

- `ticket task <ID> --help` and `ticket task <ID> asset --help`: "Media files attached to the ticket (SPEC §4.6)". No other help byte changes.
- `help-tree.txt` re-pinned; `MD_FMT_VERSION` 23 → 24 with its paragraph. No other render changes.
- Code comments that cite §5.3 about assets move to §4.6, or §5.2.1 where they describe the reconcile. `mirror/assets.rs` already cites §5.2.1 (fixed since this was filed).
- Citations of §5.3 about the registry and project resolution stay.
- Every other `SPEC §` citation in help is checked against the SPEC headings.

## Tests

The `golden_help_tree` golden fails without the help change.
