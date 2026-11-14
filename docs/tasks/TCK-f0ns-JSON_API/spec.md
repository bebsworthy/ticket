# Spec — JSON API

Reference: SPEC §6 (capabilities to mirror), TCK-cwd3 (envelope/error codes).

## Routes

```
GET    /api/health
GET    /api/projects                                 # registry + counts (switcher)
GET    /api/tasks?status=&theme=&release=&q=&limit=  # list filters ≡ CLI `list`
POST   /api/tasks                                    # {title,status?,theme?,release?}
GET    /api/tasks/:id                                # full: meta+desc+spec+links+counts
PATCH  /api/tasks/:id                                # merge-patch ≡ `update`
DELETE /api/tasks/:id                                # soft; ?purge=1 + confirmation body
POST   /api/tasks/:id/restore
GET    /api/tasks/:id/desc | /spec                   # {target,hash,content}
PUT    /api/tasks/:id/desc | /spec                   # {content}  ≡ set
POST   /api/tasks/:id/desc|spec/append
GET    /api/tasks/:id/comments[?status=&target=]
POST   /api/tasks/:id/comments                       # {target,from,to,text[,src_text]}
PATCH  /api/tasks/:id/comments/:cid                  # {text} | {status}
DELETE /api/tasks/:id/comments/:cid                  # soft
GET    /api/tasks/:id/questions[?status=]
POST   /api/tasks/:id/questions                      # {question,suggestions?[]}  (single; batch = array body)
POST   /api/tasks/:id/questions/:qid/approve         # {suggestion:n}
POST   /api/tasks/:id/questions/:qid/answer          # {text}
POST   /api/tasks/:id/questions/:qid/resolve
POST   /api/tasks/:id/links                          # {kind,other}
DELETE /api/tasks/:id/links                          # {kind,other}
GET    /api/themes  POST /api/themes
PATCH  /api/themes/:slug  DELETE /api/themes/:slug
GET    /api/search?q=&scope=&limit=
GET    /api/sync                                     # audit report (≡ `sync` dry)
```

## Conventions

- Envelope everywhere: `200 {"ok":true,"data":…}`; errors
  `{"ok":false,"error":{"code","message","details"}}` with HTTP mapping
  `NotFound→404`, `Conflict→409`, `Invalid→422`, `NotImplemented→501`,
  `Storage/Io→500`. Exit-code-2 semantics (drift/conflicts) surface as 409 with
  `details.commands` carrying the resolution strings from TCK-3td8.
- Project selection: server boots on a primary project (CWD-resolved); other
  registry projects reachable via `X-Ticket-Project: CODE` header (store opened
  per project, cached). Cross-project writes allowed (single human, local).
- Bodies: strict `serde` (unknown fields rejected, mirroring CLI strictness);
  content payloads are JSON strings (markdown inside `content`) — no multipart.
- PATCH merge-patch accepts exactly the CLI `update` whitelist; error text is
  shared with the CLI (one message table).

## Parity test (the important one)

`tests/parity.rs`: scenario list (create→spec set→comment→question→answer→
resolve→link→theme rename→status moves→sync audit) executed twice on twin
tempdir projects — once via CLI subprocess, once via API against a spawned
server. Assert: SQLite dumps equal (modulo timestamps), mirror trees
byte-equal, envelope errors equal on the shared invalid-input matrix.

## Out of scope

SSE (TCK-8kba), auth (none, loopback only — SPEC §7/Q-027), embeddings
(TCK-znwp adds `GET /api/tasks/:id/similar` behind the feature flag).
