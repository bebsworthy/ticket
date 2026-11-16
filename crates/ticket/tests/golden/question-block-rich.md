## q-m2x7k3a · answered · blocking · multiple choice · by agent-auth

Which session store?

Sessions outgrew memory (2 GB at peak).

```mermaid
graph LR
  A --> B
```

- [x] Redis

  Fast, but one more service.

  | cost | ops |
  |---|---|
  | low | high |

- [ ] Postgres *(recommended · default if unanswered)*

  Already deployed.

  ### Risk

  Lock contention.

- [x] Cookies only

> **Answer** (2026-08-22 11:00 · by Ada): Both, behind a flag.
