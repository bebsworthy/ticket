---
id: TCK-s46e

title: 'ticket serve accepts cross-site writes: check Host and Origin'

status: done
closed: 2026-11-23T09:51:54Z
status_changed: 2026-11-23T09:51:54Z

theme: core

release:

created: 2026-11-23T08:58:23Z

blocks: [TCK-s5yr]

related: [TCK-ej25, TCK-vrm8]

parent:

rank:

assignee: claude-orchestrator
---

# Description

## Problem
`ticket serve` binds loopback and has no auth, so the browser is its only boundary, and the server checks neither `Host` nor `Origin`. A web page the human visits while `serve` runs could:

1. **Write (CSRF).** POST bodies are parsed whatever their `Content-Type`, so a cross-site `text/plain` POST needs no CORS preflight. The page cannot read the answer, but the write lands.
2. **Read and write everything (DNS rebinding).** A page on `evil.example:7878` whose name rebinds to 127.0.0.1 is same-origin with the API, so no preflight applies and answers are readable.

Tickets are instructions that coding agents act on, so a planted ticket or question is also a prompt-injection path.

## Evidence
Hermetic world, installed binary 0.1.0, 2026-11-23, with curl:

| Request | Headers | Answer |
|---|---|---|
| POST tasks, questions, assets, sync | `Origin: http://evil.example`, `Content-Type: text/plain` | 200; the ticket was created |
| GET projects | `Host: evil.example:17997` | 200 |
| PATCH and DELETE a ticket | `Host` and `Origin` = `evil.example:17997` | 200; the ticket was renamed, then deleted |
| OPTIONS (preflight for PATCH) | `Origin: http://evil.example` | 405, no CORS headers: plain cross-site PATCH, PUT and DELETE are stopped by the browser, POST is not |

Not tried from a real browser. Browsers' own local-network protections vary and are not something to rely on.

## Wanted
- A request whose `Host` is not a loopback name is refused.
- A write whose `Origin` is not the server's own is refused.
- The SPA, `just dev`, SSH port forwarding, curl and scripts keep working with no configuration.

## Out
Auth or tokens, non-loopback binds and tunnel hostnames (TCK-vrm8).
