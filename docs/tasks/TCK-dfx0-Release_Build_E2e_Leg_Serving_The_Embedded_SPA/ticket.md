---
id: TCK-dfx0

title: Release-build e2e leg serving the embedded SPA

status: done
closed: 2026-11-15T22:17:55Z
status_changed: 2026-11-15T22:17:55Z

theme: quality

release:

created: 2026-11-15T11:35:24Z

blocks: []

related: [TCK-wjqn]

parent: TCK-k2c1

rank:
---

# Description

## Problem (verified)

Every Playwright server runs the **debug** binary (`playwright.config.ts:22`, plus a hard-coded `target/debug/ticket` in each of the 14 spawning specs) with `TICKET_SPA_DIR` set (`playwright.config.ts:49` and every spec's server env). `Assets::from_env` (`crates/ticket/src/server/assets.rs:55-60`) therefore always picks `Assets::Disk`, and `Assets::Embedded` never runs in a browser.

**Correction:** the draft says `spa_serve.rs` checks the embedded path at the HTTP level. It doesn't. `crates/ticket/tests/spa_serve.rs:8-10` also serves the repo dist *via `$TICKET_SPA_DIR`*. Even a debug build without the env var reads the folder from disk (rust-embed's debug behavior, `assets.rs:7-10`). So the code path that ships to users, embedded bytes in a release binary, runs in **no** test at all, HTTP or browser. That covers content-type/mime for embedded keys, the index fallback, and hashed-asset cache headers in release.

## Scope

- **In:** a CI job that builds `--release` after a fresh `npm run build`, runs the shared-server smoke plus the TCK-wjqn journey against it with no `TICKET_SPA_DIR`, and makes the dist directory physically absent, so a disk read can't mask a broken embed.
- **Out:** running the full suite on release (it doubles e2e time for little gain). The `--features embeddings` release (it doesn't touch the asset path). Changes to `spa_serve.rs` (could optionally gain a release-only cfg test later).

## Design

1. **Config hooks** (on top of TCK-thyp's `e2e/fixture.ts`):
   - `BIN = process.env.TICKET_E2E_BIN ?? <repo>/target/debug/ticket`, used by `playwright.config.ts` and `useProject`.
   - `TICKET_E2E_EMBEDDED=1` → `SPA_DIR = null`: no `TICKET_SPA_DIR` in any server env, and the config skips its `dist/index.html` existence check (`:28-30`).
2. **Proof it's embedded:** a tiny `e2e/embedded.spec.ts`, skipped unless `TICKET_E2E_EMBEDDED`. It asserts that `crates/ticket/spa/dist` does not exist on disk, and that `GET /` and one hashed `/assets/*.js` return 200 with the right content-type and `cache-control: …immutable`.
3. **CI job** (new, parallel to `spa`; add after the `spa` job in `.github/workflows/ci.yml`):

```yaml
  # Release-embed e2e (TCK-dfx0): the shipped asset path — rust-embed bytes in a
  # --release binary, no TICKET_SPA_DIR, dist moved away — driven in a browser.
  spa-release:
    name: spa e2e (release binary, embedded SPA)
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-node@v4
        with:
          node-version: 24
          cache: npm
          cache-dependency-path: spa/package-lock.json
      - name: npm ci
        run: npm ci
        working-directory: spa
      - name: build into the embed folder
        run: npm run build
        working-directory: spa
      - uses: dtolnay/rust-toolchain@stable
      - uses: Swatinem/rust-cache@v2
      - name: cargo build --release (embeds the fresh dist)
        run: cargo build --release --bin ticket
      - name: move the dist away (a disk read must fail)
        run: mv crates/ticket/spa/dist "$RUNNER_TEMP/dist-moved"
      - name: install chromium
        run: npx playwright install --with-deps chromium
        working-directory: spa
      - name: e2e (smoke + journey + embedded) on the release binary
        working-directory: spa
        env:
          TICKET_E2E_BIN: ${{ github.workspace }}/target/release/ticket
          TICKET_E2E_EMBEDDED: "1"
        run: npx playwright test --project=desktop smoke.spec.ts journey.spec.ts embedded.spec.ts
```

   The `spa` job's dist-determinism gate already proves fresh build == committed, so this job doesn't repeat it. Update the `spa` job's comment ("embeds the fresh build in release; debug reads disk") to point at the new job.
4. `justfile`: `e2e-release *args:` recipe (`just spa`, `cargo build --release --bin ticket`, then the same env and spec list). Locally it doesn't move dist; `embedded.spec.ts` skips its absence assertion unless `CI` is set.

## Contract impact

CI yaml (new job). justfile (new recipe). `docs/build.md` "Embedding" gains a line: "release embed path is browser-tested by the `spa-release` CI job". `docs/DEVELOPMENT.md` gates list gains `just e2e-release`. No SPEC, golden or schema change.

## Acceptance criteria

- The `spa-release` job is green on a PR, and its log shows `target/release/ticket` and no `TICKET_SPA_DIR`.
- Sabotage check, done once and noted in the PR: build release with a dist missing a hashed asset (for example `rm` one `assets/*.js` before `cargo build --release`). The job fails.
- `just e2e-release` works locally (dev port 7878 is never used).

## Gates

`just check`, `just e2e`, `just e2e-release`. CI green including the new job.

## Risks / open points

- Blocked by TCK-thyp (central `BIN`/`SPA_DIR`) and TCK-wjqn (journey spec). Until wjqn lands, run `smoke.spec.ts embedded.spec.ts` only.
- A cold release build costs about 3–6 min of CI. `rust-cache` amortizes it. The `perf` job already compiles release *test* targets, but it has no node, and merging the two would serialize them. A separate job keeps wall time flat.
- The config builds the dev-world seed with `TICKET_BIN: bin` (`playwright.config.ts:37`). That must also honor `TICKET_E2E_BIN`.
