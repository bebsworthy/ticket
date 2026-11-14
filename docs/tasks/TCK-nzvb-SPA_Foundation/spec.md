# Spec — SPA foundation

Reference: SPEC §7, Q-024 (SPA), TCK-pjvc (embedding/dev mode), TCK-8kba (SSE).

## Structure

```
spa/
  src/
    api/            # typed client: envelope.ts, tasks.ts, comments.ts, …
    routes/         # board.tsx|svelte, detail, themes, questions-inbox
    components/     # StatusBadge, ThemeChip, TicketCard, MarkdownView, …
    events/         # SSE hook + fallback (TCK-8kba client half)
    design/         # tokens.css, layout primitives
  vite.config.ts    # dev proxy /api → http://127.0.0.1:7878
```

Framework: **React + Vite** unless the TCK-590w ADR pairs better with Svelte —
one decision covers both, recorded in the ADR; this ticket consumes it. TS
strict; no runtime CSS-in-JS (plain CSS modules + tokens) — bundle discipline
is part of the "single binary, quick to load locally" story.

## API client

- `request<T>(method, path, body?)`: fetch, JSON, unwrap envelope; non-`ok` →
  typed `ApiError { code, message, details }` thrown; 409 with `details.
  commands` → special `ConflictError` carrying the command list (rendered as
  copyable code lines).
- Resources mirror TCK-f0ns routes 1:1; types generated or hand-written from
  the route table (one place, kept in sync by a checklist test against
  `/api/health`-exposed route list? — v1: hand-written, parity test in Rust
  covers behavior).
- Project context: `X-Ticket-Project` header injected from the active route.

## State & freshness

- Queries: plain hooks + in-memory cache keyed by resource URL; invalidation on
  SSE events (`task` → refetch that ticket + board counts; `sync` → banner).
  (No redux/zustand unless a feature ticket proves need — keep the "very
  simple" ethos visible in the frontend too.)
- SSE hook: subscribe per active project; on gap/`ev: gap` → refetch visible
  queries; on EventSource failure → 10 s polling fallback + banner
  (TCK-8kba contract).

## Markdown & security

- `MarkdownView`: markdown-it (or framework-appropriate) + **DOMPurify**; code
  highlighting optional (weight-check at review); links forced
  `target=_blank rel=noopener`. Lint rule + test ban raw HTML injection paths.
- Status colors: fixed semantic tokens (idea=gray, backlog=slate, todo=blue,
  doing=amber, done=green, canceled=red) shared with theme colors from the API.

## Acceptance plumbing

- Playwright smoke: switcher loads registry, board renders fixture project,
  detail deep-link works, conflict-command rendering covered by a seeded 409.
- Bundle budget: initial JS ≤ 300 KB gzip (CI check) — protects the "local tool
  feels instant" requirement.
