## Current state
What `serve()` (`crates/ticket/src/server/mod.rs:241`) uses the boot project for:

1. The startup log lines (`ticket serve · TCK · …`, and the `registry:` line listing the OTHER projects).
2. `AppState.served`, reported by `GET /api/health` (`server/api.rs:582`).
3. `AppState::new` pre-inserts it in the project cache. This is what makes an **unregistered** project servable: `AppState::project` opens every other project by registry code only.
4. The `boot_cwd` fallback when `current_dir()` fails. `resolve_with(Some(code), …)` ignores the start directory, so it has no effect on lookups.

In the SPA, only `spa/src/routes/Root.svelte` reads `served`: line 31 redirects `/` to it, and the `root-primary` note prints it.

## Plan
- **Fallback, narrow:** only the walk-up's `no_project_error` (`project/resolution.rs:461`), with no `--project`/`TICKET_PROJECT`, starts without a project. Distinguish it explicitly (a typed marker or an `Option`-returning resolve), not by matching the message, and not by `ErrorKind` alone, since an unknown code is also `NotFound`. Every other error still exits 1. The worktree variant (`stopped_at_worktree`) is the same "nothing here" answer and also falls back. An invalid `TICKET_WORKTREE`, a working directory that cannot be read or resolved, and an empty `TICKET_PROJECT=""` (an unknown code today) stay errors.
- **State:** `AppState.served: Option<String>`; `AppState::new` takes an `Option<ResolvedProject>` and leaves the cache empty without one. Drop `boot_cwd`: the only lookup it feeds passes a code, which ignores the start directory.
- **Wire:** `/api/health` always carries `served`; it is `null` without a boot project.
- **Log (stderr):** `ticket serve · all · <url>`. One word on purpose: `spa/e2e/fixture.ts:147` (`/^ticket serve · \S+ · …/`) and `tests/common/serve.rs:145` parse this line, and lowercase `all` can't be a shortcode. The `registry:` line lists every registered project.
- **SPA:** `HealthData.served: string | null`. Root does not redirect on `null` and hides the "Serving …" note (today it would print an empty name).
- **Registry unreadable and no project:** start anyway (the registry line is already warn-only); `/api/projects` reports the error, and the picker must show it rather than "None yet".

## Tests
- Replace `serve_without_a_project_is_the_standard_resolution_error` (`tests/server/serve.rs`): it starts, health answers `served: null`, `/api/projects` lists the registry, and a registered project's `/api/projects/{CODE}` answers 200.
- Keep or add: an unknown `--project` and an unknown `TICKET_PROJECT` exit 1; a broken config in the working directory exits 1; an unregistered boot project is still served.
- e2e: `/` with no boot project shows the picker, and a card opens its board.

## Contract
SPEC §7 (serve, "Routes and project selection") with a version bump and a CHANGELOG line in the same commit. If `serve --help` text changes, move the goldens and `MD_FMT_VERSION` with it.

## Done
`just check`, `cargo test --features embeddings` and `just e2e` green.


## As built (2026-11-23)
- `resolution::resolve_optional` / `WalkUp::NoProject` carry the typed "nothing here"; `resolve_code` replaces the server's cwd-carrying lookup.
- A `.ticket/config.toml` the process may not read is **not** "nothing here": exit 1 (a project may be behind it). A `.ticket/` directory without `config.toml` still counts as no project.
- An unreadable registry inside a project still exits 1, as before; outside one the server starts and the picker shows the error.
- SPEC 0.9.37 (0.9.36 belongs to TCK-ecm6). Help text, goldens and `MD_FMT_VERSION` unchanged.
- Verified: `just check`, embeddings leg, e2e (182 passed, 4 skipped), server suite (103), perf leg (11).
