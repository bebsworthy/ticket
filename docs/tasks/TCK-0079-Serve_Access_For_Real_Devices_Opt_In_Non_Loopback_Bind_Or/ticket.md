---
id: TCK-0079
title: 'Serve access for real devices — opt-in non-loopback bind or documented tunnel recipe'
status: idea
theme: core
release:
created: 2026-08-29T12:44:53Z
modified: 2026-08-29T16:47:10Z
closed:
status_changed: 2026-08-29T16:47:10Z
history:
- todo@2026-08-29T12:44:53Z
- idea@2026-08-29T16:47:10Z
revision: e460fc3936cba0a0
blocks: []
related: []
parent:
---

# Description

Split out of TCK-0078 by ruling q-000013 (2026-08-29): mobile-friendliness
work proceeds against desktop-browser emulation only, while real phones
still cannot reach the UI — `ticket serve` binds 127.0.0.1 only (SPEC §7,
no auth) and there is no `--host` flag. This ticket decides and lands ONE
of: an opt-in non-loopback bind with a loud no-auth warning (SPEC §7 +
CHANGELOG ride the commit), or a documented tunnel recipe (Tailscale /
caddy / SSH) as the supported path. Also absorbs the on-device
verification matrix deferred from TCK-0078 (iOS Safari + Android Chrome:
anchored-comment selection flow, virtual-keyboard palette interaction,
safe-area insets).
