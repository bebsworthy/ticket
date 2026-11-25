## Goal

A real phone opens the served web UI through a tunnel the human runs
(Tailscale), and the on-device checks split from TCK-649q are done.

Decision: q-2ach151, suggestion 1. A user-level allowlist of host names; the
server keeps listening on 127.0.0.1 only. No `--host`, no wildcard, no
"accept any".

## Contract

1. **Setting.** `~/.config/ticket/serve.toml`, read once when `ticket serve`
   starts:

   ```toml
   allowed_hosts = ["my-mac.example.ts.net"]
   ```

   A file in the home directory and nothing else: no flag, no environment
   variable, no project file. A cloned repository cannot add a name, the CLI
   tree does not change, and the server that launchd starts for the menubar
   app reads it like one in a terminal.
   - Absent file, empty file, empty list: nothing changes.
   - Each entry is a host name: ASCII letters, digits and `-` in dot-separated
     labels, at least one label. Any case. A name listed twice counts once.
   - `serve` refuses to start (exit 1, the file and the entry named, before it
     binds) on: an empty entry, wildcard, scheme, port, path, userinfo,
     trailing dot, non-ASCII name (its `xn--` form is fine), IP address in any
     spelling, `localhost` (always accepted), an unknown key, a file it cannot
     read or parse.
2. **`Host`.** A loopback name as before, or a listed name: exact,
   case-insensitive, any port or none. Subdomains, suffixes, prefixes,
   trailing dots, userinfo and repeated headers stay refused.
   `X-Forwarded-*` and `Forwarded` stay ignored.
3. **`Origin` of a write.** Loopback names: unchanged (`http://` only). Listed
   names: `http://` or `https://` + the request's own host and port, or
   absent. The port is compared under the origin's scheme: `https://name` is
   own for `Host: name` and `name:443`, not for `name:7878`.
4. **Startup.** One `warning:` line after the two startup lines, naming the
   extra names and that anyone who can reach them can read and change every
   registered project.
5. **Refusal.** Same 403 envelope. The `Host` message also names the setting.
   The listed names are never in a refusal: a rebinding page can read it.
6. **Web UI over plain http.** A listed name over `http://` is not a secure
   context, so `navigator.clipboard` does not exist there. Every copy action
   goes through `lib/clipboard.ts`: the clipboard API where it exists, else
   `document.execCommand("copy")`; when that fails too, the caller's existing
   fallback (the text in a toast, or `copy failed: …`). No other
   secure-context API is used.
7. **Docs.** SPEC §7 (version bump), CHANGELOG, README and DEVELOPMENT with
   the Tailscale recipe (http and https), ARCHITECTURE.

## Tests

- Unit: the parser of the setting, the guard matrix.
- Server over HTTP: listed host reads on every kind of route and SSE; writes
  with http and https origins; foreign origins, unlisted hosts and look-alikes
  refused; refusal to start; the startup line; a project's own file ignored.
- SPA unit: the clipboard fallback.
- e2e (phone size, Chromium `--host-resolver-rules`): plain http on
  `my-mac.example.ts.net`: the board, live updates, a write, a copy.

## Verification matrix (the human, on real devices)

On Android Chrome over Tailscale, and on iOS Safari if there is one:

- [ ] board opens at `http://<name>:7878/`; a CLI change shows up live;
- [ ] a write works (move a card, answer a question); Copy ID and Copy brief
      paste elsewhere on the phone;
- [ ] board: touch scroll over cards, lane swipe, menu Move-to…;
- [ ] shell: menu, theme switch, palette and help entries reachable;
- [ ] anchored comments: long-press selection, the floating comment button is
      not covered by the OS callout, composer and thread panels stay inside
      the viewport;
- [ ] virtual keyboard: palette input and comment composer stay visible;
- [ ] safe-area insets on fixed layers (bulk bar, toasts);
- [ ] the same over `tailscale serve --https=443`: a write works.

## Acceptance

- The matrix is done by the human; findings fixed here or filed.
- Without the setting every accepted request and every startup line is as
  before.
