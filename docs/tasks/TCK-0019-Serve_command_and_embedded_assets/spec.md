# Spec — `serve` command and embedded assets

Reference: SPEC §7 (server stance, binding), §2.1 (axum, rust-embed).

## Process shape

```rust
// src/server/mod.rs
Router::new()
  .nest("/api", api_router())            // TCK-0020
  .fallback(static_handler)              // rust-embed AssetRouter
  .with_state(AppState { store: Arc<Mutex<Store>>, events: … }); // events: TCK-0021
```

- `static_handler`: exact asset hit → serve with mime + short cache
  (`Cache-Control: public, max-age=300`, hashed assets get `max-age=31536000,
  immutable`); miss + path without extension → `index.html` (SPA history
  fallback); miss + extension → 404.
- `Store` sharing: one SQLite connection behind `Arc<Mutex<Store>>`; every API
  mutation calls the **same** store-layer helpers as the CLI (mirror hooks,
  FTS maintenance, re-anchoring come free — the CLI/server parity requirement).
- Startup log: `ticket serve · TCK · http://127.0.0.1:7878` + registry summary
  (other known projects listed — the SPA switcher will need them, TCK-0020
  exposes them via API).

## Lifecycle

- Browser open: `open`/`xdg-open` spawn, suppressed by `--no-open` or when
  `DISPLAY`/session absent; failure to open is a warning, never fatal.
- Graceful shutdown: `tokio::signal::ctrl_c()` + SIGTERM via
  `signal_hook`/`tokio::signal`; `axum::serve(...).with_graceful_shutdown`;
  hard deadline 2 s then exit.
- Port handling: `--port` explicit; default 7878; bind failure (`AddrInUse`) →
  error suggesting `--port` (and `lsof -i :7878` hint).

## Embedding

```rust
#[derive(rust_embed::RustEmbed)]
#[folder = "spa/dist/"]
struct SpaDist;
```

Build choreography: `spa/` is a workspace-external npm project (TCK-0023);
`cargo build` does **not** require node — a checked-in minimal `spa/dist/
index.html` placeholder keeps the binary buildable; CI job builds the real SPA
then builds/releases the binary (documented in `docs/build.md`). Dev mode:
`TICKET_SPA_DIR=../spa/dist` env serves from disk (no rebuild loop during M3).

## Tests

- Integration: spawn server on ephemeral port → `/api/health` 200 envelope,
  `/` 200 contains placeholder marker, deep route `/anything` → index fallback,
  `/missing.png` → 404.
- Loopback assertion: connect attempt on first non-loopback interface refused /
  listener bound to 127.0.0.1 only (`TcpListener::local_addr` check).
- Graceful shutdown with a slow `/api/*` request in flight.
