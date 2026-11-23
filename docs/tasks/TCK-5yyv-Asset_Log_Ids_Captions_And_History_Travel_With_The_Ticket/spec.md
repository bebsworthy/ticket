## As built

- Derived ids (adopted files, backfilled rows) always have 7 characters; only a taken id widens one. `id_len` depends on a clone's own asset count, so it would split two clones. Ids drawn by `asset add` follow `id_len`.
- Two live assets on one name are an `assets.jsonl` conflict (sync exit 2) until TCK-8n07 gives them a resolution.
- Aliases for the old counter ids exist only in the database that was migrated; a fresh clone has none.
- The mime is not logged. Each clone detects it from the bytes, so a removed asset with no bytes is `application/octet-stream` in a fresh clone.
- The log line pin is in the `asset_log.rs` unit tests, the `.gitattributes` pin in `engine/project/core.rs`, rather than contract goldens.
- Schema 22, `MD_FMT_VERSION` 19, SPEC 0.9.43, `ASSET_LOG_VERSION` 1.
- Migration checked on copies of the 7 registered projects (TCK 19 assets, BRL 111, WLO 9, AF 21, LEG 37, VFX 0, STC 0): opening changes no file, every row and caption is kept, the first sync only adds `assets.jsonl`, the second changes nothing. Fresh clones fold to the same rows, including a clone first adopted by the old binary.
- After installing: restart the server, run `ticket init` and `ticket skill install` in each project, then `ticket sync` and commit `assets.jsonl`.
