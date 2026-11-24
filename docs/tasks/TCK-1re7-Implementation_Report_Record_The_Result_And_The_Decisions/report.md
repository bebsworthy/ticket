## Result
Shipped over four children: TCK-z7vr (storage, mirror, CLI, API, search), TCK-5mw7 (comments), TCK-3ejs (brief, done nudge, skill), TCK-071v (web tab).

## Left out
Importing the existing "As built" sections, and a "reviewed" mark (TCK-msnp).

## Checked
- A report and a comment on it reach another clone through git, and a fresh clone rebuilds them: `cargo test --test cli report::` and `scripts/e2e-loop.sh`.
- Reading and commenting in the web UI: `spa/e2e/report.spec.ts`.
- Not checked: that an agent following the skill writes a report unprompted. The skill and the `brief` footer ask for it; only use will show it.
