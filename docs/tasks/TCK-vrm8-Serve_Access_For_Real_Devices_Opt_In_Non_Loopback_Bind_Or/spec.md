## Goal

Let a real phone on the LAN open the served web UI — by an explicit
server change or by documentation — and run the deferred on-device
verification matrix. Carved out of TCK-649q by q-000013 so the
mobile-friendliness pass stays SPA-only.

## Background (from TCK-649q's F14)

- `ticket serve` binds loopback only; no auth by design; `--port` is
  the only bind knob (`serve --help`, SPEC §7). A phone cannot reach
  it without an external tunnel.
- The loopback posture is deliberate (single-user, no-auth tool);
  any non-loopback bind is a SPEC §7 change and must ride CHANGELOG
  in the same commit.

## Decision to make (one)

1. **Opt-in bind**: `ticket serve --host <addr|interface>` (default
   unchanged: loopback). If chosen: loud warning on non-loopback use
   ("no auth — anyone on the network can read/write your tracker"),
   SPEC §7 + CHANGELOG in the same commit, e2e untouched (loopback
   default), CLI-tree goldens co-move if the help text changes.
2. **Tunnel recipe**: keep the server untouched; document the
   supported path to phones (e.g. Tailscale serve, caddy local TLS,
   SSH tunnel) in docs (likely a short section in README or
   docs/build.md's sibling).

## Verification matrix (absorbed from TCK-649q)

On one iOS Safari + one Android Chrome device, via whatever access
path is chosen:

- board: touch scroll over cards, lane swipe, kebab Move-to… move;
- shell: nav + theme toggle reachable; palette/help buttons (if
  coarse-pointer-gated) appear;
- anchored comments: long-press selection → floating 💬 button not
  occluded by the OS callout; composer/thread panels clamp to the
  viewport;
- virtual keyboard: palette input and comment composer placement;
- safe-area insets on fixed layers (bulkbar, toasts).

## Acceptance

- The chosen path is implemented/documented; a phone completes the
  matrix above; findings either fixed here or filed.
- If (1): SPEC §7 + CHANGELOG updated in the same commit; goldens
  green; default behavior byte-identical (loopback).
