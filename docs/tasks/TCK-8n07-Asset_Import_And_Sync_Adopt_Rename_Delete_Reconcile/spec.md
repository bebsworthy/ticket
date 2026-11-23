## As built

- **Conflict counts:** `conflicts: N` is the number of listed records for every kind of conflict, not only assets. An id two directories carry counts once. Two old expectations moved: a conflict on an extra directory went from 0 to 1, and two held files of one ticket from 1 to 2.
- **Asset conflicts are named `<ID>:assets/<file>`.** The help text, SPEC and skill now say `<ID>:<file>`, the path inside the ticket's directory.
- While `assets.jsonl` holds events this clone cannot replay, no asset of that ticket is imported or judged; the log's record, or the shared name's, stands alone.
- C3 events go to `assets.jsonl` first and replay with it. With two shared names, the database takes both once the second is settled.
- C3 `--keep-db` without the other bytes on disk exits 2: the renamed asset is then a C1 that names both paths. C3 without a file refuses `--keep-file`.
- C2 `--keep-db` archives even an LFS pointer. C2 `--keep-file` imports a file with markers as it is.
- Every named path is checked before the first is applied, so `<ID>:*` with one refused path writes nothing.
- Case (d): git's default merge follows an exact rename, so it is clean; the modify/delete form is tested with `-X no-renames`.
- Checked on copies of the 7 registered projects: 0 conflicts and 0 renames found, the second sync a no-op.
- Case-only renames ran on macOS only.
- SPEC 0.9.45, `MD_FMT_VERSION` 21, no schema change.
